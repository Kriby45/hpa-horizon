fn catharsis_item_kept(
    stack: &ItemStack,
    value: ::std::option::Option<::std::sync::Arc<horizon_client::item_render::CachedStaticItem>>,
) -> ::std::option::Option<::std::sync::Arc<horizon_client::item_render::CachedStaticItem>> {
    // The game keeps how an item with this model looked; the packs may draw this one another way.
    if ::catharsis::active() && stack.data().is_some() { None } else { value }
}