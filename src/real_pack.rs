//! Reads a real pack, unpacked in the folder `CATHARSIS_PACK` names; skipped without one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::json::Json;
use crate::pack::{Choices, Files, Loaded, overlays, toggles};
use crate::world::World;

struct Folder(BTreeMap<String, PathBuf>);

impl Folder {
    fn add(&mut self, root: &Path, folder: &Path) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                self.add(root, &path);
            } else if let Ok(name) = path.strip_prefix(root) {
                self.0.insert(name.to_string_lossy().replace('\\', "/"), path);
            }
        }
    }
}

impl Files for Folder {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.0.keys().filter(|name| name.starts_with(prefix)).cloned().collect()
    }
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.get(name)?).ok()
    }
}

#[test]
fn reads_the_pack() {
    let Some(root) = std::env::var_os("CATHARSIS_PACK").map(PathBuf::from) else { return };
    let meta = Json::read(&std::fs::read(root.join("pack.mcmeta")).unwrap()).unwrap();
    let on = overlays(&meta, &toggles(&meta), &Choices::new());
    let mut files = Folder(BTreeMap::new());
    // The game's own block states, unpacked too.
    if let Some(game) = std::env::var_os("CATHARSIS_GAME").map(PathBuf::from) {
        files.add(&game, &game.join("assets"));
    }
    files.add(&root, &root.join("assets"));
    for folder in &on {
        files.add(&root.join(folder), &root.join(folder).join("assets"));
    }
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    files.add(own, &own.join("assets"));
    let (loaded, generated) = Loaded::read(&files);
    if let Some(out) = std::env::var_os("CATHARSIS_OUT").map(PathBuf::from) {
        for (name, bytes) in &generated {
            let path = out.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
    }
    let unknown: usize = loaded.menus.iter().map(|menu| menu.unknown()).sum();
    println!(
        "folders {on:?}\nitems rewritten {}, armours {}, menus {} ({unknown} parts not understood), files made {}, block sprites {}",
        loaded.items.len(), loaded.armors.len(), loaded.menus.len(), generated.len(), loaded.blocks.sprites.len()
    );
    for island in ["mining_3", "crystal_hollows", "mineshaft", "crimson_isle", "garden", "hub"] {
        let world = World { island: Some(island), time: 13_000, ..World::default() };
        let blocks = &loaded.blocks;
        println!("{island}: {} plain, {} by place", blocks.states(&world, false).len(), blocks.placed(&world).len());
    }
    assert!(generated.values().all(|bytes| !String::from_utf8_lossy(bytes).contains("\"catharsis:has_")));
    assert_eq!((on.len(), loaded.armors.len()), (8, 328));

    // Items Hypixel's own pack has a model for too: the pack's is drawn, unless it gives way.
    let mut loaded = loaded;
    let has = |id: &str| {
        let own = id.split_once(':').unwrap_or(("minecraft", id));
        own.0 == "hypixel_skyblock" || files.read(&format!("assets/{}/items/{}.json", own.0, own.1)).is_some()
    };
    for (id, own) in [
        ("ASPECT_OF_THE_VOID", "item/slayer/enderman/aspect_of_the_void"),
        ("TERMINATOR", "item/slayer/enderman/weapons/terminator"),
        ("NOT_IN_THE_PACK", "item/uncategorized/other"),
    ] {
        let stack = crate::sky::tests::Fake::new(
            "minecraft:diamond_shovel",
            &format!(r#"{{"minecraft:item_model":"hypixel_skyblock:{own}","minecraft:custom_data":{{"id":"{id}"}}}}"#),
        );
        let world = World::default();
        let mut drawn = |over: bool| {
            loaded.overrides_hypixel = over;
            crate::plan(&loaded, &world, None, &stack, &has).map(|plan| plan.model)
        };
        let ours = drawn(crate::pack::overrides_hypixel(&meta).unwrap());
        println!("folders: {id} is drawn as {ours:?}");
        let expected = (id != "NOT_IN_THE_PACK").then(|| format!("skyblock:{}", id.to_lowercase()));
        assert_eq!((ours, drawn(false)), (expected, None));
    }

    // Every item of a table of `id`, `item_model` and vanilla item, when one is given.
    let Some(table) = std::env::var_os("CATHARSIS_ITEMS") else { return };
    loaded.overrides_hypixel = true;
    let (mut drawn, mut missed) = (0, Vec::new());
    let table = String::leak(std::fs::read_to_string(table).unwrap());
    for line in table.lines() {
        let [id, model, item] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
        if files.read(&format!("assets/skyblock/items/{}.json", id.to_lowercase())).is_none() {
            continue;
        }
        let own = if model.is_empty() { String::new() } else { format!(r#""minecraft:item_model":"{model}","#) };
        let stack = crate::sky::tests::Fake::new(item, &format!(r#"{{{own}"minecraft:custom_data":{{"id":"{id}"}}}}"#));
        match crate::plan(&loaded, &World::default(), None, &stack, &has) {
            Some(plan) if plan.model == format!("skyblock:{}", id.to_lowercase()) => drawn += 1,
            other => missed.push((id.to_owned(), other.map(|p| p.model))),
        }
    }
    println!("folders: {drawn} items of the table are drawn by the pack, {} are not: {missed:?}", missed.len());
}