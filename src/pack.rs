//! A pack's own side of Catharsis: its options, the folders they turn on, and everything the
//! packs in use define, read when the game loads its resources.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use crate::armor::{Armor, Made};
use crate::blocks::Blocks;
use crate::gui::{self, Definition};
use crate::items::{Needs, rewrite};
use crate::json::Json;
use crate::sky::{SkyItem, Stack, head_texture};
use crate::world::{Spans, span};
use crate::zip;

/// The resources in use, the packs' over the game's.
pub trait Files {
    fn list(&self, prefix: &str) -> Vec<String>;
    fn read(&self, name: &str) -> Option<Vec<u8>>;
}

/// `id` with its namespace.
pub fn resource(id: &str) -> String {
    if id.contains(':') { id.to_owned() } else { format!("minecraft:{id}") }
}

// ---- options --------------------------------------------------------------------------------

/// An on/off option a pack offers in its `pack.mcmeta`.
#[derive(Clone, Debug, PartialEq)]
pub struct Toggle {
    pub pack: String,
    pub id: String,
    pub title: String,
    pub description: String,
    pub default: bool,
}

impl Toggle {
    /// The name of the mod's setting for the option.
    pub fn key(&self) -> String {
        let clean = |text: &str| -> String {
            text.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
        };
        format!("{}__{}", clean(&self.pack), clean(&self.id))
    }
}

fn section(meta: &Json) -> Option<&Json> {
    meta.get("catharsis:pack/v1").or_else(|| meta.get("catharsis:pack"))
}

pub fn toggles(meta: &Json) -> Vec<Toggle> {
    fn add(pack: &str, options: &Json, out: &mut Vec<Toggle>) {
        for option in options.items() {
            let words = |key: &str| option.get(key).map(crate::sky::plain).unwrap_or_default();
            if let (Some("boolean"), Some(id)) = (option.text("type"), option.text("id")) {
                out.push(Toggle {
                    pack: pack.to_owned(),
                    id: id.to_owned(),
                    title: if words("title").is_empty() { id.to_owned() } else { words("title") },
                    description: words("description"),
                    default: option.get("default").and_then(Json::bool).unwrap_or(false),
                });
            }
            // Tabs hold options of their own.
            option.get("options").into_iter().for_each(|inner| add(pack, inner, out));
        }
    }
    let mut out = Vec::new();
    if let Some(section) = section(meta)
        && let (Some(id), Some(config)) = (section.text("id"), section.get("config"))
    {
        add(id, config, &mut out);
    }
    out
}

/// The options of every pack in `folder`.
pub fn toggles_in(folder: &Path) -> Vec<Toggle> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    let mut out: Vec<Toggle> = Vec::new();
    for path in paths {
        let meta = if path.is_dir() {
            std::fs::read(path.join("pack.mcmeta")).ok()
        } else {
            zip::read(&path, "pack.mcmeta")
        };
        for toggle in meta.and_then(|bytes| Json::read(&bytes)).map(|m| toggles(&m)).unwrap_or_default() {
            if !out.iter().any(|known| known.key() == toggle.key()) {
                out.push(toggle);
            }
        }
    }
    out
}

/// The player's choices, by [`Toggle::key`]; an option not in here has its default.
pub type Choices = BTreeMap<String, bool>;

pub fn read_choices(file: &Path) -> Choices {
    let json = std::fs::read(file).ok().and_then(|bytes| Json::read(&bytes));
    let entries = json.as_ref().map(Json::entries).unwrap_or_default();
    entries.iter().filter_map(|(key, on)| Some((key.clone(), on.bool()?))).collect()
}

pub fn write_choices(file: &Path, choices: &Choices) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let json = Json::Object(choices.iter().map(|(key, on)| (key.clone(), Json::Bool(*on))).collect());
    std::fs::write(file, json.write())
}

