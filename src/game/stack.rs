//! Item stacks as the mod reads them, and with the packs' models and armour.
use horizon_assets::item_model::{ItemModels, StackView};
use horizon_client::item_render::stack_view_shared;
use serde_json::Value;

pub struct View<'a>(pub &'a StackView);

fn read(value: &Value) -> ::catharsis::json::Json {
    use ::catharsis::json::Json;
    match value {
        Value::Null => Json::Null,
        Value::Bool(on) => Json::Bool(*on),
        Value::Number(n) => Json::Number(n.as_f64().unwrap_or_default()),
        Value::String(text) => Json::Text(text.clone()),
        Value::Array(items) => Json::List(items.iter().map(read).collect()),
        Value::Object(map) => Json::Object(map.iter().map(|(k, v)| (k.clone(), read(v))).collect()),
    }
}

impl ::catharsis::sky::Stack for View<'_> {
    fn item(&self) -> &str {
        &self.0.item
    }
    fn component(&self, key: &str) -> Option<::catharsis::json::Json> {
        self.0.patch.get(key)?.as_ref().map(read)
    }
}

/// `stack` with the packs' model for it, and whether a model that draws nothing leaves the
/// stack as it is; `None` when the packs have no model for it.
pub fn changed(models: &ItemModels, stack: &StackView) -> Option<(StackView, bool)> {
    if !::catharsis::active() {
        return None;
    }
    let plan = ::catharsis::item(&View(stack), &|id| models.definitions.contains_key(id))?;
    let mut changed = stack.clone();
    changed.patch.insert("minecraft:item_model".to_owned(), Some(Value::String(plan.model)));
    if let Some(data) = plan.data.and_then(|data| serde_json::from_str(&data.write()).ok()) {
        changed.patch.insert("minecraft:custom_model_data".to_owned(), Some(data));
    }
    Some((changed, plan.fallthrough))
}

/// The equipment asset the packs give a worn stack.
pub fn armor(stack: &horizon_client::items::ItemStack) -> Option<String> {
    if stack.data().is_none() || !::catharsis::has_armor() {
        return None;
    }
    ::catharsis::armor(&View(&stack_view_shared(stack)))
}
