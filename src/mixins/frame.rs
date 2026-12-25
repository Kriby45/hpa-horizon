fn catharsis_frame(game: &mut Game<'_>) {
    ::catharsis::draw_slot(None);
    crate::game::resource_tables::catharsis_client::frame(game);
}