/// The folders of a pack its options turn on (`fabric:overlays`), in the pack's order.
pub fn overlays(meta: &Json, toggles: &[Toggle], choices: &Choices) -> Vec<String> {
    let entries = meta.get("fabric:overlays").and_then(|o| o.get("entries"));
    let on = |entry: &&Json| entry.get("condition").is_none_or(|c| holds(c, toggles, choices));
    let entries = entries.map(Json::items).unwrap_or_default().iter().filter(on);
    entries.filter_map(|entry| entry.text("directory")).map(str::to_owned).collect()
}

fn holds(condition: &Json, toggles: &[Toggle], choices: &Choices) -> bool {
    let mut values = ["values", "value"].iter().filter_map(|key| condition.get(key));
    match condition.text("condition").unwrap_or_default() {
        "catharsis:config" => {
            let (pack, id) = (condition.text("pack").unwrap_or_default(), condition.text("id").unwrap_or_default());
            let Some(toggle) = toggles.iter().find(|t| t.pack == pack && t.id == id) else { return false };
            let on = choices.get(&toggle.key()).copied().unwrap_or(toggle.default);
            let asked = condition.get("value").and_then(|v| v.bool().or_else(|| v.str()?.parse().ok()));
            on == asked.unwrap_or(true)
        }
        "fabric:true" => true,
        "fabric:not" => values.next().is_some_and(|inner| !holds(inner, toggles, choices)),
        "fabric:and" => values.next().is_some_and(|all| all.items().iter().all(|c| holds(c, toggles, choices))),
        "fabric:or" => values.next().is_some_and(|any| any.items().iter().any(|c| holds(c, toggles, choices))),
        // The pack asks whether it runs with Catharsis: here it does.
        "fabric:all_mods_loaded" => values.next().is_some_and(|all| all.strings().iter().all(|id| id == "catharsis")),
        "fabric:any_mods_loaded" => values.next().is_some_and(|any| any.strings().iter().any(|id| id == "catharsis")),
        _ => false,
    }
}

/// Whether a pack made for Catharsis draws its models over the ones Hypixel's own pack gives
/// items; `None` for another pack. It does unless the pack says otherwise: Catharsis only gives
/// way when the packs load with the player already on SkyBlock, and Hypixel sends its pack
/// before that.
pub fn overrides_hypixel(meta: &Json) -> Option<bool> {
    let asked = section(meta)?.get("override_hypixel_pack");
    Some(asked.and_then(Json::bool).unwrap_or(true))
}

// ---- definitions ----------------------------------------------------------------------------

/// Where the mod's own resources keep the menus Catharsis brings.
const OWN_MENUS: &str = "assets/catharsis/repo/guis.json";
const OWN_TEXTURES: &str = "assets/catharsis/repo/misc_items.json";

/// Everything the packs in use define.
#[derive(Default)]
pub struct Loaded {
    pub items: HashMap<String, Needs>,
    /// The item a player head with a certain skin stands for.
    textures: HashMap<String, Vec<String>>,
    pub armors: BTreeMap<String, Armor>,
    pub menus: Vec<Definition>,
    pub blocks: Blocks,
    pub spans: Spans,
    pub overrides_hypixel: bool,
}

/// The resources the game loads beside the packs': rewritten item definitions and equipment.
pub type Generated = BTreeMap<String, Vec<u8>>;

