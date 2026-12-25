//! HypixelPackAdaptable (HPA): lets resource packs change SkyBlock's items, armour, menus and
//! blocks. Based on Catharsis (https://github.com/meowdding/catharsis), adapted for Horizon; what
//! is named `catharsis` here is the format of the packs made for it.
//!
//! This crate reads the packs and decides what is drawn; the files in `game` and `mixins` are
//! compiled into the game and ask it.

pub mod armor;
pub mod blocks;
pub mod gui;
pub mod items;
pub mod json;
pub mod pack;
pub mod regex;
pub mod sky;
pub mod world;
mod zip;

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use json::Json;
use mod_api::{
    self, ClientHost, ClientTickPostEvent, Hooks, RegistrationContext, Registrar, SettingSpec,
};
use pack::{Choices, Files, Generated, Loaded, Toggle};
use sky::Stack;
use world::World;

#[derive(Default)]
struct State {
    loaded: Arc<Loaded>,
    world: Arc<World>,
    toggles: Vec<Toggle>,
    choices: Choices,
    /// Whether the topmost Catharsis pack draws over Hypixel's own.
    overrides_hypixel: bool,
    /// The models of the open menu's slots.
    menu: Arc<HashMap<usize, String>>,
}

static STATE: RwLock<Option<State>> = RwLock::new(None);
/// The player changed an option: the packs are to be loaded again.
static RELOAD: AtomicBool = AtomicBool::new(false);
/// Counts the changes of what the packs may choose a look by.
static LOOK: AtomicU64 = AtomicU64::new(0);
/// No pack is loaded at all, not even the one the server sends.
static BARE: AtomicBool = AtomicBool::new(false);
/// The option that says so, among the choices.
const BARE_KEY: &str = "disable_every_pack";

thread_local! {
    /// The slot of the open menu being drawn.
    static SLOT: Cell<Option<usize>> = const { Cell::new(None) };
    /// The item being drawn is drawn as it is when its new model draws nothing.
    static FALL_THROUGH: Cell<bool> = const { Cell::new(false) };
}

fn read<R>(ask: impl FnOnce(&State) -> R) -> Option<R> {
    STATE.read().unwrap_or_else(PoisonError::into_inner).as_ref().map(ask)
}

