use std::sync::LazyLock;

use fst::Set;

static BAKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/sino_headwords.fst"));

static SET: LazyLock<Set<&'static [u8]>> =
    LazyLock::new(|| Set::new(BAKED).expect("Sino-Korean headword set baked by build.rs"));

pub fn is_attested(surface: &str, headword: &str) -> bool {
    SET.contains(format!("{surface}\u{0}{headword}"))
}

pub fn is_written_solid(surface: &str, headword: &str) -> bool {
    let key = format!("{surface}\u{0}{headword}");
    SET.contains(&key) && !SET.contains(format!("{key}\u{0}"))
}
