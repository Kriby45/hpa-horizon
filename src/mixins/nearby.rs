fn catharsis_nearby(
    game: &Game<'_>,
    value: Vec<(i32, i32, i32)>,
) -> Vec<(i32, i32, i32)> {
    crate::game::resource_tables::catharsis_blocks::put_off_nearby(game, value)
}
