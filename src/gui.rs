//! Menu definitions: which model each button of a SkyBlock menu gets, from the menu's title
//! and what its slots hold.

use std::collections::{HashMap, HashSet};

use crate::json::Json;
use crate::regex::Regex;
use crate::sky::SkyItem;
use crate::sky::{Stack, head_texture, lore, plain};
use crate::world::{World, island};

/// A slot of an open menu, without the player's own slots.
#[derive(Default)]
pub struct Slot {
    pub index: usize,
    pub name: String,
    pub lore: Vec<String>,
    pub item: String,
    pub model: String,
    pub texture: Option<String>,
    pub sky: Option<String>,
    pub hidden: bool,
}

impl Slot {
    /// `fallback` names a stack without a name of its own.
    pub fn new(index: usize, stack: &dyn Stack, fallback: &str) -> Slot {
        let named = |key: &str| stack.component(key).as_ref().map(plain).filter(|name| !name.is_empty());
        let item = stack.item().to_owned();
        let model = stack.component("minecraft:item_model");
        let display = stack.component("minecraft:tooltip_display");
        let hidden = display.as_ref().and_then(|d| d.get("hide_tooltip")?.loose_number());
        Slot {
            index,
            name: named("minecraft:custom_name")
                .or_else(|| named("minecraft:item_name"))
                .unwrap_or_else(|| fallback.to_owned()),
            lore: lore(stack),
            model: model.as_ref().and_then(Json::str).map_or_else(|| item.clone(), str::to_owned),
            item,
            texture: head_texture(stack),
            sky: SkyItem::of(stack).map(|s| s.id),
            hidden: hidden.is_some_and(|h| h != 0.0),
        }
    }
}

#[derive(Debug)]
enum Matcher {
    Equals(HashSet<String>),
    Regex(Regex),
    Never,
}

impl Matcher {
    fn read(json: &Json, key: &str) -> Matcher {
        let Some(value) = json.get(key) else { return Matcher::Never };
        // `{"name": {"mode": …, "name": …}}` nests what is usually written flat.
        if let Json::Object(_) = value {
            return Matcher::read(value, if value.get(key).is_some() { key } else { "name" });
        }
        let regex = |pattern: &str| Regex::new(pattern).map_or(Matcher::Never, Matcher::Regex);
        match json.text("mode").map(|mode| mode.strip_prefix("catharsis:").unwrap_or(mode)) {
            Some("equals") => Matcher::Equals(value.strings().into_iter().collect()),
            Some("regex") | None => value.str().map_or(Matcher::Never, regex),
            _ => Matcher::Never,
        }
    }

    fn matches(&self, text: &str) -> bool {
        match self {
            Matcher::Equals(all) => all.contains(text),
            Matcher::Regex(regex) => regex.matches(text),
            Matcher::Never => false,
        }
    }
}

#[derive(Debug)]
enum Condition {
    Title(Matcher),
    Name(Matcher),
    Lore { matcher: Matcher, from: i64, to: i64 },
    Item(HashSet<String>),
    Model(HashSet<String>),
    Texture(HashSet<String>),
    SkyBlockId(HashSet<String>),
    Hidden,
    Index(Vec<(usize, usize)>),
    At(usize, Box<Condition>),
    Beside(i64, Box<Condition>),
    Island(Vec<&'static str>),
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
    Never,
}

/// What a condition is asked about: the menu, and one slot of it.
struct At<'a> {
    title: &'a str,
    slots: &'a HashMap<usize, &'a Slot>,
    slot: Option<usize>,
    world: &'a World,
}

