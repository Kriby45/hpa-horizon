fn hpa_frame(game: &mut Game<'_>) {
    ::hpa::draw_slot(None);
    crate::game::resource_tables::hpa_client::frame(game);
}