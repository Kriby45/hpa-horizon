fn catharsis_bare(
    base: horizon_assets::resource_source::ResourceRoot,
    enabled: &[Pack],
    original: impl FnOnce(horizon_assets::resource_source::ResourceRoot, &[Pack]) -> horizon_client::Result<horizon_assets::resource_source::ResourceRoot>,
) -> horizon_client::Result<horizon_assets::resource_source::ResourceRoot> {
    // The server's pack was downloaded and accepted as ever; it is only not laid over the game.
    original(base, if ::catharsis::bare() { &[] } else { enabled })
}