impl Condition {
    fn read(json: &Json) -> Condition {
        let kind = json.text("type").unwrap_or_default();
        let inner = || Box::new(json.get("condition").map_or(Condition::Never, Condition::read));
        let conditions = || json.get("conditions").map(Json::items).unwrap_or_default().iter().map(Condition::read);
        let ids = |keys: [&str; 2]| {
            let listed = keys.iter().find_map(|key| json.get(key)).map(Json::strings).unwrap_or_default();
            let full = |id: String| if id.contains(':') { id } else { format!("minecraft:{id}") };
            listed.into_iter().map(full).collect()
        };
        let set = |keys: [&str; 2]| -> HashSet<String> {
            keys.iter().find_map(|key| json.get(key)).map(Json::strings).unwrap_or_default().into_iter().collect()
        };
        let number = |key: &str| json.get(key).and_then(Json::number).map(|n| n as i64);
        match kind.strip_prefix("catharsis:").unwrap_or(kind) {
            "title" => Condition::Title(Matcher::read(json, "title")),
            "name" => Condition::Name(Matcher::read(json, "name")),
            "lore" => {
                let end = |json: &Json, key: &str| json.get(key).and_then(Json::number).map(|n| n as i64);
                let (from, to) = match json.get("line") {
                    Some(range @ Json::Object(_)) => (end(range, "from"), end(range, "to")),
                    _ => (number("line"), number("line")),
                };
                let matcher = if json.get("name").is_some() { "name" } else { "lore" };
                Condition::Lore {
                    matcher: Matcher::read(json, matcher),
                    from: from.unwrap_or(0),
                    to: to.unwrap_or(-1),
                }
            }
            "item" => Condition::Item(ids(["items", "item"])),
            "item_model" => Condition::Model(ids(["items", "item"])),
            "texture" => Condition::Texture(set(["textures", "texture"])),
            "skyblock_id" => Condition::SkyBlockId(set(["ids", "id"])),
            "is_tooltip_hidden" => Condition::Hidden,
            "slot" if json.get("condition").is_some() => {
                number("index").and_then(|n| usize::try_from(n).ok()).map_or(Condition::Never, |n| Condition::At(n, inner()))
            }
            "slot" => {
                let span = |json: &Json| {
                    let whole = |n: f64| (n >= 0.0).then_some(n as usize);
                    match json {
                        Json::Number(n) => whole(*n).map(|n| (n, n)),
                        other => {
                            let end = |a: &str, b: &str| other.get(a).or_else(|| other.get(b))?.number().and_then(whole);
                            Some((end("from", "min")?, end("to", "max")?))
                        }
                    }
                };
                let slots = ["slot", "slots", "index"].iter().find_map(|key| json.get(key));
                Condition::Index(match slots {
                    Some(Json::List(all)) => all.iter().filter_map(span).collect(),
                    Some(one) => span(one).into_iter().collect(),
                    None => Vec::new(),
                })
            }
            "relative" => number("offset").map_or(Condition::Never, |by| Condition::Beside(by, inner())),
            "island" | "in_island" | "on_island" => {
                let named = ["islands", "island"].iter().find_map(|key| json.get(key));
                let named = named.map(Json::strings).unwrap_or_default();
                Condition::Island(named.iter().filter_map(|name| island(name)).collect())
            }
            "all" => Condition::All(conditions().collect()),
            "any" => Condition::Any(conditions().collect()),
            "not" => Condition::Not(inner()),
            _ => Condition::Never,
        }
    }

    fn holds(&self, at: &At<'_>) -> bool {
        let slot = at.slot.and_then(|index| at.slots.get(&index));
        let there = |index: Option<usize>, condition: &Condition| {
            index.is_some_and(|index| {
                at.slots.contains_key(&index) && condition.holds(&At { slot: Some(index), ..*at })
            })
        };
        match self {
            Condition::Title(matcher) => matcher.matches(at.title),
            Condition::Name(matcher) => slot.is_some_and(|s| matcher.matches(&s.name)),
            Condition::Lore { matcher, from, to } => slot.is_some_and(|s| {
                let count = s.lore.len() as i64;
                if count == 0 {
                    return false;
                }
                let place = |line: i64| (count + line) % count;
                // A line beyond the lore wraps around, as in Catharsis.
                let (from, to) = (place(*from).min(place(*to)), place(*from).max(place(*to)));
                from >= 0 && matcher.matches(&s.lore[from as usize..=to as usize].join("\n"))
            }),
            Condition::Item(items) => slot.is_some_and(|s| items.contains(&s.item)),
            Condition::Model(items) => slot.is_some_and(|s| items.contains(&s.model)),
            Condition::Texture(all) => {
                slot.is_some_and(|s| s.texture.as_ref().is_some_and(|texture| all.contains(texture)))
            }
            Condition::SkyBlockId(ids) => slot.is_some_and(|s| s.sky.as_ref().is_some_and(|id| ids.contains(id))),
            Condition::Hidden => slot.is_some_and(|s| s.hidden),
            Condition::Index(spans) => {
                at.slot.is_some_and(|slot| spans.iter().any(|(from, to)| (*from..=*to).contains(&slot)))
            }
            Condition::At(index, condition) => there(Some(*index), condition),
            Condition::Beside(by, condition) => {
                there(at.slot.and_then(|slot| usize::try_from(slot as i64 + by).ok()), condition)
            }
            Condition::Island(islands) => at.world.island.is_some_and(|here| islands.contains(&here)),
            Condition::All(all) => all.iter().all(|c| c.holds(at)),
            Condition::Any(any) => any.iter().any(|c| c.holds(at)),
            Condition::Not(condition) => !condition.holds(at),
            Condition::Never => false,
        }
    }