fn write<R>(change: impl FnOnce(&mut State) -> R) -> R {
    change(STATE.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

fn game_folder() -> PathBuf {
    std::env::current_dir().unwrap_or_default()
}

fn choices_file() -> PathBuf {
    game_folder().join("config/hpa/packs.json")
}

// ---- what the game asks ---------------------------------------------------------------------

/// Starts a load of the resource packs.
pub fn begin_load() {
    let choices = pack::read_choices(&choices_file());
    BARE.store(choices.get(BARE_KEY).copied().unwrap_or(false), Ordering::Relaxed);
    write(|state| {
        state.choices = choices;
        state.toggles.clear();
        state.overrides_hypixel = false;
    });
}

/// Whether every pack is left out, as the last load found it.
pub fn bare() -> bool {
    BARE.load(Ordering::Relaxed)
}

/// The folders to lay over a pack whose `pack.mcmeta` is `meta`; asked from the bottom pack up.
pub fn pack_folders(meta: &[u8]) -> Vec<String> {
    if bare() {
        return Vec::new();
    }
    let Some(meta) = Json::read(meta) else { return Vec::new() };
    let own = pack::toggles(&meta);
    write(|state| {
        if let Some(over) = pack::overrides_hypixel(&meta) {
            state.overrides_hypixel = over;
        }
        state.toggles.extend(own);
        pack::overlays(&meta, &state.toggles, &state.choices)
    })
}

/// Reads what the packs define. Returns the files to lay over them and the block sprites to load.
pub fn load(files: &dyn Files) -> (Generated, Vec<String>) {
    let (mut loaded, generated) = Loaded::read(files);
    loaded.overrides_hypixel = read(|state| state.overrides_hypixel).unwrap_or(false);
    let sprites = loaded.blocks.sprites.clone();
    write(|state| {
        state.world = Arc::new(World { spans: loaded.spans.clone(), ..(*state.world).clone() });
        state.loaded = Arc::new(loaded);
        state.menu = Arc::default();
    });
    (generated, sprites)
}

/// The definitions in use, when a pack has any.
pub fn loaded() -> Option<Arc<Loaded>> {
    read(|state| state.loaded.clone())
}

pub fn world() -> Arc<World> {
    read(|state| state.world.clone()).unwrap_or_default()
}

/// Whether the packs define anything: without, every question is answered at once.
pub fn active() -> bool {
    bare() || read(|state| !state.loaded.items.is_empty() || !state.loaded.armors.is_empty() || !state.loaded.menus.is_empty())
        .unwrap_or(false)
}

/// Takes the tab list, the player's name and the time of day as they are now.
pub fn look_around<'a>(name: &str, lines: impl IntoIterator<Item = &'a str>, time: i64) {
    let mut now = (*world()).clone();
    now.read(name, lines);
    now.time = time.rem_euclid(24_000);
    write(|state| {
        if *state.world != now {
            // The hour counts once a second: what was drawn is not to be made anew every tick.
            let hour = World { time: state.world.time, ..now.clone() };
            if *state.world != hour || state.world.time / 20 != now.time / 20 {
                LOOK.fetch_add(1, Ordering::Relaxed);
            }
            state.world = Arc::new(now);
        }
    });
}

/// Differs once a look chosen earlier may be another one now; stays the same without any armour
/// of the packs.
pub fn look() -> u64 {
    if has_armor() { LOOK.load(Ordering::Relaxed) } else { 0 }
}

/// How to draw a stack instead of its own model.
pub struct Plan {
    pub model: String,
    /// The stack's `minecraft:custom_model_data`, when the model asks for it.
    pub data: Option<Json>,
    /// Nothing drawn means: draw the stack as it is.
    pub fallthrough: bool,
}

/// The model for a stack, where `has` knows which models there are.
pub fn item(stack: &dyn Stack, has: &dyn Fn(&str) -> bool) -> Option<Plan> {
    if bare() {
        return own_model(stack, has);
    }
    let (loaded, world, menu) = read(|s| (s.loaded.clone(), s.world.clone(), s.menu.clone()))?;
    let slot = SLOT.take().and_then(|slot| menu.get(&slot));
    plan(&loaded, &world, slot, stack, has)
}

/// Without any pack, an item whose model came from one is drawn as the plain item it is.
fn own_model(stack: &dyn Stack, has: &dyn Fn(&str) -> bool) -> Option<Plan> {
    let asked = stack.component("minecraft:item_model")?;
    let asked = asked.str()?;
    (!has(asked) && has(stack.item())).then(|| Plan { model: stack.item().to_owned(), data: None, fallthrough: false })
}

/// Without any pack, armour whose look came from one is worn as the plain armour it is.
fn own_armor(stack: &dyn Stack) -> Option<String> {
    let asked = stack.component("minecraft:equippable")?;
    if asked.get("asset_id")?.str()?.starts_with("minecraft:") {
        return None;
    }
    let (kind, piece) = stack.item().strip_prefix("minecraft:")?.rsplit_once('_')?;
    let kind = match kind {
        "golden" => "gold",
        "turtle" => "turtle_scute",
        kind => kind,
    };
    ["helmet", "chestplate", "leggings", "boots"].contains(&piece).then(|| format!("minecraft:{kind}"))
}

fn plan(
    loaded: &Loaded,
    world: &World,
    slot: Option<&String>,
    stack: &dyn Stack,
    has: &dyn Fn(&str) -> bool,
) -> Option<Plan> {
    let own = stack.component("minecraft:item_model");
    let own = own.as_ref().and_then(Json::str).unwrap_or(stack.item());
    if own.starts_with("hypixel_skyblock:") && !loaded.overrides_hypixel && has(own) {
        return None;
    }
    let slot = slot.filter(|id| has(id)).cloned();
    let model = slot.or_else(|| loaded.model(stack, has));
    let needs = loaded.items.get(model.as_deref().unwrap_or(own));
    if model.is_none() && needs.is_none() {
        return None;
    }
    Some(Plan {
        data: needs.and_then(|needs| items::model_data(needs, stack, world)),
        fallthrough: needs.is_some_and(|needs| needs.fallthrough),
        model: model.unwrap_or_else(|| own.to_owned()),
    })
}

/// The equipment asset for a worn stack.
pub fn armor(stack: &dyn Stack) -> Option<String> {
    if bare() {
        return own_armor(stack);
    }
    let (loaded, world) = read(|s| (s.loaded.clone(), s.world.clone()))?;
    Some(armor::of(&loaded.armors, stack)?.asset(stack, &world)?.to_owned())
}

pub fn has_armor() -> bool {
    bare() || read(|state| !state.loaded.armors.is_empty()).unwrap_or(false)
}

pub fn has_menus() -> bool {
    read(|state| !state.loaded.menus.is_empty()).unwrap_or(false)
}

/// Takes what the open menu shows; `None` when it closes.
pub fn menu(open: Option<(&str, &[gui::Slot])>) {
    let found = open.and_then(|(title, slots)| {
        let (loaded, world) = read(|s| (s.loaded.clone(), s.world.clone()))?;
        Some(gui::models(&loaded.menus, &sky::strip_codes(title), slots, &world))
    });
    write(|state| state.menu = Arc::new(found.unwrap_or_default()));
}

/// Says which slot of the menu the next stack drawn is in.
pub fn draw_slot(slot: Option<usize>) {
    SLOT.set(slot);
}

/// Sets whether the item being drawn falls through to its own model; returns what was set.
pub fn fall_through(on: bool) -> bool {
    FALL_THROUGH.replace(on)
}

/// Whether the packs are to be loaded again; asked once.
pub fn take_reload() -> bool {
    RELOAD.swap(false, Ordering::Relaxed)
}

// ---- the mod's settings ---------------------------------------------------------------------

#[derive(Default)]
struct Mod {
    toggles: RwLock<Vec<Toggle>>,
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        // The options of every pack the player has: the mod's settings page offers them.
        let mut shown = Vec::new();
        let choices = pack::read_choices(&choices_file());
        let bare = choices.get(BARE_KEY).copied().unwrap_or(false);
        let spec = SettingSpec::toggle(BARE_KEY.to_owned(), "Disable every pack".to_owned(), bare)
            .tooltip("Turns off all your resource packs and the one the server imposes, without leaving it. The packs come back when you turn this off.".to_owned());
        let _ = registrar.register_setting(spec);
        for toggle in pack::toggles_in(&game_folder().join("resourcepacks")) {
            let key = toggle.key();
            let on = choices.get(&key).copied().unwrap_or(toggle.default);
            let spec = SettingSpec::toggle(key.clone(), toggle.title.clone(), on)
                .tooltip(toggle.description.clone());
            // A pack may give an option a name the game does not take: that option keeps its
            // default.
            if registrar.register_setting(spec).is_ok() {
                let _ = registrar.categorize_setting(&key, &toggle.pack);
                shown.push(toggle);
            }
        }
        *self.toggles.write().unwrap_or_else(PoisonError::into_inner) = shown;
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _: &mut ClientTickPostEvent) {
        let toggles = self.toggles.read().unwrap_or_else(PoisonError::into_inner);
        let bare = host.setting_bool(BARE_KEY);
        if toggles.is_empty() && bare.is_none_or(|on| on == self::bare()) {
            return;
        }
        let mut choices = read(|state| state.choices.clone()).unwrap_or_default();
        let mut changed = false;
        if let Some(on) = bare.filter(|on| choices.get(BARE_KEY).copied().unwrap_or(false) != *on) {
            choices.insert(BARE_KEY.to_owned(), on);
            changed = true;
        }
        for toggle in toggles.iter() {
            let key = toggle.key();
            let Some(on) = host.setting_bool(&key) else { continue };
            if choices.get(&key).copied().unwrap_or(toggle.default) != on {
                choices.insert(key, on);
                changed = true;
            }
        }
        if changed {
            // The load reads the choices from the file.
            if pack::write_choices(&choices_file(), &choices).is_ok() {
                RELOAD.store(true, Ordering::Relaxed);
            }
            write(|state| state.choices = choices);
        }
    }
}

