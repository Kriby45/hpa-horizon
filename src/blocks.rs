//! Block replacements: which virtual block state draws a block, by island, area, time,
//! properties and neighbours.
//!
//! The game draws a block the same everywhere, so an island gets up to two sets of block
//! states: the *plain* one, where nothing that depends on a place holds, and the *placed* one,
//! where it does. A section that has such places mixes the two.

use std::collections::{BTreeMap, HashMap};

use crate::json::Json;
use crate::pack::{Files, resource};
use crate::world::{Area, Pos, World, island, position};

type Properties = Vec<(String, String)>;

#[derive(Clone, Debug)]
enum Condition {
    And(Vec<Condition>),
    Or(Vec<Condition>),
    Not(Box<Condition>),
    Island(Vec<&'static str>),
    Span(String),
    Properties(Vec<(String, Vec<String>)>),
    Relative(Pos, Box<Condition>),
    Id(Vec<String>),
    Always,
    Never,
}

#[derive(Clone, Debug)]
enum Replacement {
    Redirect(String),
    Areas(Vec<(Area, Replacement)>),
    If(Condition, Box<Replacement>, Option<Box<Replacement>>),
    First(Vec<Replacement>),
    None,
}

/// A block of the world as the rules read it.
#[derive(Clone, Debug, Default)]
pub struct Block {
    pub id: String,
    pub properties: Properties,
}

/// What is taken for granted where a rule depends on a place.
#[derive(Clone, Copy)]
enum Place<'a> {
    /// No such rule holds, or every one does.
    All(bool),
    At(Pos, &'a dyn Fn(Pos) -> Option<Block>),
}

fn strings(json: &Json, keys: [&str; 2]) -> Vec<String> {
    keys.iter().find_map(|key| json.get(key)).map(Json::strings).unwrap_or_default()
}

impl Condition {
    fn read(json: &Json) -> Condition {
        let kind = json.text("type").unwrap_or_default();
        let all = || json.get("conditions").map(Json::items).unwrap_or_default().iter().map(Condition::read).collect();
        let inner = || Box::new(json.get("condition").map_or(Condition::Never, Condition::read));
        match kind.strip_prefix("catharsis:").unwrap_or(kind) {
            "and" | "all" => Condition::And(all()),
            "or" | "any" => Condition::Or(all()),
            "not" => Condition::Not(inner()),
            "in_island" => {
                Condition::Island(strings(json, ["island", "islands"]).iter().filter_map(|n| island(n)).collect())
            }
            "timespan" => Condition::Span(json.text("timespan").unwrap_or_default().to_owned()),
            "properties" => {
                let entries = json.get("properties").map(Json::entries).unwrap_or_default();
                let words = |v: &Json| match v {
                    Json::List(_) | Json::Text(_) => v.strings(),
                    other => vec![other.write()],
                };
                Condition::Properties(entries.iter().map(|(k, v)| (k.clone(), words(v))).collect())
            }
            "relative" => match json.get("offset").and_then(position) {
                Some(offset) => Condition::Relative(offset, inner()),
                None => Condition::Never,
            },
            "id" | "block" => Condition::Id(strings(json, ["block", "blocks"])),
            "always" => Condition::Always,
            _ => Condition::Never,
        }
    }

    fn holds(&self, block: &Block, place: Place<'_>, world: &World) -> bool {
        match self {
            Condition::And(all) => all.iter().all(|c| c.holds(block, place, world)),
            Condition::Or(any) => any.iter().any(|c| c.holds(block, place, world)),
            Condition::Not(condition) => !condition.holds(block, place, world),
            Condition::Island(islands) => world.island.is_some_and(|here| islands.contains(&here)),
            Condition::Span(id) => world.timespan(id),
            Condition::Properties(asked) => asked.iter().all(|(key, values)| {
                block.properties.iter().any(|(k, v)| k == key && values.contains(v))
            }),
            Condition::Relative(offset, condition) => match place {
                Place::All(holds) => holds,
                Place::At(pos, look) => {
                    let there = [0, 1, 2].map(|i| pos[i] + offset[i]);
                    look(there).is_some_and(|block| condition.holds(&block, Place::At(there, look), world))
                }
            },
            Condition::Id(ids) => ids.iter().any(|id| resource(id) == resource(&block.id)),
            Condition::Always => true,
            Condition::Never => false,
        }
    }

