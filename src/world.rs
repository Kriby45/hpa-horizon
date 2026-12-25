//! Where and when the player is: the SkyBlock island and the dungeon class the tab list names,
//! the time of day, and the areas and timespans packs define.

use std::collections::HashMap;

use crate::json::Json;
use crate::sky::strip_codes;

/// The islands: Hypixel's id, SkyBlock API's name, and the tab list's names.
const ISLANDS: &[(&str, &str, &[&str])] = &[
    ("dynamic", "private_island", &["Private Island"]),
    ("hub", "hub", &["Hub"]),
    ("dungeon_hub", "dungeon_hub", &["Dungeon Hub"]),
    ("farming_1", "the_barn", &["The Farming Islands"]),
    ("foraging_1", "the_park", &["The Park"]),
    ("mining_1", "gold_mines", &["Gold Mine"]),
    ("mining_2", "deep_caverns", &["Deep Caverns"]),
    ("mining_3", "dwarven_mines", &["Dwarven Mines"]),
    ("crystal_hollows", "crystal_hollows", &["Crystal Hollows"]),
    ("mineshaft", "mineshaft", &["Mineshaft", "Glacite Mineshafts", "Glacite Mineshaft"]),
    ("combat_1", "spiders_den", &["Spider's Den"]),
    ("combat_3", "the_end", &["The End"]),
    ("crimson_isle", "crimson_isle", &["Crimson Isle"]),
    ("garden", "garden", &["Garden", "The Garden"]),
    ("fishing_1", "backwater_bayou", &["Backwater Bayou"]),
    ("lotus_atoll", "lotus_atoll", &["Lotus Atoll"]),
    ("foraging_2", "galatea", &["Galatea", "Moonglade Marsh"]),
    ("foraging_3", "torrhus_canyon", &["Torrhus Canyon"]),
    ("safari", "safari", &["Critter Safari", "Safari"]),
    ("rift", "the_rift", &["The Rift"]),
    ("dark_auction", "dark_auction", &["Dark Auction"]),
    ("dungeon", "the_catacombs", &["Catacombs", "The Catacombs"]),
    ("kuudra", "kuudra", &["Kuudra"]),
    ("winter", "jerrys_workshop", &["Jerry's Workshop"]),
];

/// The id of an island from any of its names.
pub fn island(name: &str) -> Option<&'static str> {
    let name = name.trim();
    ISLANDS
        .iter()
        .find(|(id, api, shown)| {
            id.eq_ignore_ascii_case(name)
                || api.eq_ignore_ascii_case(name)
                || shown.iter().any(|shown| shown.eq_ignore_ascii_case(name))
        })
        .map(|(id, ..)| *id)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub island: Option<&'static str>,
    /// The player's dungeon class, in lower case.
    pub class: Option<String>,
    /// The time of day, 0 to 23999.
    pub time: i64,
    pub spans: Spans,
}

/// The timespans by id: the begin and end of each within a day.
pub type Spans = std::sync::Arc<HashMap<String, (i64, i64)>>;

/// The timespans Catharsis itself brings.
pub const BUILT_IN_SPANS: [(&str, (i64, i64)); 2] = [("is_day", (0, 12_000)), ("is_night", (12_000, 24_000))];

impl World {
    /// Reads the tab list's lines. `name` is the player's own.
    pub fn read<'a>(&mut self, name: &str, lines: impl IntoIterator<Item = &'a str>) {
        (self.island, self.class) = (None, None);
        for line in lines {
            let line = strip_codes(line);
            let line = line.trim();
            if let Some(area) = line.strip_prefix("Area: ") {
                self.island = island(area);
            } else if line.strip_prefix("Dungeon: ").is_some() {
                self.island = Some("dungeon");
            } else if let Some(class) = own_class(line, name) {
                self.class = Some(class);
            }
        }
    }

    pub fn timespan(&self, id: &str) -> bool {
        let id = id.strip_prefix("catharsis:").unwrap_or(id);
        let span = self.spans.get(id).copied();
        let span = span.or_else(|| BUILT_IN_SPANS.iter().find(|(own, _)| *own == id).map(|(_, span)| *span));
        span.is_some_and(|(begin, end)| {
            if begin <= end { (begin..end).contains(&self.time) } else { self.time >= begin || self.time < end }
        })
    }
}

/// `[123] Name ♲ (Mage XLII)`: the class of the player `name`.
fn own_class(line: &str, name: &str) -> Option<String> {
    let (before, class) = line.strip_suffix(')')?.rsplit_once('(')?;
    let class = class.split(' ').next()?.to_lowercase();
    let class = if class == "berserk" { "berserker".to_owned() } else { class };
    let own = !name.is_empty() && before.split(' ').any(|word| word == name);
    (own && ["archer", "berserker", "healer", "mage", "tank"].contains(&class.as_str())).then_some(class)
}

pub type Pos = [i32; 3];

