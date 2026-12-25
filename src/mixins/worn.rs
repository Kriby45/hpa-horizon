fn catharsis_worn(
    stack: &horizon_client::items::ItemStack,
    items: &horizon_client::items::Items,
    original: impl FnOnce(&horizon_client::items::ItemStack, &horizon_client::items::Items) -> Option<horizon_client::item_sync::Equippable>,
) -> Option<horizon_client::item_sync::Equippable> {
    let mut worn = original(stack, items)?;
    if let Some(asset) = crate::game::resource_tables::catharsis_stack::armor(stack) {
        worn.asset_id = Some(asset);
    }
    Some(worn)
}
