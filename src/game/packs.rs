//! The packs as the game loads them: the folders their options turn on, and the files the mod
//! makes from them.
use super::Pack;
use horizon_assets::resource_source::{Resource, ResourceRoot, ResourceSource};

struct Source<'a>(&'a ResourceSource);

impl ::catharsis::pack::Files for Source<'_> {
    fn list(&self, prefix: &str) -> Vec<String> {
        self.0.list(prefix)
    }
    fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.0.read(name).ok()
    }
}

/// Adds to each pack the folders its options turn on.
pub fn turn_on(packs: &mut [Pack]) {
    ::catharsis::begin_load();
    for pack in packs {
        let meta = pack.source.open().ok().and_then(|source| source.read("pack.mcmeta").ok());
        for folder in meta.map(|meta| ::catharsis::pack_folders(&meta)).unwrap_or_default() {
            if !pack.overlays.contains(&folder) {
                pack.overlays.push(folder);
            }
        }
    }
}

/// Reads what the packs define and lays the files made from it over them.
pub fn finish(root: ResourceRoot) -> ResourceRoot {
    let started = std::time::Instant::now();
    let (files, sprites) = ::catharsis::load(&Source(root.source()));
    if files.is_empty() {
        return root;
    }
    log::info!(
        "Catharsis: {} files made from the resource packs in {:?}",
        files.len(),
        started.elapsed()
    );
    let files = files.into_iter().map(|(name, bytes)| (name, Resource::bytes(bytes))).collect();
    root.with_runtime_textures(files, sprites)
}