#[cfg(test)]
mod real_pack;

#[cfg(test)]
mod bare_tests {
    use super::*;

    struct Worn(&'static str, &'static str);
    impl Stack for Worn {
        fn item(&self) -> &str {
            self.0
        }
        fn component(&self, key: &str) -> Option<Json> {
            let all = Json::read(self.1.as_bytes())?;
            all.get(key).cloned()
        }
    }

    #[test]
    fn without_packs_items_and_armour_are_the_plain_ones() {
        let has = |id: &str| id == "minecraft:diamond_sword";
        let sword = |model| Worn("minecraft:diamond_sword", model);
        let of = |stack: Worn| own_model(&stack, &has).map(|p| p.model);
        assert_eq!(of(sword(r#"{"minecraft:item_model":"hypixel_skyblock:hyperion"}"#)).as_deref(), Some("minecraft:diamond_sword"));
        assert_eq!(of(sword(r#"{"minecraft:item_model":"minecraft:diamond_sword"}"#)), None);
        assert_eq!(of(sword("{}")), None);
        let armour = |item, asset| own_armor(&Worn(item, asset));
        let own = r#"{"minecraft:equippable":{"slot":"head","asset_id":"hypixel_skyblock:necron"}}"#;
        assert_eq!(armour("minecraft:golden_helmet", own).as_deref(), Some("minecraft:gold"));
        assert_eq!(armour("minecraft:leather_boots", own).as_deref(), Some("minecraft:leather"));
        assert_eq!(armour("minecraft:player_head", own), None);
        assert_eq!(armour("minecraft:iron_boots", r#"{"minecraft:equippable":{"asset_id":"minecraft:iron"}}"#), None);
    }
}
