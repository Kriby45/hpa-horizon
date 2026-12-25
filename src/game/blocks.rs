//! Blocks the packs replace on an island. The game draws from one table of block models: the
//! island's own is built beside it, and takes its place in the workers that mesh the terrain.
//! Where a look depends on the place, a second table is built, and the sections that hold such
//! a block are put together from both.
use super::*;
use horizon_assets::resource_source::{Resource, ResourceRoot};
use horizon_client::chunk::Chunk;
use horizon_client::mesher::{Mesher, Region, SectionMesh, TerrainVertex, borrow};
use std::cell::RefCell;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::Mutex;

type Key = (i32, i32, i32);
type Models = (Arc<RenderAssets>, Arc<MeshTables>);

/// An island's block models.
struct Island {
    key: String,
    plain: Models,
    placed: Option<Placed>,
}

/// The models where what depends on a place holds, and the block states that do.
struct Placed {
    models: Models,
    states: HashMap<u32, ::catharsis::blocks::Block>,
}

#[derive(Default)]
struct State {
    /// The packs' own models, whose place an island's take.
    base: Option<Models>,
    island: Option<Arc<Island>>,
    building: Option<(String, Receiver<Option<Island>>)>,
    /// An island whose models could not be built is not tried again.
    failed: Option<String>,
    /// Sections being put together, by the turn of their newest mesh.
    waiting: HashMap<Key, u64>,
    turn: u64,
    workers: Option<Workers>,
}

struct Workers {
    jobs: Sender<Job>,
    done: Receiver<(Key, u64, SectionMesh)>,
}

struct Job {
    key: Key,
    turn: u64,
    region: Region,
    mesh: SectionMesh,
    how: Arc<How>,
}

/// How the player's sections are meshed now.
struct How {
    island: Arc<Island>,
    context: Arc<WorkerContext>,
    loaded: Arc<::catharsis::pack::Loaded>,
    world: Arc<::catharsis::world::World>,
    settings: Settings,
}

