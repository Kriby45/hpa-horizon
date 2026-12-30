//! What a SkyBlock item is: its id, the place of its model in a pack, and the values packs
//! can choose a model by. Hypixel keeps all of it in the stack's `minecraft:custom_data`.

use crate::json::Json;
use crate::world::World;

/// A stack as the game shows it to the mod; a component is `None` when the stack has none.
pub trait Stack {
    fn item(&self) -> &str;
    fn component(&self, key: &str) -> Option<Json>;
}

/// The text of a component: its own words and those of its children, without colour codes.
pub fn plain(text: &Json) -> String {
    fn add(text: &Json, out: &mut String) {
        match text {
            Json::Text(words) => out.push_str(words),
            Json::List(parts) => parts.iter().for_each(|part| add(part, out)),
            Json::Object(_) => {
                for key in ["text", "", "fallback", "extra"] {
                    if let Some(part) = text.get(key) {
                        add(part, out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    // Older data holds components as JSON text.
    match text.str().filter(|t| t.starts_with(['{', '[', '"'])).and_then(Json::parse) {
        Some(inner) => add(&inner, &mut out),
        None => add(text, &mut out),
    }
    strip_codes(&out)
}

pub fn strip_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{a7}' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

pub fn lore(stack: &dyn Stack) -> Vec<String> {
    let lore = stack.component("minecraft:lore");
    lore.iter().flat_map(Json::items).map(plain).collect()
}

/// The skin of a player head, as Hypixel sent it.
pub fn head_texture(stack: &dyn Stack) -> Option<String> {
    let profile = stack.component("minecraft:profile")?;
    let properties = profile.get("properties")?;
    let value = |p: &Json| p.text("value").map(str::to_owned);
    match properties {
        Json::List(list) => {
            list.iter().filter(|p| p.text("name") == Some("textures")).find_map(value)
        }
        other => match other.get("textures")? {
            Json::List(list) => list.first().and_then(|v| v.str().map(str::to_owned).or_else(|| value(v))),
            single => single.str().map(str::to_owned),
        },
    }
}

/// A SkyBlock item: its custom data, with its id.
pub struct SkyItem {
    data: Json,
    pub id: String,
}

impl SkyItem {
    pub fn of(stack: &dyn Stack) -> Option<SkyItem> {
        let data = stack.component("minecraft:custom_data")?;
        // Servers before 1.20.5 components, and other servers' copies of SkyBlock, nest it.
        let data = match data.get("ExtraAttributes") {
            Some(nested) if data.get("id").is_none() => nested.clone(),
            _ => data,
        };
        let id = data.text("id").filter(|id| !id.is_empty())?.to_owned();
        Some(SkyItem { data, id })
    }

    /// The one entry of a compound such as `enchantments` or `runes`.
    fn only(&self, key: &str) -> Option<(&str, f64)> {
        match self.data.get(key)?.entries() {
            [(name, level)] => Some((name, level.loose_number().unwrap_or(0.0))),
            _ => None,
        }
    }

    pub fn pet(&self) -> Option<Json> {
        match self.data.get("petInfo")? {
            Json::Text(text) => Json::parse(text),
            info => Some(info.clone()),
        }
    }

    fn pet_skin(&self) -> Option<String> {
        Some(self.pet()?.text("skin").filter(|s| !s.is_empty())?.to_owned())
    }

    /// The item's id with what Hypixel stores beside it for a few items.
    fn full_id(&self) -> String {
        let with = |key: &str| match self.data.get(key) {
            Some(Json::Text(text)) => format!("{}_{}", self.id, text),
            Some(Json::Number(n)) => format!("{}_{}", self.id, n),
            _ => self.id.clone(),
        };
        match self.id.as_str() {
            "ABICASE" => with("model"),
            "PARTY_HAT_CRAB" | "PARTY_HAT_CRAB_ANIMATED" | "BALLOON_HAT_2024" | "BALLOON_HAT_2025"
            | "CAKE_HAT_2026" => with("party_hat_color"),
            "PARTY_HAT_SLOTH" => with("party_hat_emoji"),
            "FACTION_RABBIT" => with("faction_rabbit_id"),
            _ => self.id.clone(),
        }
    }

    /// Where a pack keeps the item's model, under `skyblock:`.
    fn place(&self) -> String {
        let place = match self.id.as_str() {
            "PET" => self.pet().and_then(|p| Some(format!("pets/{}", p.text("type")?))),
            "ENCHANTED_BOOK" => self.only("enchantments").map(|(name, _)| format!("enchantments/{name}")),
            "RUNE" | "UNIQUE_RUNE" => self.only("runes").map(|(name, _)| format!("runes/{name}")),
            "ATTRIBUTE_SHARD" => self.only("attributes").map(|(name, _)| format!("attributes/{name}")),
            "POTION" => self.data.text("potion").map(|name| format!("potions/{name}")),
            _ => None,
        };
        place.unwrap_or_else(|| self.full_id()).to_lowercase().replace(':', ".")
    }

    /// The ids of the item's model, best first. The last one stands for the item even when no
    /// pack has it, so nothing else is looked up for a SkyBlock item.
    pub fn models(&self) -> [String; 3] {
        let plain = self.id.to_lowercase();
        [
            format!("skyblock:{}", self.place()),
            format!("skyblock:{}", plain.replace(':', ".")),
            // Files cannot hold a `:`; some packs write `-` in its place.
            format!("skyblock:{}", plain.replace(':', "-")),
        ]
    }
}

pub const RARITIES: [&str; 11] = [
    "very_special", "special", "uncommon", "common", "rare", "epic", "legendary", "mythic", "divine",
    "ultimate", "admin",
];

/// The rarity the last line of an item's lore names (`LEGENDARY DUNGEON SWORD`).
fn rarity(lore: &[String]) -> Option<&'static str> {
    lore.iter().rev().find_map(|line| {
        // A recombobulated item's line stands between two obfuscated letters.
        let line = line.trim();
        let line = line.strip_prefix("a ").unwrap_or(line);
        let line = line.strip_prefix("SHINY ").unwrap_or(line);
        RARITIES.into_iter().find(|rarity| {
            let name = rarity.to_uppercase().replace('_', " ");
            line.strip_prefix(name.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    pub fn bool(&self) -> bool {
        match self {
            Value::Bool(on) => *on,
            Value::Number(n) => *n != 0.0,
            Value::Text(text) => text == "true",
            Value::None => false,
        }
    }

    pub fn number(&self) -> f64 {
        match self {
            Value::Number(n) => *n,
            Value::Bool(on) => f64::from(u8::from(*on)),
            Value::Text(text) => text.parse().unwrap_or(0.0),
            Value::None => 0.0,
        }
    }

    /// The text a `select` case is compared with, in the form [`case`] gives cases.
    pub fn text(&self) -> Option<String> {
        match self {
            Value::Text(text) => Some(case(text)),
            Value::Bool(on) => Some(on.to_string()),
            Value::Number(n) => Some(n.to_string()),
            Value::None => None,
        }
    }

    fn of(json: Option<&Json>) -> Value {
        match json {
            Some(Json::Bool(on)) => Value::Bool(*on),
            Some(Json::Number(n)) => Value::Number(*n),
            Some(Json::Text(text)) => Value::Text(text.clone()),
            _ => Value::None,
        }
    }
}

/// `select` cases compare without regard to case: packs write `LEGENDARY` and `legendary`.
pub fn case(text: &str) -> String {
    text.to_lowercase()
}

/// The name SkyBlock API gives a value and where Hypixel keeps it, when they differ.
const RENAMED: &[(&str, &str)] = &[
    ("recombobulator", "rarity_upgrades"),
    ("star_count", "upgrade_level"),
    ("farming_for_dummies", "farming_for_dummies_count"),
    ("helmet_skin", "skin"),
    ("applied_dye", "dye_item"),
    ("enrichment", "talisman_enrichment"),
    ("abicase_model", "model"),
    ("book_of_stats", "stats_book"),
    ("wood_singularity", "wood_singularity_count"),
    ("mana_disintegrator", "mana_disintegrator_count"),
    ("art_of_war", "art_of_war_count"),
    ("art_of_peace", "artOfPeaceApplied"),
    ("midas_weapon_bid", "winning_bid"),
    ("midas_weapon_added_coins", "additional_coins"),
    ("dungeon_tier", "item_tier"),
    ("dungeon_quality", "baseStatBoostPercentage"),
    ("cultivating_crops", "farmed_cultivating"),
    ("logs_cut", "absorb_logs_chopped"),
    ("tool_level", "levelable_lvl"),
    ("tool_exp", "levelable_exp"),
    ("tool_overclocks", "levelable_overclocks"),
    ("bottle_of_jyrre_seconds", "seconds_held"),
    ("rift_discrite_seconds", "seconds_held"),
    ("wet_book", "wet_book_count"),
    ("jalapeno_book", "jalapeno_count"),
    ("party_hat_emoji", "party_hat_emoji"),
    ("potion_type", "potion_type"),
];

/// The value of a `catharsis:` property of a stack.
pub fn property(property: &Json, stack: &dyn Stack, world: &World) -> Value {
    let name = property.text("property").unwrap_or_default();
    let name = name.strip_prefix("catharsis:").unwrap_or(name);
    let sky = || SkyItem::of(stack);
    let text = |text: Option<String>| text.map_or(Value::None, Value::Text);
    let pet = |key: &str| sky().and_then(|s| s.pet()).map_or(Value::None, |p| Value::of(p.get(key)));
    let nested = || property.get("properties").or_else(|| property.get("conditions"));
    match name {
        // The model the item had before this mod gave it the pack's.
        // A name from Hypixel's own pack stands for the plain item: packs made to replace that
        // pack tell its states apart by the item (a katana is a golden sword while its ability runs).
        "component" | "minecraft:component" => {
            let model = stack.component("minecraft:item_model");
            let model = model.as_ref().and_then(Json::str).filter(|m| !m.starts_with("hypixel_skyblock:"));
            text(Some(model.unwrap_or(stack.item()).to_owned()))
        }
        "data_type" => data_type(property.text("data_type").unwrap_or_default(), stack),
        "enchanted_book_level" => {
            let Some(sky) = sky() else { return Value::None };
            match sky.only("enchantments") {
                Some((_, level)) => Value::Number(level),
                None => sky.id.rsplit_once(':').map_or(Value::None, |(_, level)| Value::Text(level.into())),
            }
        }
        "enchantment" => {
            let key = property.text("enchantment").unwrap_or_default().to_lowercase();
            sky().map_or(Value::None, |s| Value::of(s.data.get("enchantments").and_then(|e| e.get(&key))))
        }
        "rune_level" => {
            let level = sky().and_then(|s| s.only("runes").map(|(_, level)| level));
            level.map_or(Value::None, Value::Number)
        }
        "has_pet_skin" => Value::Bool(sky().is_some_and(|s| s.pet_skin().is_some())),
        "pet_skin" => text(sky().and_then(|s| s.pet_skin())),
        "pet_item" => pet("heldItem"),
        "pet_exp" => pet("exp"),
        "pet_candy_used" => pet("candyUsed"),
        "texture" => text(head_texture(stack)),
        "dungeon_class" => text(world.class.clone()),
        "skyblock_island" => text(world.island.map(str::to_owned)),
        "timespan" => Value::Bool(world.timespan(property.text("timespan").unwrap_or_default())),
        "all" => Value::Bool(nested().is_some_and(|all| {
            all.items().iter().all(|p| self::property(p, stack, world).bool())
        })),
        "any" => Value::Bool(nested().is_some_and(|any| {
            any.items().iter().any(|p| self::property(p, stack, world).bool())
        })),
        _ => Value::None,
    }
}

fn data_type(name: &str, stack: &dyn Stack) -> Value {
    let name = name.rsplit(':').next().unwrap_or_default();
    let sky = SkyItem::of(stack);
    let data = |key: &str| sky.as_ref().and_then(|s| s.data.get(key));
    match name {
        "rarity" => rarity(&lore(stack)).map_or(Value::None, |r| Value::Text(r.into())),
        "midas_weapon_paid" => {
            let coins = ["winning_bid", "additional_coins"].map(|key| data(key).and_then(Json::loose_number));
            match coins.into_iter().flatten().sum::<f64>() {
                0.0 => Value::None,
                paid => Value::Number(paid),
            }
        }
        "id" | "skyblock_id" | "api_id" => sky.map_or(Value::None, |s| Value::Text(s.full_id())),
        "recombobulator" => Value::Bool(data("rarity_upgrades").and_then(Json::loose_number) > Some(0.0)),
        "has_skin_fallback" | "has_dye_fallback" => {
            let shown = stack.component("minecraft:custom_name").as_ref().map(plain).unwrap_or_default();
            Value::Bool(if name == "has_skin_fallback" {
                data("skin").is_some() || shown.ends_with('✦')
            } else {
                data("dye_item").is_some() || shown.starts_with('✿')
            })
        }
        name => {
            let key = RENAMED.iter().find(|(api, _)| *api == name).map_or(name, |(_, key)| key);
            Value::of(data(key))
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A stack written as `(item, components as JSON)`.
    pub struct Fake(pub &'static str, pub Json);

    impl Fake {
        pub fn new(item: &'static str, components: &str) -> Fake {
            Fake(item, Json::parse(components).expect("the test's JSON is valid"))
        }
    }

    impl Stack for Fake {
        fn item(&self) -> &str {
            self.0
        }
        fn component(&self, key: &str) -> Option<Json> {
            self.1.get(key).cloned()
        }
    }

    fn best(data: &str) -> String {
        let stack = Fake::new("minecraft:stone", &format!(r#"{{"minecraft:custom_data":{data}}}"#));
        SkyItem::of(&stack).expect("a SkyBlock item").models()[0].clone()
    }

    #[test]
    fn places_of_models() {
        assert_eq!(best(r#"{"id":"ASPECT_OF_THE_END"}"#), "skyblock:aspect_of_the_end");
        assert_eq!(best(r#"{"id":"INK_SACK:3"}"#), "skyblock:ink_sack.3");
        assert_eq!(best(r#"{"id":"PET","petInfo":"{\"type\":\"ENDER_DRAGON\"}"}"#), "skyblock:pets/ender_dragon");
        assert_eq!(best(r#"{"id":"ENCHANTED_BOOK","enchantments":{"sharpness":6}}"#), "skyblock:enchantments/sharpness");
        assert_eq!(
            best(r#"{"id":"ENCHANTED_BOOK","enchantments":{"sharpness":6,"smite":5}}"#),
            "skyblock:enchanted_book"
        );
        assert_eq!(best(r#"{"id":"RUNE","runes":{"MUSIC":1}}"#), "skyblock:runes/music");
        assert_eq!(best(r#"{"id":"PARTY_HAT_CRAB","party_hat_color":"red"}"#), "skyblock:party_hat_crab_red");
        assert!(SkyItem::of(&Fake::new("minecraft:stone", "{}")).is_none());
        assert!(SkyItem::of(&Fake::new("minecraft:stone", r#"{"minecraft:custom_data":{"id":""}}"#)).is_none());
    }

    #[test]
    fn values_of_properties() {
        let stack = Fake::new(
            "minecraft:golden_sword",
            r#"{"minecraft:custom_data":{"id":"PET","petInfo":"{\"type\":\"BAT\",\"skin\":\"BAT_X\"}","winning_bid":5,"additional_coins":7,"enchantments":{"a":3}},
                "minecraft:lore":[{"text":"","extra":["§7text"]},{"extra":["a ",{"text":"LEGENDARY"}," SWORD a"],"text":""}]}"#,
        );
        let get = |text: &str| property(&Json::parse(text).unwrap(), &stack, &World::default());
        assert_eq!(get(r#"{"property":"catharsis:data_type","data_type":"rarity"}"#).text().unwrap(), "legendary");
        assert_eq!(get(r#"{"property":"catharsis:data_type","data_type":"midas_weapon_paid"}"#).number(), 12.0);
        assert!(get(r#"{"property":"catharsis:has_pet_skin"}"#).bool());
        assert_eq!(get(r#"{"property":"catharsis:pet_skin"}"#).text().unwrap(), "bat_x");
        assert_eq!(get(r#"{"property":"catharsis:enchanted_book_level"}"#).number(), 3.0);
        assert_eq!(get(r#"{"property":"component"}"#).text().unwrap(), "minecraft:golden_sword");
        assert_eq!(get(r#"{"property":"catharsis:other"}"#), Value::None);
    }

    #[test]
    fn rarities() {
        let of = |line: &str| rarity(&["RARE thing above".into(), line.into()]);
        assert_eq!(of("VERY SPECIAL HATCCESSORY"), Some("very_special"));
        assert_eq!(of("UNCOMMON"), Some("uncommon"));
        assert_eq!(of("a SHINY MYTHIC DUNGEON HELMET a"), Some("mythic"));
        assert_eq!(of("RAREST"), Some("rare"));
    }

    #[test]
    fn head_textures_in_both_shapes() {
        for properties in [
            r#"[{"name":"x","value":"no"},{"name":"textures","value":"abc"}]"#,
            r#"{"textures":["abc"]}"#,
        ] {
            let text = format!(r#"{{"minecraft:profile":{{"properties":{properties}}}}}"#);
            assert_eq!(head_texture(&Fake::new("minecraft:player_head", &text)).as_deref(), Some("abc"));
        }
    }

    #[test]
    fn a_name_of_hypixels_pack_stands_for_the_plain_item() {
        let asked = Json::parse(r#"{"property":"component","component":"item_model"}"#).unwrap();
        let of = |item: &'static str, components: &str| {
            property(&asked, &Fake::new(item, components), &World::default()).text()
        };
        let katana = r#"{"minecraft:item_model":"hypixel_skyblock:item/slayer/enderman/weapons/katanas/atomsplit_katana"}"#;
        assert_eq!(of("minecraft:diamond_sword", katana), Some(case("minecraft:diamond_sword")));
        assert_eq!(of("minecraft:golden_sword", katana), Some(case("minecraft:golden_sword")));
        assert_eq!(of("minecraft:diamond_sword", "{}"), Some(case("minecraft:diamond_sword")));
        let other = r#"{"minecraft:item_model":"minecraft:stick"}"#;
        assert_eq!(of("minecraft:diamond_sword", other), Some(case("minecraft:stick")));
    }
}
