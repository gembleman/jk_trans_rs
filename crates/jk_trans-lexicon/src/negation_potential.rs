use std::sync::OnceLock;

use crate::fast_hash::HashMap;
use crate::table_schema::NEGATION_POTENTIAL;

const LEMMA_COLUMN: usize = 0;
const TENSE_COLUMN: usize = 1;
const PAST_TENSE: &str = "past";
const NONPAST_TENSE: &str = "nonpast";

#[derive(Clone, Copy, Default)]
struct PotentialTenses {
    past: bool,
    nonpast: bool,
}

type Verbs = HashMap<&'static str, PotentialTenses>;

pub fn check() -> Result<(), String> {
    verbs_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn negates_as_potential(lemma: &str, past: bool) -> bool {
    let verbs = verbs_result().as_ref().unwrap_or_else(|error| panic!("{error}"));
    verbs.get(lemma).is_some_and(|tenses| if past { tenses.past } else { tenses.nonpast })
}

fn verbs_result() -> &'static Result<Verbs, String> {
    static VERBS: OnceLock<Result<Verbs, String>> = OnceLock::new();
    VERBS.get_or_init(load_verbs)
}

fn load_verbs() -> Result<Verbs, String> {
    let rows = NEGATION_POTENTIAL.rows(NEGATION_POTENTIAL.text())?;
    let mut verbs = Verbs::default();
    for row in rows.iter() {
        let tenses = verbs.entry(row.cell(LEMMA_COLUMN)).or_default();
        match row.cell(TENSE_COLUMN) {
            PAST_TENSE => tenses.past = true,
            NONPAST_TENSE => tenses.nonpast = true,
            other => return Err(format!("negation_potential.tsv: unknown tense {other}")),
        }
    }
    Ok(verbs)
}