    fn any(&self, test: &dyn Fn(&Condition) -> bool) -> bool {
        test(self)
            || match self {
                Condition::And(all) | Condition::Or(all) => all.iter().any(|c| c.any(test)),
                Condition::Not(inner) => inner.any(test),
                _ => false,
            }
    }
}

impl Replacement {
    fn read(json: &Json, areas: &HashMap<String, Area>) -> Replacement {
        let kind = json.text("type").unwrap_or_default();
        let one = |key: &str| json.get(key).map(|r| Replacement::read(r, areas));
        match kind.strip_prefix("catharsis:").unwrap_or(kind) {
            "redirect" => json.text("virtual_state").map_or(Replacement::None, |id| Replacement::Redirect(resource(id))),
            "per_area" => {
                let entries = json.get("entries").map(Json::entries).unwrap_or_default().iter();
                let read = |(id, r): &(String, Json)| Some((areas.get(&resource(id))?.clone(), Replacement::read(r, areas)));
                Replacement::Areas(entries.filter_map(read).collect())
            }
            "conditional" => Replacement::If(
                json.get("condition").map_or(Condition::Never, Condition::read),
                Box::new(one("definition").unwrap_or(Replacement::None)),
                one("fallback").map(Box::new),
            ),
            "layered" | "random" => {
                let all = ["definitions", "entries", "layers"].iter().find_map(|key| json.get(key));
                let all = all.map(Json::items).unwrap_or_default().iter();
                // A weighted entry holds its definition.
                let read = |r: &Json| Replacement::read(r.get("definition").filter(|_| r.get("type").is_none()).unwrap_or(r), areas);
                Replacement::First(all.map(read).collect())
            }
            _ => Replacement::None,
        }
    }

    fn choose(&self, block: &Block, place: Place<'_>, world: &World) -> Option<&str> {
        match self {
            Replacement::Redirect(id) => Some(id),
            Replacement::Areas(entries) => entries
                .iter()
                .filter(|(area, _)| match place {
                    Place::All(holds) => area.on(world.island) && (holds || !area.partial()),
                    Place::At(pos, _) => area.contains(world.island, pos),
                })
                .find_map(|(_, r)| r.choose(block, place, world)),
            Replacement::If(condition, then, otherwise) => {
                if condition.holds(block, place, world) {
                    then.choose(block, place, world)
                } else {
                    otherwise.as_ref()?.choose(block, place, world)
                }
            }
            Replacement::First(all) => all.iter().find_map(|r| r.choose(block, place, world)),
            Replacement::None => None,
        }
    }

    fn any(&self, test: &dyn Fn(&Condition) -> bool) -> bool {
        match self {
            Replacement::Areas(entries) => entries.iter().any(|(_, r)| r.any(test)),
            Replacement::If(condition, then, otherwise) => {
                condition.any(test) || then.any(test) || otherwise.as_ref().is_some_and(|r| r.any(test))
            }
            Replacement::First(all) => all.iter().any(|r| r.any(test)),
            _ => false,
        }
    }

    fn redirects<'a>(&'a self, out: &mut Vec<&'a str>) {
        match self {
            Replacement::Redirect(id) => out.push(id),
            Replacement::Areas(entries) => entries.iter().for_each(|(_, r)| r.redirects(out)),
            Replacement::If(_, then, otherwise) => {
                then.redirects(out);
                if let Some(otherwise) = otherwise {
                    otherwise.redirects(out);
                }
            }
            Replacement::First(all) => all.iter().for_each(|r| r.redirects(out)),
            Replacement::None => {}
        }
    }
}

