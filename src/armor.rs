//! Armour definitions: every texture a definition can end in becomes an equipment asset of
//! its own, and a worn stack is given the asset its definition chooses.

use std::collections::BTreeMap;

use crate::items::{property_of, whens};
use crate::json::Json;
use crate::pack::{Files, resource};
use crate::sky::{SkyItem, Stack, property};
use crate::world::World;

#[derive(Debug)]
pub enum Armor {
    Asset(String),
    Select { property: Json, cases: Vec<(Vec<String>, Armor)>, fallback: Box<Armor> },
    If { property: Json, on_true: Box<Armor>, on_false: Box<Armor> },
    Range { property: Json, scale: f64, entries: Vec<(f64, Armor)>, fallback: Box<Armor> },
    /// The armour as it is without the pack.
    Missing,
}

/// The files made for the definitions: equipment assets, and textures under another name.
#[derive(Default)]
pub struct Made {
    pub files: BTreeMap<String, Vec<u8>>,
    assets: usize,
}

const KINDS: [&str; 2] = ["humanoid", "humanoid_leggings"];

impl Armor {
    /// `id` names the definition; `made` collects the files it needs.
    pub fn read(id: &str, json: &Json, files: &dyn Files, made: &mut Made) -> Armor {
        let model = json.get("model").filter(|m| m.get("type").is_some()).unwrap_or(json);
        Self::node(id, model, files, made)
    }

    fn node(id: &str, json: &Json, files: &dyn Files, made: &mut Made) -> Armor {
        let mut child = |json: Option<&Json>| {
            Box::new(json.map_or(Armor::Missing, |json| Self::node(id, json, files, made)))
        };
        let kind = json.text("type").unwrap_or_default();
        match kind.rsplit(':').next().unwrap_or_default() {
            "texture" => {
                let layers = ["layers", "textures", "texture"].iter().find_map(|key| json.get(key));
                let layers = layers.map(Json::strings).unwrap_or_default();
                if layers.is_empty() { Armor::Missing } else { Armor::Asset(asset(id, &layers, files, made)) }
            }
            "select" => {
                let cases = json.get("cases").map(Json::items).unwrap_or_default();
                let cases = cases.iter().map(|c| (whens(c), *child(c.get("model")))).collect();
                Armor::Select { property: property_of(json), cases, fallback: child(json.get("fallback")) }
            }
            "condition" => Armor::If {
                property: property_of(json),
                on_true: child(json.get("on_true")),
                on_false: child(json.get("on_false")),
            },
            "range_dispatch" => {
                let entries = json.get("entries").map(Json::items).unwrap_or_default();
                let threshold = |e: &Json| e.get("threshold").and_then(Json::number).unwrap_or(0.0);
                let mut entries: Vec<_> =
                    entries.iter().map(|e| (threshold(e), *child(e.get("model")))).collect();
                entries.sort_by(|a, b| a.0.total_cmp(&b.0));
                Armor::Range {
                    property: property_of(json),
                    scale: json.get("scale").and_then(Json::number).unwrap_or(1.0),
                    entries,
                    fallback: child(json.get("fallback")),
                }
            }
            _ => Armor::Missing,
        }
    }

    /// The equipment asset for a worn stack.
    pub fn asset(&self, stack: &dyn Stack, world: &World) -> Option<&str> {
        match self {
            Armor::Asset(id) => Some(id),
            Armor::Select { property: asked, cases, fallback } => {
                let value = property(asked, stack, world).text();
                let case = cases.iter().find(|(whens, _)| value.as_ref().is_some_and(|v| whens.contains(v)));
                case.map_or(&**fallback, |(_, armor)| armor).asset(stack, world)
            }
            Armor::If { property: asked, on_true, on_false } => {
                let armor = if property(asked, stack, world).bool() { on_true } else { on_false };
                armor.asset(stack, world)
            }
            Armor::Range { property: asked, scale, entries, fallback } => {
                let value = property(asked, stack, world).number() * scale;
                let entry = entries.iter().rev().find(|(threshold, _)| value >= *threshold);
                entry.map_or(&**fallback, |(_, armor)| armor).asset(stack, world)
            }
            Armor::Missing => None,
        }
    }
}