    /// How many parts of the condition were not understood.
    fn unknown(&self) -> usize {
        match self {
            Condition::Never | Condition::Title(Matcher::Never) | Condition::Name(Matcher::Never)
            | Condition::Lore { matcher: Matcher::Never, .. } => 1,
            Condition::At(_, c) | Condition::Beside(_, c) | Condition::Not(c) => c.unknown(),
            Condition::All(all) | Condition::Any(all) => all.iter().map(Condition::unknown).sum(),
            _ => 0,
        }
    }
}

#[derive(Debug)]
pub struct Definition {
    priority: i64,
    target: Condition,
    layout: Vec<(String, Condition)>,
}

impl Definition {
    pub fn read(json: &Json) -> Option<Definition> {
        let slots = json.get("layout")?.items().iter();
        let slot = |s: &Json| Some((s.text("id")?.to_owned(), Condition::read(s.get("target")?)));
        Some(Definition {
            priority: json.get("priority").and_then(Json::number).unwrap_or(0.0) as i64,
            target: Condition::read(json.get("target")?),
            layout: slots.filter_map(slot).collect(),
        })
    }

    pub fn unknown(&self) -> usize {
        self.target.unknown() + self.layout.iter().map(|(_, c)| c.unknown()).sum::<usize>()
    }
}

/// Puts the definitions in the order they are asked: by priority, then as they were added
/// (the packs' before Catharsis' own).
pub fn sort(definitions: &mut [Definition]) {
    definitions.sort_by_key(|d| std::cmp::Reverse(d.priority));
}

/// The model of every slot some definition gives one.
pub fn models(definitions: &[Definition], title: &str, slots: &[Slot], world: &World) -> HashMap<usize, String> {
    let by_index: HashMap<usize, &Slot> = slots.iter().map(|slot| (slot.index, slot)).collect();
    let menu = At { title, slots: &by_index, slot: None, world };
    let open: Vec<_> = definitions.iter().filter(|d| d.target.holds(&menu)).collect();
    let model = |slot: &Slot| {
        let at = At { slot: Some(slot.index), ..menu };
        open.iter().flat_map(|d| &d.layout).find(|(_, target)| target.holds(&at)).map(|(id, _)| id.clone())
    };
    slots.iter().filter_map(|slot| Some((slot.index, model(slot)?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::tests::Fake;

    fn read(text: &str) -> Definition {
        Definition::read(&Json::parse(text).unwrap()).unwrap()
    }

    #[test]
    fn finds_the_buttons_of_a_menu() {
        let mut all = vec![
            read(r#"{"priority":-1,"target":{"type":"title","title":".*"},"layout":[
                {"id":"x:late","target":{"type":"all","conditions":[]}}]}"#),
            read(r#"{"target":{"type":"catharsis:all","conditions":[{"type":"title","title":"Pets.*"},
                {"type":"slot","index":1,"condition":{"type":"name","mode":"equals","name":["Go Back","Close"]}}]},"layout":[
                {"id":"x:pane","target":{"type":"all","conditions":[{"type":"is_tooltip_hidden"},{"type":"item","items":"black_stained_glass_pane"}]}},
                {"id":"x:tank","target":{"type":"name","mode":"regex","name":"\\[Lvl \\d+\\] Tank"}},
                {"id":"x:last","target":{"type":"lore","mode":"equals","name":"Click!","line":-1}},
                {"id":"x:range","target":{"type":"lore","mode":"regex","name":"a\\nb","line":{"from":0,"to":1}}},
                {"id":"x:four","target":{"type":"catharsis:slot","slot":4}}]}"#),
        ];
        sort(&mut all);
        assert!(all.iter().all(|d| d.unknown() == 0));
        let stacks = [
            ("minecraft:black_stained_glass_pane", r#"{"minecraft:tooltip_display":{"hide_tooltip":true}}"#),
            ("minecraft:arrow", r#"{"minecraft:custom_name":{"text":"","extra":["§aGo Back"]}}"#),
            ("minecraft:stone", r#"{"minecraft:custom_name":"[Lvl 7] Tank"}"#),
            ("minecraft:stone", r#"{"minecraft:lore":["x","Click!"]}"#),
            ("minecraft:stone", "{}"),
            ("minecraft:stone", r#"{"minecraft:lore":["a","b"]}"#),
        ];
        let slots: Vec<_> = stacks
            .iter()
            .enumerate()
            .map(|(i, (item, components))| Slot::new(i, &Fake::new(item, components), "Stone"))
            .collect();
        let found = models(&all, "Pets (1/2)", &slots, &World::default());
        let found: Vec<_> = (0..6).map(|i| found[&i].as_str()).collect();
        assert_eq!(found, ["x:pane", "x:late", "x:tank", "x:last", "x:four", "x:range"]);
        assert_eq!(models(&all, "Other", &slots, &World::default())[&2], "x:late");
    }
}
