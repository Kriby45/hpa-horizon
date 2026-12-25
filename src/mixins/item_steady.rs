fn hpa_item_steady(stack: &ItemStack, value: bool) -> bool {
    // The packs' model may change with the item's place in the world or its use.
    value && !(::hpa::active() && stack.data().is_some())
}