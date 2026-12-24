use std::path::Path;

use mecab_rs::{CheckKey, Dictionary, Error, PassedChecks};

use crate::baked_cache::BakedCache;
use crate::runtime_env;

const CACHE_DIRECTORY: &str = "jk_trans_dictionary_check_cache";

struct CachedChecks;

unsafe impl PassedChecks for CachedChecks {
    fn load(&self, key: &CheckKey) -> Option<Vec<u8>> {
        let cache = BakedCache::new(CACHE_DIRECTORY, key);
        let passed = cache.read_owned()?;
        cache.mark_used();
        Some(passed)
    }

    fn store(&self, key: &CheckKey, passed: &[u8]) {
        BakedCache::new(CACHE_DIRECTORY, key).store(passed);
    }
}

pub(super) fn open(path: &Path) -> Result<Dictionary, Error> {
    if runtime_env::bake_cache_enabled() {
        Dictionary::open_with_passed_checks(path, &CachedChecks)
    } else {
        Dictionary::open(path)
    }
}