impl Loaded {
    /// Reads the packs. With nothing of Catharsis in them, nothing is loaded or generated, and
    /// the game stays as it is.
    pub fn read(files: &dyn Files) -> (Loaded, Generated) {
        let names = files.list("assets/");
        let read = |path: &str| files.read(path).and_then(|bytes| Json::read(&bytes));
        let mut loaded = Loaded::default();
        let mut made = Made::default();
        let mut spans = HashMap::new();
        let mut packs = false;
        for path in names.iter().filter(|path| path.ends_with(".json") && !path.starts_with("assets/catharsis/repo/")) {
            let Some((namespace, rest)) = path.strip_prefix("assets/").and_then(|p| p.split_once('/')) else {
                continue;
            };
            let Some((folder, name)) = rest.rsplit_once(".json").and_then(|(rest, _)| {
                let folders = ["items/", "catharsis/armors/", "catharsis/guis/", "catharsis/timespans/", "misc_items"];
                folders.into_iter().find_map(|folder| Some((folder, rest.strip_prefix(folder)?)))
            }) else {
                continue;
            };
            let id = format!("{namespace}:{name}");
            match folder {
                "items/" => {
                    let Some(bytes) = files.read(path) else { continue };
                    // Most definitions are the game's own: only those that name what this mod
                    // answers are parsed.
                    let names_ours = [&b"catharsis:"[..], b"item_model"];
                    if !names_ours.iter().any(|ours| bytes.windows(ours.len()).any(|w| w == *ours)) {
                        continue;
                    }
                    let Some((json, needs)) = Json::read(&bytes).and_then(|json| rewrite(&json)) else { continue };
                    made.files.insert(path.clone(), json.write().into_bytes());
                    loaded.items.insert(id, needs);
                }
                "catharsis/armors/" => {
                    if let Some(json) = read(path) {
                        loaded.armors.insert(id.clone(), Armor::read(&id, &json, files, &mut made));
                    }
                }
                "catharsis/guis/" => loaded.menus.extend(read(path).and_then(|json| Definition::read(&json))),
                "catharsis/timespans/" => {
                    spans.extend(read(path).and_then(|json| span(&json)).map(|span| (id, span)));
                }
                _ if namespace == "catharsis" && name.is_empty() => {
                    loaded.add_textures(read(path).as_ref());
                }
                _ => continue,
            }
            packs = true;
        }
        loaded.blocks = Blocks::load(files, &names);
        // A pack may hold nothing but models under `skyblock:`.
        packs |= !loaded.blocks.is_empty()
            || names.iter().any(|name| name.starts_with("assets/skyblock/items/") || name.starts_with("assets/skyblock_gui/items/"));
        if !packs {
            return (Loaded::default(), Generated::new());
        }
        loaded.add_textures(read(OWN_TEXTURES).as_ref());
        if let Some(own) = read(OWN_MENUS) {
            loaded.menus.extend(own.items().iter().filter_map(Definition::read));
        }
        gui::sort(&mut loaded.menus);
        loaded.spans = Spans::new(spans);
        (loaded, made.files)
    }

    fn add_textures(&mut self, json: Option<&Json>) {
        let entries = json.and_then(|json| json.get("textures")).map(Json::entries).unwrap_or_default();
        for (id, textures) in entries {
            for texture in textures.strings() {
                self.textures.entry(texture).or_default().push(resource(id));
            }
        }
    }

