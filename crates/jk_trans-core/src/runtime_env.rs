use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn rules_dir() -> Option<PathBuf> {
    std::env::var_os("JK_TRANS_RULES_DIR").map(PathBuf::from)
}

pub fn mecab_dict() -> Option<PathBuf> {
    std::env::var_os("JK_TRANS_MECAB_DICT")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn mecab_dicdir() -> Option<PathBuf> {
    std::env::var_os("MECAB_DICDIR").map(PathBuf::from)
}

pub fn diag_force_rank() -> usize {
    static FORCED: OnceLock<usize> = OnceLock::new();
    *FORCED.get_or_init(|| {
        std::env::var("JK_TRANS_DIAG_FORCE_RANK")
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0)
    })
}

pub fn dict_rebuild() -> bool {
    std::env::var_os("JK_TRANS_DICT_REBUILD").is_some_and(|value| value == "1")
}

fn switch_not_off(name: &str) -> bool {
    std::env::var_os(name).is_none_or(|value| value != "off")
}

pub fn bake_cache_enabled() -> bool {
    switch_not_off("JK_TRANS_BAKE_CACHE")
}

pub fn ext_cache_enabled() -> bool {
    bake_cache_enabled() && switch_not_off("JK_TRANS_EXT_CACHE")
}

pub fn rules_cache_enabled() -> bool {
    bake_cache_enabled() && switch_not_off("JK_TRANS_RULES_CACHE")
}

pub fn layer_cache_enabled() -> bool {
    bake_cache_enabled() && !dict_rebuild()
}

#[inline]
pub fn stage_counts() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("JK_TRANS_STAGE_COUNTS").is_some_and(|value| value == "1"))
}

pub fn diag_stage_cache() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("JK_TRANS_DIAG_STAGE_CACHE").is_some_and(|value| value == "1"))
}

pub fn vacant_ctx_report() -> Option<&'static Path> {
    static REPORT: OnceLock<Option<PathBuf>> = OnceLock::new();
    REPORT
        .get_or_init(|| std::env::var_os("JK_TRANS_VACANT_CTX_REPORT").map(PathBuf::from))
        .as_deref()
}

#[cfg(windows)]
pub fn normal_priority() -> bool {
    std::env::var_os("JK_TRANS_NORMAL_PRIORITY").is_some_and(|value| value == "1")
}
