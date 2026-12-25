//! Item definitions with Catharsis' nodes, written with nodes the game knows.
//!
//! Every distinct `catharsis:` property gets a number, and becomes the
//! `minecraft:custom_model_data` property at that index. When a stack is drawn, the values of
//! the properties its model asks for are put there.

use std::sync::{Mutex, PoisonError};

use crate::json::Json;
use crate::sky::{Stack, case, property};
use crate::world::World;

/// The first index given out: the ones below stay the stack's own.
const FIRST: usize = 64;

/// Every property seen, for as long as the game runs: an index keeps its meaning while a
/// reload has prepared new definitions and the old ones still draw.
static PROPERTIES: Mutex<Vec<Json>> = Mutex::new(Vec::new());

fn index_of(property: Json) -> usize {
    let mut all = PROPERTIES.lock().unwrap_or_else(PoisonError::into_inner);
    let at = all.iter().position(|known| *known == property).unwrap_or_else(|| {
        all.push(property);
        all.len() - 1
    });
    FIRST + at
}

fn at_index(index: usize) -> Option<Json> {
    let all = PROPERTIES.lock().unwrap_or_else(PoisonError::into_inner);
    all.get(index.checked_sub(FIRST)?).cloned()
}

/// What a rewritten definition needs when it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Needs {
    /// Some branch draws the item as it is without the pack.
    pub fallthrough: bool,
    pub properties: Vec<usize>,
}

/// The definition the game reads, with what it needs; `None` when it has nothing of Catharsis.
pub fn rewrite(definition: &Json) -> Option<(Json, Needs)> {
    let mut needs = Needs::default();
    let model = node(definition.get("model")?, &mut needs);
    if needs == Needs::default() && model == *definition.get("model")? {
        return None;
    }
    let entries = definition.entries().iter().map(|(key, value)| {
        (key.clone(), if key == "model" { model.clone() } else { value.clone() })
    });
    Some((Json::Object(entries.collect()), needs))
}

fn empty(needs: &mut Needs) -> Json {
    needs.fallthrough = true;
    Json::object([("type", "minecraft:empty".into())])
}

/// Whether the game cannot answer `property` for a stack whose model this mod replaced.
fn is_ours(json: &Json) -> bool {
    let name = json.text("property").unwrap_or_default();
    let component = json.text("component").unwrap_or_default();
    name.starts_with("catharsis:")
        || (matches!(name, "component" | "minecraft:component")
            && matches!(component, "item_model" | "minecraft:item_model"))
}

/// The keys of a node that say how it uses its property, not which property it is.
const SHAPE: [&str; 9] =
    ["type", "on_true", "on_false", "cases", "entries", "fallback", "scale", "transformation", "model"];

/// The property of a node alone: its name and its own settings.
pub fn property_of(json: &Json) -> Json {
    let own = json.entries().iter().filter(|(key, _)| !SHAPE.contains(&key.as_str()));
    let mut own: Vec<_> = own.cloned().collect();
    own.sort_by(|a, b| a.0.cmp(&b.0));
    Json::Object(own)
}

/// The values a `select` case stands for, as [`crate::sky::Value::text`] writes them.
pub fn whens(case_json: &Json) -> Vec<String> {
    let one = |when: &Json| match when {
        Json::Text(text) => case(text),
        Json::Bool(on) => on.to_string(),
        Json::Number(n) => n.to_string(),
        other => other.write(),
    };
    match case_json.get("when") {
        Some(Json::List(all)) => all.iter().map(one).collect(),
        Some(when) => vec![one(when)],
        None => Vec::new(),
    }
}

fn node(json: &Json, needs: &mut Needs) -> Json {
    let kind = json.text("type").unwrap_or_default();
    if let Some(own) = kind.strip_prefix("catharsis:") {
        // Catharsis' other nodes wrap a model; without one there is nothing to draw.
        return match json.get("model") {
            Some(model) if own != "fallthrough" && model.get("type").is_some() => node(model, needs),
            _ => empty(needs),
        };
    }
    let ours = is_ours(json);
    let select = kind.ends_with("select");
    let mut out = Vec::new();
    for (key, value) in json.entries() {
        let value = match (key.as_str(), value) {
            ("on_true" | "on_false" | "fallback" | "model", Json::Object(_)) => node(value, needs),
            ("models", Json::List(models)) => Json::List(models.iter().map(|m| node(m, needs)).collect()),
            ("cases" | "entries", Json::List(cases)) => {
                Json::List(cases.iter().map(|c| branch(c, ours && select, needs)).collect())
            }
            ("tints", Json::List(tints)) => Json::List(tints.iter().map(tint).collect()),
            _ => value.clone(),
        };
        if !ours || SHAPE.contains(&key.as_str()) {
            out.push((key.clone(), value));
        }
    }
    if ours {
        let index = index_of(property_of(json));
        if !needs.properties.contains(&index) {
            needs.properties.push(index);
        }
        out.push(("property".into(), "minecraft:custom_model_data".into()));
        out.push(("index".into(), Json::Number(index as f64)));
    }
    Json::Object(out)
}

