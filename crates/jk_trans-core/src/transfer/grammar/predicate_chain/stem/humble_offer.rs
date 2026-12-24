use crate::conjugate::{PredKind, Stem};
use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::HUMBLE_OFFER_STEM;

static HUMBLE_OFFER_STEMS: DataTable<HashMap<&'static str, &'static str>> =
    DataTable::new(load_humble_offer_stems);

fn load_humble_offer_stems() -> Result<HashMap<&'static str, &'static str>, String> {
    let mut stems = HashMap::default();
    for row in data_table::load_rows(&HUMBLE_OFFER_STEM)? {
        if stems.insert(row.cell(0), row.cell(1)).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same humble offer verb lemma"));
        }
    }
    Ok(stems)
}

pub fn humble_offer_stem(lemma: &str) -> Option<Stem> {
    let ko_stem = HUMBLE_OFFER_STEMS.get().get(lemma)?;
    Some(Stem::new(*ko_stem, PredKind::Action))
}

pub fn check() -> Result<(), String> {
    HUMBLE_OFFER_STEMS.check()
}
