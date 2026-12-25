fn catharsis_item(
    game: &Game<'_>,
    value: ::std::sync::Arc<horizon_assets::item_model::StackView>,
) -> ::std::sync::Arc<horizon_assets::item_model::StackView> {
    let models = &game.pack.item_renderer.models;
    let changed = crate::game::resource_tables::catharsis_stack::changed(models, &value);
    ::catharsis::fall_through(changed.as_ref().is_some_and(|(_, fallthrough)| *fallthrough));
    changed.map_or(value, |(changed, _)| ::std::sync::Arc::new(changed))
}