fn branch(json: &Json, lower: bool, needs: &mut Needs) -> Json {
    let entries = json.entries().iter().map(|(key, value)| {
        let value = match key.as_str() {
            "model" => node(value, needs),
            "when" if lower => Json::List(whens(json).into_iter().map(Json::Text).collect()),
            _ => value.clone(),
        };
        (key.clone(), value)
    });
    Json::Object(entries.collect())
}

fn tint(json: &Json) -> Json {
    match json.text("type") {
        Some(kind) if kind.starts_with("catharsis:") => {
            let value = json.get("default").filter(|v| v.number().is_some());
            let value = value.cloned().unwrap_or(Json::Number(-1.0));
            Json::object([("type", "minecraft:constant".into()), ("value", value)])
        }
        _ => json.clone(),
    }
}

/// The stack's `minecraft:custom_model_data`, with the values of `needs` in it.
pub fn model_data(needs: &Needs, stack: &dyn Stack, world: &World) -> Option<Json> {
    let last = *needs.properties.iter().max()?;
    let own = stack.component("minecraft:custom_model_data");
    let list = |key: &str, blank: Json| {
        let mut values = own.as_ref().and_then(|o| o.get(key)).map(|v| v.items().to_vec()).unwrap_or_default();
        values.truncate(FIRST);
        values.resize(last + 1, blank);
        values
    };
    let mut floats = list("floats", Json::Number(0.0));
    let mut flags = list("flags", Json::Bool(false));
    // No case is an unprintable letter: a value that is not there draws the fallback.
    let mut strings = list("strings", "\u{0}".into());
    for &index in &needs.properties {
        let Some(asked) = at_index(index) else { continue };
        let value = property(&asked, stack, world);
        floats[index] = Json::Number(value.number());
        flags[index] = Json::Bool(value.bool());
        if let Some(text) = value.text() {
            strings[index] = Json::Text(text);
        }
    }
    let mut out = vec![
        ("floats".to_owned(), Json::List(floats)),
        ("flags".to_owned(), Json::List(flags)),
        ("strings".to_owned(), Json::List(strings)),
    ];
    out.extend(own.as_ref().and_then(|o| Some(("colors".to_owned(), o.get("colors")?.clone()))));
    Some(Json::Object(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sky::tests::Fake;

    const DRAGON: &str = r#"{"model":{"type":"minecraft:condition","property":"catharsis:has_pet_skin",
        "on_true":{"type":"minecraft:select","property":"catharsis:pet_skin",
            "cases":[{"when":"DRAGON_NEON","model":{"type":"minecraft:model","model":"a:b"}}],
            "fallback":{"type":"catharsis:fallthrough"}},
        "on_false":{"type":"minecraft:model","model":"a:c"}},"oversized_in_gui":true}"#;

    #[test]
    fn writes_nodes_the_game_knows() {
        let (out, needs) = rewrite(&Json::parse(DRAGON).unwrap()).unwrap();
        assert!(needs.fallthrough && needs.properties.len() == 2);
        let text = out.write();
        assert!(!text.contains("catharsis:"), "{text}");
        assert_eq!(out.get("oversized_in_gui"), Some(&Json::Bool(true)));
        let select = out.get("model").unwrap().get("on_true").unwrap();
        assert_eq!(select.get("cases").unwrap().items()[0].get("when").unwrap().strings(), ["dragon_neon"]);
        // The same properties get the same numbers again.
        assert_eq!(rewrite(&Json::parse(DRAGON).unwrap()).unwrap().1, needs);
    }

    #[test]
    fn leaves_the_games_own_definitions_alone() {
        let plain = r#"{"model":{"type":"minecraft:select","property":"minecraft:main_hand","cases":[{"when":"left","model":{"type":"minecraft:model","model":"x"}}]}}"#;
        assert!(rewrite(&Json::parse(plain).unwrap()).is_none());
    }

    #[test]
    fn fills_the_values_in() {
        let (_, needs) = rewrite(&Json::parse(DRAGON).unwrap()).unwrap();
        let stack = Fake::new(
            "minecraft:bone",
            r#"{"minecraft:custom_model_data":{"floats":[7]},
                "minecraft:custom_data":{"id":"PET","petInfo":"{\"type\":\"X\",\"skin\":\"DRAGON_NEON\"}"}}"#,
        );
        let data = model_data(&needs, &stack, &World::default()).unwrap();
        // Inner nodes are written first.
        let [skin, has] = needs.properties[..] else { panic!() };
        assert_eq!(data.get("floats").unwrap().items()[0], Json::Number(7.0));
        assert_eq!(data.get("flags").unwrap().items()[has], Json::Bool(true));
        assert_eq!(data.get("strings").unwrap().items()[skin], "dragon_neon".into());
        assert!(model_data(&Needs::default(), &stack, &World::default()).is_none());
    }
}