struct Rule {
    replacement: Replacement,
    /// The block's own block states.
    original: Json,
}

/// The block states two sets of an island differ from the pack's in, by resource path.
pub type States = BTreeMap<String, Vec<u8>>;

#[derive(Default)]
pub struct Blocks {
    rules: BTreeMap<String, Rule>,
    states: HashMap<String, Json>,
    /// The sprites of every virtual state's models.
    pub sprites: Vec<String>,
}

fn parts(path: &str, folder: &str) -> Option<String> {
    let (namespace, rest) = path.strip_prefix("assets/")?.split_once('/')?;
    let name = rest.strip_prefix(folder)?.strip_suffix(".json")?;
    Some(format!("{namespace}:{name}"))
}

/// `assets/<namespace>/<folder><path>.json` of the resource `id`.
fn path(id: &str, folder: &str) -> String {
    let id = resource(id);
    let (namespace, name) = id.split_once(':').unwrap_or(("minecraft", &id));
    format!("assets/{namespace}/{folder}{name}.json")
}

impl Blocks {
    pub fn load(files: &dyn Files, names: &[String]) -> Blocks {
        let read = |path: &str| files.read(path).and_then(|bytes| Json::read(&bytes));
        let all = |folder: &'static str| {
            names.iter().filter_map(move |path| Some((parts(path, folder)?, read(path)?)))
        };
        let areas = all("catharsis/areas/").map(|(id, json)| (id, Area::read(&json))).collect();
        let states: HashMap<_, _> = all("catharsis/virtual_block_states/").collect();
        let rules: BTreeMap<_, _> = all("catharsis/block_replacements/")
            .filter_map(|(id, json)| {
                let original = read(&path(&id, "blockstates/"))?;
                Some((id, Rule { replacement: Replacement::read(&json, &areas), original }))
            })
            .collect();
        let mut used = Vec::new();
        rules.values().for_each(|rule| rule.replacement.redirects(&mut used));
        let mut models = Vec::new();
        used.iter().filter_map(|id| states.get(*id)).for_each(|state| models_of(state, &mut models));
        let sprites = sprites(&read, models);
        Blocks { rules, states, sprites }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// A key that changes when the sets of [`Self::states`] may: the island, and the time
    /// where some rule asks for it.
    pub fn key(&self, world: &World) -> Option<String> {
        let here = |rule: &Rule| {
            [true, false].iter().any(|holds| {
                let block = |properties| Block { id: String::new(), properties };
                let mut all = variants(&rule.original).map(|(_, p, _)| block(p)).collect::<Vec<_>>();
                all.push(Block::default());
                all.iter().any(|b| rule.replacement.choose(b, Place::All(*holds), world).is_some())
            })
        };
        let active: Vec<_> = self.rules.values().filter(|rule| here(rule)).collect();
        if active.is_empty() {
            return None;
        }
        let mut key = world.island.unwrap_or_default().to_owned();
        for rule in self.rules.values() {
            rule.replacement.any(&|condition| matches!(condition, Condition::Span(_))).then(|| {
                for holds in [true, false] {
                    for (_, properties, _) in variants(&rule.original) {
                        let block = Block { id: String::new(), properties };
                        let chosen = rule.replacement.choose(&block, Place::All(holds), world);
                        key.push('|');
                        key.push_str(chosen.unwrap_or_default());
                    }
                }
            });
        }
        Some(key)
    }

    /// The block states of the island where what depends on a place holds (`placed`) or not.
    pub fn states(&self, world: &World, placed: bool) -> States {
        let place = Place::All(placed);
        let changed = self.rules.iter().filter_map(|(id, rule)| {
            let by_state = rule.replacement.any(&|c| matches!(c, Condition::Properties(_)));
            let json = if by_state {
                self.by_state(id, rule, place, world)?
            } else {
                let block = Block { id: id.clone(), properties: Vec::new() };
                self.states.get(rule.replacement.choose(&block, place, world)?)?.clone()
            };
            Some((path(id, "blockstates/"), json.write().into_bytes()))
        });
        changed.collect()
    }

