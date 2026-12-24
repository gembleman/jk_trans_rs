use crate::baked_cache::{BakedCache, Digest, DigestBuilder, FormatDigest};
use crate::runtime_env;
use jk_trans_dict_build::LayerSources;
use std::io;

const FORMAT_TAG: &str = "jk_trans-layer-bake";
const CACHE_DIRECTORY: &str = "jk_trans_layer_cache";

fn cache_key(sources: &LayerSources) -> io::Result<Digest> {
    let inputs = sources.inputs();
    let mut digest = DigestBuilder::for_format(FORMAT_TAG);
    digest.write_length(inputs.len());
    for (name, bytes) in inputs {
        digest.write_framed(name.as_bytes());
        digest.write_framed(bytes);
    }
    digest.write_executable()?;
    Ok(digest.finish())
}

pub(crate) struct LayerBakeCache {
    cache: BakedCache,
}

impl LayerBakeCache {
    pub(crate) fn open(sources: &LayerSources) -> Option<Self> {
        if !runtime_env::layer_cache_enabled() {
            return None;
        }
        let key = cache_key(sources).ok()?;
        Some(Self { cache: BakedCache::new(CACHE_DIRECTORY, &key) })
    }

    pub(crate) fn restore(&self) -> Option<&'static [u8]> {
        let baked = self.cache.read()?;
        self.cache.mark_used();
        Some(baked)
    }

    pub(crate) fn store(&self, baked: &[u8]) {
        self.cache.store(baked);
    }
}
