fn catharsis_root(
    prepared: ::std::path::PathBuf,
    cache: ::std::path::PathBuf,
    source: horizon_assets::resource_source::ResourceSource,
    original: impl FnOnce(::std::path::PathBuf, ::std::path::PathBuf, horizon_assets::resource_source::ResourceSource) -> horizon_assets::resource_source::ResourceRoot,
) -> horizon_assets::resource_source::ResourceRoot {
    crate::game::packs::catharsis_packs::finish(original(prepared, cache, source))
}