    /// The block's own variants, with the ones a rule picks by their properties replaced.
    fn by_state(&self, id: &str, rule: &Rule, place: Place<'_>, world: &World) -> Option<Json> {
        let mut changed = false;
        let mut out = Vec::new();
        for (key, properties, model) in variants(&rule.original) {
            let block = Block { id: id.to_owned(), properties };
            let replaced = rule.replacement.choose(&block, place, world).and_then(|virtual_state| {
                let state = self.states.get(virtual_state)?;
                variants(state)
                    .find(|(_, asked, _)| asked.iter().all(|p| block.properties.contains(p)))
                    .map(|(_, _, model)| model.clone())
            });
            changed |= replaced.is_some();
            out.push((key.to_owned(), replaced.unwrap_or_else(|| model.clone())));
        }
        changed.then(|| Json::object([("variants", Json::Object(out))]))
    }

    /// The blocks whose look on the island depends on a place.
    pub fn placed(&self, world: &World) -> Vec<String> {
        let (plain, placed) = (self.states(world, false), self.states(world, true));
        let differs = |id: &&String| {
            let path = path(id, "blockstates/");
            plain.get(&path) != placed.get(&path)
        };
        self.rules.keys().filter(differs).cloned().collect()
    }

    /// Whether the block at `pos` looks as in the placed set.
    pub fn is_placed(&self, block: &Block, pos: Pos, look: &dyn Fn(Pos) -> Option<Block>, world: &World) -> bool {
        self.rules.get(&block.id).is_some_and(|rule| {
            let choose = |place| rule.replacement.choose(block, place, world);
            let chosen = choose(Place::At(pos, look));
            chosen == choose(Place::All(true)) && chosen != choose(Place::All(false))
        })
    }
}

/// The variants of a block state file: each key, its properties and its model.
fn variants(states: &Json) -> impl Iterator<Item = (&str, Properties, &Json)> {
    states.get("variants").map(Json::entries).unwrap_or_default().iter().map(|(key, model)| {
        let pair = |part: &str| part.split_once('=').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned()));
        (key.as_str(), key.split(',').filter_map(pair).collect(), model)
    })
}

fn models_of(state: &Json, out: &mut Vec<String>) {
    match state {
        Json::List(items) => items.iter().for_each(|item| models_of(item, out)),
        Json::Object(entries) => {
            for (key, value) in entries {
                match value.str() {
                    Some(id) if key == "model" => out.push(resource(id)),
                    _ => models_of(value, out),
                }
            }
        }
        _ => {}
    }
}