struct Settings {
    nether: bool,
    shader_pack_lighting: bool,
    separate_ao: bool,
    shader_pack: bool,
    looks: bool,
    zoom: horizon_core::biome::BiomeZoom,
    blend_radius: i32,
    smooth_lighting: bool,
    cutout_leaves: bool,
    opaque_ice: bool,
    translucent_layers: Vec<bool>,
    leaf_culling: horizon_client_render::graphics::LeafCullingMode,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Puts the models of the island the player is on in place.
pub fn look(game: &mut Game<'_>, loaded: &Arc<::catharsis::pack::Loaded>) {
    STATE.with_borrow_mut(|state| {
        if loaded.blocks.is_empty() && state.base.is_none() {
            return;
        }
        let context = &game.pack.context;
        let is = |models: &Models| Arc::ptr_eq(&models.0, &context.render);
        let ours = state.island.as_ref().is_some_and(|island| is(&island.plain));
        if !ours && !state.base.as_ref().is_some_and(is) {
            // The packs were loaded again: what was made from the old ones is of no use.
            *state = State {
                base: Some((context.render.clone(), context.tables.clone())),
                workers: state.workers.take(),
                turn: state.turn + 1,
                ..State::default()
            };
        }
        let world = ::catharsis::world();
        let wanted = loaded.blocks.key(&world);
        if let Some((key, built)) = state.building.take() {
            match built.try_recv() {
                Ok(Some(island)) if Some(&key) == wanted.as_ref() => {
                    log::info!("Catharsis: this island's blocks are in place");
                    install(game, state, Some(Arc::new(island)));
                }
                Ok(Some(_)) => {}
                Err(TryRecvError::Empty) => state.building = Some((key, built)),
                Ok(None) | Err(TryRecvError::Disconnected) => state.failed = Some(key),
            }
        }
        if state.island.as_ref().map(|island| &island.key) == wanted.as_ref() {
            return;
        }
        let Some(key) = wanted else {
            install(game, state, None);
            return;
        };
        if state.building.is_none() && state.failed.as_ref() != Some(&key) {
            state.building = build(game, state, key, loaded.clone(), world);
        }
    });
}

fn install(game: &mut Game<'_>, state: &mut State, island: Option<Arc<Island>>) {
    let models = island.as_ref().map(|island| island.plain.clone()).or_else(|| state.base.clone());
    let Some((render, tables)) = models else { return };
    let old = &game.pack.context;
    game.pack.context = Arc::new(WorkerContext {
        assets: old.assets.clone(),
        render,
        tables,
        biomes: old.biomes.clone(),
        light: old.light.clone(),
        hidden_states: old.hidden_states.clone(),
        part_tables: old.part_tables.clone(),
    });
    state.island = island;
    state.waiting.clear();
    let context = game.worker_context();
    game.streaming.reload_resources(&mut game.world, context);
}

fn build(
    game: &Game<'_>,
    state: &State,
    key: String,
    loaded: Arc<::catharsis::pack::Loaded>,
    world: Arc<::catharsis::world::World>,
) -> Option<(String, Receiver<Option<Island>>)> {
    let base = state.base.as_ref()?.0.clone();
    let root = ResourceRoot::new(
        game.options.resources.clone(),
        crate::game::packs::cache_dir(),
        game.pack.source.clone(),
    );
    let (assets, res) = (game.pack.assets.clone(), game.res.clone());
    let (send, built) = channel();
    let name = key.clone();
    std::thread::Builder::new()
        .name("Catharsis blocks".into())
        .spawn(move || {
            // The terrain is drawn with the sprites already on the graphics card: every table
            // lists them in the same order.
            let mut order: Vec<_> =
                base.sprite_layers.iter().map(|(name, layer)| (*layer, name.clone())).collect();
            order.sort();
            let order: Vec<_> = order.into_iter().map(|(_, name)| name).collect();
            let models = |states: ::catharsis::blocks::States| -> Result<Models> {
                let files = states.into_iter();
                let files = files.map(|(name, bytes)| (name, Resource::bytes(bytes))).collect();
                let root = root.clone().with_runtime_textures(files, order.clone());
                let mut render = assets.reload(&root)?;
                let mut sprites = render.sprite_layers.iter();
                if let Some((name, _)) =
                    sprites.find(|(name, layer)| base.sprite_layers.get(*name) != Some(*layer))
                {
                    return Err(format!("the block sprite {name} changed places").into());
                }
                // The card has the pixels already.
                render.pixels = horizon_client::assets::SpritePixels::new(Vec::new());
                let visibility = models::load_visibility(root.prepared(), assets.registry)?;
                let tints = api_values::mod_tint_values(assets.registry)?;
                let tables = MeshTables::new(&assets, &render, res.facts(), visibility, tints)?
                    .with_polytone_colormaps(root.source(), assets.registry);
                Ok((Arc::new(render), Arc::new(tables)))
            };
            let build = || -> Result<Island> {
                let blocks = &loaded.blocks;
                let states = |placed| {
                    let mut states = blocks.states(&world, placed);
                    // With nothing replaced everywhere, the table still has to be one of its own.
                    states.entry("assets/catharsis/blocks".into()).or_default();
                    states
                };
                let plain = models(states(false))?;
                let names = blocks.placed(&world);
                let mut placed = None;
                if !names.is_empty() {
                    let id = |id| horizon_world::registry::BlockStateId(id);
                    let all = (0..).map_while(|i| Some((i, assets.registry.state(id(i))?)));
                    let all = all.filter(|(_, state)| names.iter().any(|name| **name == *state.name));
                    let by_id = all.map(|(i, state)| (i, block(state))).collect();
                    placed = Some(Placed { models: models(states(true))?, states: by_id });
                }
                Ok(Island { key: name, plain, placed })
            };
            let island = build();
            if let Err(error) = &island {
                log::warn!("Catharsis: this island keeps its usual blocks: {error}");
            }
            let _ = send.send(island.ok());
        })
        .ok()?;
    Some((key, built))
}

/// A block state as the rules read it.
fn block(state: &horizon_world::chunk::BlockState) -> ::catharsis::blocks::Block {
    let properties = state.properties.iter().map(|(k, v)| (k.to_string(), v.to_string()));
    ::catharsis::blocks::Block { id: state.name.to_string(), properties: properties.collect() }
}

fn how(game: &Game<'_>, island: &Arc<Island>) -> Option<Arc<How>> {
    let s = &game.streaming;
    Some(Arc::new(How {
        island: island.clone(),
        context: game.worker_context(),
        loaded: ::catharsis::loaded()?,
        world: ::catharsis::world(),
        settings: Settings {
            nether: s.nether_shading,
            shader_pack_lighting: s.shader_pack_lighting,
            separate_ao: s.separate_ao,
            shader_pack: s.shader_pack,
            looks: s.looks || s.ray_looks,
            zoom: s.biome_zoom,
            blend_radius: s.biome_blend,
            smooth_lighting: s.smooth_lighting,
            cutout_leaves: s.cutout_leaves,
            opaque_ice: s.opaque_ice,
            translucent_layers: s.translucent_layers.to_vec(),
            leaf_culling: s.leaf_culling,
        },
    }))
}

fn holds_placed(world: &World, placed: &Placed, key: Key) -> bool {
    let section = || world.chunks.get(&(key.0, key.2))?.sections.get(usize::try_from(key.1).ok()?);
    section().is_some_and(|section| section.blocks.maybe_has(|state| placed.states.contains_key(&state)))
}

fn region(world: &World, key: Key) -> Region {
    std::array::from_fn(|dz| {
        std::array::from_fn(|dx| {
            world.chunks.get(&(key.0 + dx as i32 - 1, key.2 + dz as i32 - 1)).cloned()
        })
    })
}

/// Holds the meshes whose blocks depend on their place back until they are put together, and
/// adds the ones that are.
pub fn meshes(game: &Game<'_>, uploads: Vec<(Key, SectionMesh)>) -> Vec<(Key, SectionMesh)> {
    STATE.with_borrow_mut(|state| {
        let Some(island) = state.island.clone() else { return uploads };
        let Some(placed) = &island.placed else { return uploads };
        let workers = state.workers.get_or_insert_with(Workers::start);
        let mut out = Vec::with_capacity(uploads.len());
        let mut shared = None;
        for (key, mesh) in uploads {
            // A newer mesh of a section takes the place of the one being put together.
            state.waiting.remove(&key);
            if !holds_placed(&game.world, placed, key) {
                out.push((key, mesh));
                continue;
            }
            let Some(how) = shared.get_or_insert_with(|| how(game, &island)).clone() else {
                out.push((key, mesh));
                continue;
            };
            state.turn += 1;
            let job = Job { key, turn: state.turn, region: region(&game.world, key), mesh, how };
            match workers.jobs.send(job) {
                Ok(()) => _ = state.waiting.insert(key, state.turn),
                Err(job) => out.push((job.0.key, job.0.mesh)),
            }
        }
        while let Ok((key, turn, mesh)) = workers.done.try_recv() {
            if state.waiting.get(&key) == Some(&turn) {
                state.waiting.remove(&key);
                if game.world.chunks.contains_key(&(key.0, key.2)) {
                    out.push((key, mesh));
                }
            }
        }
        out
    })
}

/// Leaves the sections that are put together to the workers: the game meshes the others the
/// player edits at once, within the frame.
pub fn put_off(game: &mut Game<'_>) {
    if game.world.immediate_sections.is_empty() {
        return;
    }
    let placed = STATE.with_borrow(|state| state.island.clone());
    let Some(placed) = placed.as_ref().and_then(|island| island.placed.as_ref()) else { return };
    let edited = std::mem::take(&mut game.world.immediate_sections);
    for ((x, z), sections) in edited.columns() {
        for y in sections.iter().map(|y| y as i32) {
            let key = (x, y, z);
            if holds_placed(&game.world, placed, key) {
                game.world.dirty_sections.insert(key);
            } else {
                game.world.immediate_sections.insert(key);
            }
        }
    }
}

/// The same for the changed sections near the player.
pub fn put_off_nearby(game: &Game<'_>, mut nearby: Vec<Key>) -> Vec<Key> {
    STATE.with_borrow(|state| {
        if let Some(placed) = state.island.as_ref().and_then(|island| island.placed.as_ref()) {
            nearby.retain(|key| !holds_placed(&game.world, placed, *key));
        }
    });
    nearby
}
impl Workers {
    fn start() -> Workers {
        let (jobs, queue) = channel::<Job>();
        let (send, done) = channel();
        let queue = Arc::new(Mutex::new(queue));
        for _ in 0..2 {
            let (queue, send) = (queue.clone(), send.clone());
            let _ = std::thread::Builder::new().name("Catharsis sections".into()).spawn(move || {
                loop {
                    let job = queue.lock().unwrap_or_else(|e| e.into_inner()).recv();
                    let Ok(Job { key, turn, region, mesh, how }) = job else { return };
                    let mesh = put_together(&how, &region, key.1, mesh);
                    if send.send((key, turn, mesh)).is_err() {
                        return;
                    }
                }
            });
        }
        Workers { jobs, done }
    }
}

/// The mesh of section `sy` in the middle of `region`: `plain`, with the blocks whose place
/// asks for it as in the placed models.
fn put_together(how: &How, region: &Region, sy: i32, plain: SectionMesh) -> SectionMesh {
    let Some(placed) = &how.island.placed else { return plain };
    let Some(chunk) = region[1][1].as_deref() else { return plain };
    let origin = [chunk.x * 16, chunk.min_y() + sy * 16, chunk.z * 16];
    let look = |[x, y, z]: [i32; 3]| {
        let at = |v: i32, middle: i32| usize::try_from((v >> 4) - middle + 1).ok();
        let near: &Chunk = region.get(at(z, chunk.z)?)?.get(at(x, chunk.x)?)?.as_deref()?;
        how.context.assets.registry.state(near.block(x & 15, y, z & 15)).map(block)
    };
    // Each cell with a block that depends on its place, and whether the place asks for it.
    let mut cells = HashMap::new();
    for i in 0..4096 {
        let cell = [i & 15, i >> 8, i >> 4 & 15];
        let pos = [0, 1, 2].map(|a| origin[a] + cell[a]);
        if let Some(block) = placed.states.get(&chunk.block(cell[0], pos[1], cell[2]).0) {
            cells.insert(cell, how.loaded.blocks.is_placed(block, pos, &look, &how.world));
        }
    }
    if !cells.values().any(|placed| *placed) {
        return plain;
    }
    let s = &how.settings;
    let (render, tables) = &placed.models;
    let mut mesher = Mesher {
        nether_shading: s.nether,
        shader_pack_lighting: s.shader_pack_lighting,
        separate_ao: s.separate_ao,
        shader_pack: s.shader_pack,
        looks: s.looks,
        zoom: s.zoom,
        blend_radius: s.blend_radius,
        smooth_lighting: s.smooth_lighting,
        cutout_leaves: s.cutout_leaves,
        opaque_ice: s.opaque_ice,
        translucent_layers: &s.translucent_layers,
        leaf_culling: s.leaf_culling,
        hidden_states: &how.context.hidden_states,
        part_tables: &how.context.part_tables,
        assets: &how.context.assets,
        render,
        tables,
        biomes: &how.context.biomes,
        visibility: tables.visibility.clone(),
        // Only block entities of other mods have any.
        model_data: &[],
    };
    let other = mesher.mesh(&borrow(region), sy);
    let mut out = SectionMesh::default();
    out.visibility = plain.visibility;
    out.keep = plain.keep;
    for (mesh, wanted) in [(&plain, false), (&other, true)] {
        let keep = |quad: &[TerrainVertex]| owner(quad, &cells).unwrap_or(false) == wanted;
        for (i, quad) in mesh.solid.chunks_exact(4).enumerate().filter(|(_, quad)| keep(quad)) {
            out.solid.extend_from_slice(quad);
            out.solid_sources.extend(mesh.solid_sources.get(i).copied());
            out.solid_looks.extend(mesh.solid_looks.get(i).copied());
        }
        for (i, quad) in mesh.translucent.chunks_exact(4).enumerate().filter(|(_, quad)| keep(quad)) {
            out.translucent.extend_from_slice(quad);
            out.translucent_sources.extend(mesh.translucent_sources.get(i).copied());
            out.translucent_looks.extend(mesh.translucent_looks.get(i).copied());
        }
        out.sprite_layers.extend_from_slice(&mesh.sprite_layers);
    }
    out.sprite_layers.sort_unstable();
    out.sprite_layers.dedup();
    out.block_entities = plain.block_entities;
    out.lights = plain.lights;
    out.sort_solid();
    out
}

/// Whether the place of the block a quad belongs to asks for the placed models; `None` for a
/// block that looks the same in both.
fn owner(quad: &[TerrainVertex], cells: &HashMap<[i32; 3], bool>) -> Option<bool> {
    let [a, b, c, d] = [0, 1, 2, 3].map(|i| glam::Vec3::from(quad[i].pos));
    let middle = (a + b + c + d) / 4.0;
    // A face lies between its block and the next: the one that depends on its place is meant.
    let off = (b - a).cross(c - a).normalize_or_zero() * 0.02;
    [middle - off, middle + off]
        .into_iter()
        .find_map(|p| cells.get(&[p.x, p.y, p.z].map(|v| v.floor() as i32)).copied())
}