/// An area packs give block replacements for.
#[derive(Clone, Debug, PartialEq)]
pub enum Area {
    Everywhere,
    Islands(Vec<&'static str>),
    Boxes { islands: Vec<&'static str>, boxes: Vec<(Pos, Pos)> },
    PerIsland(Vec<(&'static str, Area)>),
    Nowhere,
}

fn islands(json: &Json) -> Vec<&'static str> {
    let named = json.get("islands").or_else(|| json.get("island"));
    named.map(Json::strings).unwrap_or_default().iter().filter_map(|name| island(name)).collect()
}

/// A position as `[x, y, z]`, `"x:y:z"` or `{x, y, z}`.
pub fn position(json: &Json) -> Option<Pos> {
    let numbers: Vec<i32> = match json {
        Json::List(items) => items.iter().filter_map(|n| n.number().map(|n| n as i32)).collect(),
        Json::Text(text) => text.split(':').filter_map(|n| n.trim().parse().ok()).collect(),
        other => ["x", "y", "z"].iter().filter_map(|k| other.get(k)?.number()).map(|n| n as i32).collect(),
    };
    numbers.try_into().ok()
}

impl Area {
    pub fn read(json: &Json) -> Area {
        let kind = json.text("type").unwrap_or_default();
        let one = |b: &Json| {
            let (a, b) = (position(b.get("min")?)?, position(b.get("max")?)?);
            let corner = |pick: fn(i32, i32) -> i32| [0, 1, 2].map(|i| pick(a[i], b[i]));
            Some((corner(i32::min), corner(i32::max)))
        };
        match kind.strip_prefix("catharsis:").unwrap_or(kind) {
            "always" | "always_true" => Area::Everywhere,
            "on_island" => Area::Islands(islands(json)),
            "simple" => Area::Boxes {
                islands: islands(json),
                boxes: json.get("box").and_then(one).into_iter().collect(),
            },
            "multiple" => Area::Boxes {
                islands: islands(json),
                boxes: json.get("boxes").map(Json::items).unwrap_or_default().iter().filter_map(one).collect(),
            },
            "per_island" => {
                let entries = json.get("entries").or_else(|| json.get("islands"));
                let entries = entries.map(Json::entries).unwrap_or_default();
                let read = |(name, area): &(String, Json)| Some((island(name)?, Area::read(area)));
                Area::PerIsland(entries.iter().filter_map(read).collect())
            }
            _ => Area::Nowhere,
        }
    }

    /// Whether the area can hold positions of `island`.
    pub fn on(&self, island: Option<&str>) -> bool {
        let listed = |islands: &[&str]| island.is_some_and(|here| islands.contains(&here));
        match self {
            Area::Everywhere => true,
            Area::Nowhere => false,
            Area::Islands(islands) => listed(islands),
            Area::Boxes { islands, boxes } => !boxes.is_empty() && (islands.is_empty() || listed(islands)),
            Area::PerIsland(entries) => {
                entries.iter().any(|(name, area)| Some(*name) == island && area.on(island))
            }
        }
    }

    /// Whether the area holds only part of an island it is on.
    pub fn partial(&self) -> bool {
        match self {
            Area::Boxes { .. } => true,
            Area::PerIsland(entries) => entries.iter().any(|(_, area)| area.partial()),
            _ => false,
        }
    }

    pub fn contains(&self, island: Option<&str>, pos: Pos) -> bool {
        self.on(island)
            && match self {
                Area::Boxes { boxes, .. } => {
                    boxes.iter().any(|(min, max)| (0..3).all(|i| (min[i]..=max[i]).contains(&pos[i])))
                }
                Area::PerIsland(entries) => entries
                    .iter()
                    .any(|(name, area)| Some(*name) == island && area.contains(island, pos)),
                _ => true,
            }
    }
}

/// Reads a timespan: its begin and end within a day.
pub fn span(json: &Json) -> Option<(i64, i64)> {
    Some((json.get("begin")?.number()? as i64, json.get("end")?.number()? as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_tab_list() {
        let mut world = World::default();
        world.read("Steve", ["§b§lArea: §7Dwarven Mines", " x"]);
        assert_eq!((world.island, &world.class), (Some("mining_3"), &None));
        world.read("Steve", ["Dungeon: Catacombs", "[12] Alex (Tank X)", "[300] [MVP+] Steve ♲ (Berserk XL)"]);
        assert_eq!((world.island, world.class.as_deref()), (Some("dungeon"), Some("berserker")));
        world.read("Steve", ["[300] Steve (DEAD)"]);
        assert_eq!((world.island, &world.class), (None, &None));
    }

    #[test]
    fn times() {
        let mut world = World { time: 12_000, ..World::default() };
        assert!(world.timespan("is_night") && !world.timespan("catharsis:is_day") && !world.timespan("other"));
        world.time = 11_999;
        assert!(world.timespan("is_day"));
        world.spans = std::sync::Arc::new([("late".to_owned(), (20_000, 1_000))].into());
        world.time = 500;
        assert!(world.timespan("late"));
    }

    #[test]
    fn areas() {
        let read = |text: &str| Area::read(&Json::parse(text).unwrap());
        let boxes = read(r#"{"type":"multiple","boxes":[{"min":[5,0,0],"max":"1:9:9"}],"islands":"dwarven_mines"}"#);
        assert!(boxes.contains(Some("mining_3"), [5, 9, 0]) && !boxes.contains(Some("mining_3"), [6, 0, 0]));
        assert!(!boxes.contains(Some("hub"), [3, 3, 3]) && boxes.partial());
        let island = read(r#"{"type":"on_island","islands":["GARDEN","hub"]}"#);
        assert!(island.contains(Some("garden"), [0; 3]) && !island.on(None) && !island.partial());
    }
}
