fn catharsis_item_as_is(
    game: &Game<'_>,
    stack: &ItemStack,
    display: DisplayContext,
    owner: Option<&OwnerState>,
    seed: i32,
    value: ItemRenderState,
) -> ItemRenderState {
    // The packs' model leaves the item as it is: draw the stack's own.
    if !::catharsis::fall_through(false) || !value.layers.is_empty() {
        return value;
    }
    let view = item_render::stack_view_shared(stack);
    let env = game.item_env();
    let mut state = game.with_item_level(|level| {
        let layers = ::std::vec::Vec::new();
        game.pack.item_renderer.resolve_with_rule_into(
            &view, display, owner, Some(level), seed, &env, None, layers,
        )
    });
    state.hdr_tier = value.hdr_tier;
    state.hdr_light = value.hdr_light;
    state
}