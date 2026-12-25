fn catharsis_meshes(
    game: &Game<'_>,
    value: (Uploads, Vec<Arc<horizon_client::chunk::Chunk>>),
) -> (Uploads, Vec<Arc<horizon_client::chunk::Chunk>>) {
    let (uploads, unloaded) = value;
    (crate::game::resource_tables::catharsis_blocks::meshes(game, uploads), unloaded)
}