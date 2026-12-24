use std::sync::OnceLock;

use crate::fast_hash::HashMap;
use crate::table_schema::ADVERB_VERB;

const LEMMA_COLUMN: usize = 0;
const VERB_COLUMN: usize = 2;
const BECOME_COLUMN: usize = 5;

#[derive(Clone, Copy)]
pub struct LightVerbStems {
    pub do_stem: &'static str,
    pub become_stem: Option<&'static str>,
}

pub fn check() -> Result<(), String> {
    stems_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn light_verb_stems(adverb_lemma: &str) -> Option<LightVerbStems> {
    stems().get(adverb_lemma).copied()
}

fn stems() -> &'static HashMap<&'static str, LightVerbStems> {
    stems_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn stems_result() -> &'static Result<HashMap<&'static str, LightVerbStems>, String> {
    static STEMS: OnceLock<Result<HashMap<&'static str, LightVerbStems>, String>> = OnceLock::new();
    STEMS.get_or_init(load_stems)
}

fn load_stems() -> Result<HashMap<&'static str, LightVerbStems>, String> {
    let rows = ADVERB_VERB.rows(ADVERB_VERB.text())?;
    let mut by_lemma: HashMap<&'static str, LightVerbStems> = HashMap::default();
    for row in rows.iter() {
        by_lemma.entry(row.cell(LEMMA_COLUMN)).or_insert(LightVerbStems {
            do_stem: row.cell(VERB_COLUMN),
            become_stem: Some(row.cell(BECOME_COLUMN)).filter(|stem| !stem.is_empty()),
        });
    }
    Ok(by_lemma)
}