/// Makes the equipment asset whose layers are the textures `layers`.
fn asset(id: &str, layers: &[String], files: &dyn Files, made: &mut Made) -> String {
    let name = format!("armor/{}/{}", id.replace(':', "/"), made.assets);
    made.assets += 1;
    let mut kinds = Vec::new();
    let place = |texture: &str| {
        let texture = resource(texture);
        let (namespace, path) = texture.split_once(':')?;
        let name = path.strip_prefix("textures/entity/equipment/")?.strip_suffix(".png")?;
        let (kind, name) = name.split_once('/')?;
        KINDS.contains(&kind).then(|| (kind.to_owned(), format!("{namespace}:{name}")))
    };
    let placed: Vec<_> = layers.iter().filter_map(|texture| place(texture)).collect();
    let same = placed.len() == layers.len() && placed.iter().all(|(kind, _)| *kind == placed[0].0);
    if same {
        // The textures lie where the game looks for a layer of their kind.
        let names = placed.iter().map(|(_, name)| Json::object([("texture", name.as_str().into())]));
        kinds.push((placed[0].0.clone(), Json::List(names.collect())));
    } else {
        // Elsewhere: copies go where either kind of layer finds them.
        for kind in KINDS {
            let mut names = Vec::new();
            for (i, texture) in layers.iter().enumerate() {
                let texture = resource(texture);
                let Some((namespace, path)) = texture.split_once(':') else { continue };
                let Some(bytes) = files.read(&format!("assets/{namespace}/{path}")) else { continue };
                let copy = format!("{name}/{i}");
                made.files.insert(format!("assets/catharsis/textures/entity/equipment/{kind}/{copy}.png"), bytes);
                names.push(Json::object([("texture", format!("catharsis:{copy}").as_str().into())]));
            }
            kinds.push((kind.to_owned(), Json::List(names)));
        }
    }
    let json = Json::object([("layers", Json::Object(kinds))]);
    made.files.insert(format!("assets/catharsis/equipment/{name}.json"), json.write().into_bytes());
    format!("catharsis:{name}")
}

/// The definition of a worn stack: by its SkyBlock id, else by the model the server gave it.
pub fn of<'a>(all: &'a BTreeMap<String, Armor>, stack: &dyn Stack) -> Option<&'a Armor> {
    let by_id = SkyItem::of(stack).and_then(|item| item.models().iter().find_map(|id| all.get(id)));
    by_id.or_else(|| all.get(&resource(stack.component("minecraft:item_model")?.str()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::tests::Fake as Pack;
    use crate::sky::tests::Fake;

    #[test]
    fn chooses_by_class() {
        let files = Pack::new(&[("assets/p/textures/odd.png", "png")]);
        let json = r#"{"model":{"type":"minecraft:select","property":"catharsis:dungeon_class","cases":[
            {"when":"mage","model":{"type":"catharsis:texture","layers":["p:textures/entity/equipment/humanoid/mage.png"]}},
            {"when":["tank","archer"],"model":{"type":"catharsis:texture","layers":["p:textures/odd.png"]}}],
            "fallback":{"type":"catharsis:texture","layers":["p:textures/entity/equipment/humanoid/x.png"]}}}"#;
        let mut made = Made::default();
        let armor = Armor::read("skyblock:adaptive_boots", &Json::parse(json).unwrap(), &files, &mut made);
        let all = BTreeMap::from([("skyblock:adaptive_boots".to_owned(), armor)]);
        let stack = Fake::new("minecraft:leather_boots", r#"{"minecraft:custom_data":{"id":"ADAPTIVE_BOOTS"}}"#);
        let layer = |class: Option<&str>| {
            let world = World { class: class.map(str::to_owned), ..World::default() };
            let id = of(&all, &stack).unwrap().asset(&stack, &world).unwrap().to_owned();
            let path = format!("assets/catharsis/equipment/{}.json", id.strip_prefix("catharsis:").unwrap());
            String::from_utf8(made.files[&path].clone()).unwrap()
        };
        assert_eq!(layer(Some("mage")), r#"{"layers":{"humanoid":[{"texture":"p:mage"}]}}"#);
        assert!(layer(None).contains("p:x"));
        let odd = layer(Some("tank"));
        assert!(odd.contains("humanoid_leggings") && odd.contains("catharsis:armor/skyblock/adaptive_boots/"));
        assert_eq!(made.files.values().filter(|bytes| *bytes == b"png").count(), 2);
        let by_model = Fake::new("minecraft:leather_boots", r#"{"minecraft:item_model":"skyblock:adaptive_boots"}"#);
        assert!(of(&all, &by_model).is_some());
        assert!(of(&all, &Fake::new("minecraft:leather_boots", "{}")).is_none());
    }
}