    /// The pack's model for a stack, where `has` knows which models there are.
    pub fn model(&self, stack: &dyn Stack, has: &dyn Fn(&str) -> bool) -> Option<String> {
        if let Some(item) = SkyItem::of(stack) {
            return item.models().into_iter().find(|id| has(id));
        }
        if self.textures.is_empty() || stack.item() != "minecraft:player_head" {
            return None;
        }
        self.textures.get(&head_texture(stack)?)?.iter().find(|id| has(id)).cloned()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub struct Fake(BTreeMap<String, Vec<u8>>);

    impl Fake {
        pub fn new(files: &[(&str, &str)]) -> Fake {
            Fake(files.iter().map(|(name, text)| ((*name).to_owned(), text.as_bytes().to_vec())).collect())
        }
    }

    impl Files for Fake {
        fn list(&self, prefix: &str) -> Vec<String> {
            self.0.keys().filter(|name| name.starts_with(prefix)).cloned().collect()
        }
        fn read(&self, name: &str) -> Option<Vec<u8>> {
            self.0.get(name).cloned()
        }
    }

    const META: &str = r#"{"catharsis:pack/v1":{"id":"my pack","config":[
            {"type":"boolean","id":"a","title":"A","default":true},
            {"type":"tab","title":"More","options":[{"type":"boolean","id":"b","title":{"text":"B"}}]}]},
        "fabric:overlays":{"entries":[
            {"directory":"on","condition":{"condition":"catharsis:config","pack":"my pack","id":"a"}},
            {"directory":"off","condition":{"condition":"catharsis:config","pack":"my pack","id":"b"}},
            {"directory":"not","condition":{"condition":"fabric:not","value":{"condition":"catharsis:config","pack":"my pack","id":"b"}}},
            {"directory":"else","condition":{"condition":"other:thing"}},
            {"directory":"always"}]}}"#;

    #[test]
    fn options_turn_folders_on() {
        let meta = Json::parse(META).unwrap();
        let toggles = toggles(&meta);
        assert_eq!(toggles.iter().map(Toggle::key).collect::<Vec<_>>(), ["my_pack__a", "my_pack__b"]);
        assert_eq!(overlays(&meta, &toggles, &Choices::new()), ["on", "not", "always"]);
        let choices = Choices::from([("my_pack__a".into(), false), ("my_pack__b".into(), true)]);
        assert_eq!(overlays(&meta, &toggles, &choices), ["off", "always"]);
    }

    #[test]
    fn draws_over_hypixel_unless_told_not_to() {
        let over = |meta: &str| overrides_hypixel(&Json::parse(meta).unwrap());
        assert_eq!(over(META), Some(true));
        let no = r#"{"catharsis:pack/v1":{"id":"a","override_hypixel_pack":false}}"#;
        assert_eq!(over(no), Some(false));
        assert_eq!(over(r#"{"pack":{}}"#), None);
    }

    #[test]
    fn choices_are_kept() {
        let folder = std::env::temp_dir().join(format!("catharsis-choices-{}", std::process::id()));
        let file = folder.join("a/packs.json");
        let choices = Choices::from([("x".into(), false)]);
        write_choices(&file, &choices).unwrap();
        assert_eq!(read_choices(&file), choices);
        assert!(read_choices(&folder.join("none")).is_empty());
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn nothing_changes_without_a_catharsis_pack() {
        let files = Fake::new(&[
            ("assets/minecraft/items/stone.json", r#"{"model":{"type":"minecraft:model","model":"block/stone"}}"#),
            (OWN_MENUS, r#"[{"target":{"type":"title","title":".*"},"layout":[]}]"#),
        ]);
        let (loaded, generated) = Loaded::read(&files);
        assert!(generated.is_empty() && loaded.menus.is_empty());
    }

    #[test]
    fn finds_models_of_items_and_heads() {
        use crate::sky::tests::Fake as Item;
        let files = Fake::new(&[
            ("assets/skyblock/items/a.json", r#"{"model":{"type":"catharsis:fallthrough"}}"#),
            ("assets/catharsis/misc_items.json", r#"{"textures":{"skyblock:pets/bat":"abc"}}"#),
            (OWN_TEXTURES, r#"{"textures":{"skyblock:misc/coin":["coin"]}}"#),
        ]);
        let (loaded, generated) = Loaded::read(&files);
        assert!(loaded.items["skyblock:a"].fallthrough && generated.len() == 1);
        let model = |item: &Item| loaded.model(item, &|id| id != "skyblock:none");
        let sky = Item::new("minecraft:stone", r#"{"minecraft:custom_data":{"id":"A"}}"#);
        assert_eq!(model(&sky).as_deref(), Some("skyblock:a"));
        let head = Item::new("minecraft:player_head", r#"{"minecraft:profile":{"properties":[{"name":"textures","value":"coin"}]}}"#);
        assert_eq!(model(&head).as_deref(), Some("skyblock:misc/coin"));
        assert_eq!(model(&Item::new("minecraft:stone", "{}")), None);
    }
}