/// The sprites `models` and their parents name.
fn sprites(read: &dyn Fn(&str) -> Option<Json>, mut models: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = std::collections::BTreeSet::new();
    while let Some(id) = models.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(model) = read(&path(&id, "models/")) else { continue };
        models.extend(model.text("parent").map(resource));
        for (_, texture) in model.get("textures").map(Json::entries).unwrap_or_default() {
            // A texture is its name, or an object with the name and how it is drawn.
            let name = texture.str().or_else(|| texture.text("sprite"));
            out.extend(name.filter(|name| !name.starts_with('#')).map(resource));
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::tests::Fake;

    fn load() -> Blocks {
        let files = Fake::new(&[
            ("assets/p/catharsis/areas/mines.json", r#"{"type":"on_island","islands":"mining_3"}"#),
            ("assets/p/catharsis/areas/hole.json", r#"{"type":"simple","box":{"min":[0,0,0],"max":[9,9,9]},"islands":"mining_3"}"#),
            ("assets/p/catharsis/virtual_block_states/a.json", r#"{"variants":{"":{"model":"p:block/a"}}}"#),
            ("assets/p/catharsis/virtual_block_states/b.json", r#"{"variants":{"":{"model":"p:block/b"}}}"#),
            ("assets/p/models/block/a.json", r##"{"parent":"block/cube_all","textures":{"all":"p:block/a","x":"#all"}}"##),
            ("assets/p/models/block/b.json", r#"{"parent":"p:block/a","textures":{"all":"p:block/b"}}"#),
            ("assets/minecraft/blockstates/stone.json", r#"{"variants":{"":{"model":"block/stone"}}}"#),
            ("assets/minecraft/blockstates/clay.json", r#"{"variants":{"":{"model":"block/clay"}}}"#),
            ("assets/minecraft/blockstates/stem.json", r#"{"variants":{"age=1":{"model":"block/s1"},"age=2":{"model":"block/s2"}}}"#),
            ("assets/minecraft/catharsis/block_replacements/stone.json", r#"{"type":"per_area","entries":{
                "p:hole":{"type":"redirect","virtual_state":"p:a"},"p:mines":{"type":"redirect","virtual_state":"p:b"}}}"#),
            ("assets/minecraft/catharsis/block_replacements/clay.json", r#"{"type":"per_area","entries":{"p:mines":{"type":"redirect","virtual_state":"p:a"}}}"#),
            ("assets/minecraft/catharsis/block_replacements/stem.json", r#"{"type":"conditional","definition":{"type":"redirect","virtual_state":"p:a"},
                "condition":{"type":"and","conditions":[{"type":"in_island","island":"GARDEN"},{"type":"timespan","timespan":"is_night"},
                {"type":"properties","properties":{"age":"2"}},{"type":"relative","offset":"0:-1:0","condition":{"type":"not","condition":{"type":"id","block":"minecraft:farmland"}}}]}}"#),
        ]);
        let names = files.list("assets/");
        Blocks::load(&files, &names)
    }

    fn at(island: &'static str, time: i64) -> World {
        World { island: Some(island), time, ..World::default() }
    }

    #[test]
    fn islands_and_boxes() {
        let blocks = load();
        assert_eq!(blocks.sprites, ["p:block/a", "p:block/b"]);
        assert_eq!(blocks.key(&at("hub", 0)), None);
        let mines = at("mining_3", 0);
        assert!(blocks.key(&mines).is_some());
        let stone = |placed| {
            let states = blocks.states(&mines, placed);
            String::from_utf8(states["assets/minecraft/blockstates/stone.json"].clone()).unwrap()
        };
        assert!(stone(false).contains("p:block/b") && stone(true).contains("p:block/a"));
        assert_eq!(blocks.placed(&mines), ["minecraft:stone"]);
        let block = Block { id: "minecraft:stone".into(), properties: Vec::new() };
        let nothing = |_: Pos| None;
        assert!(blocks.is_placed(&block, [1, 1, 1], &nothing, &mines));
        assert!(!blocks.is_placed(&block, [10, 1, 1], &nothing, &mines));
    }

    #[test]
    fn stems_by_age_time_and_ground() {
        let blocks = load();
        let night = at("garden", 13_000);
        assert_eq!(blocks.key(&at("garden", 1)), None);
        assert!(blocks.key(&night).is_some());
        let states = blocks.states(&night, true);
        let stem = Json::read(&states["assets/minecraft/blockstates/stem.json"]).unwrap();
        let model = |key| stem.get("variants").unwrap().get(key).unwrap().text("model").unwrap().to_owned();
        assert_eq!((model("age=1"), model("age=2")), ("block/s1".into(), "p:block/a".into()));
        assert!(blocks.states(&night, false).is_empty());
        let stem = |age: &str| Block { id: "minecraft:stem".into(), properties: vec![("age".into(), age.into())] };
        let on = |ground: &'static str| move |_: Pos| Some(Block { id: ground.into(), properties: Vec::new() });
        assert!(blocks.is_placed(&stem("2"), [0; 3], &on("minecraft:dirt"), &night));
        assert!(!blocks.is_placed(&stem("2"), [0; 3], &on("minecraft:farmland"), &night));
        assert!(!blocks.is_placed(&stem("1"), [0; 3], &on("minecraft:dirt"), &night));
    }
}
