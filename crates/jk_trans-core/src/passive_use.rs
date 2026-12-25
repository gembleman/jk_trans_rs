use crate::conjugate::{PassiveForm, PredKind, PredOp, Stem};
use crate::data_table::{self, DataTable};
use crate::fast_hash::{HashMap, HashSet};
use crate::layer::Layer;
use crate::table_schema::{PASSIVE_UNDERGO, PASSIVE_USE};
use crate::transfer::layers::StemLayers;
use crate::transfer::lexical_passive::lexical_passive_of;

const STEM_COLUMN: usize = 0;
const VERB_COLUMN: usize = 0;
const WORD_COLUMN: usize = 1;
const SUFFERING_SUFFIX: &str = "당하";

fn load_in_use() -> Result<HashSet<&'static str>, String> {
    let rows = data_table::load_rows(&PASSIVE_USE)?;
    let mut stems = HashSet::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        if !stems.insert(row.cell(STEM_COLUMN)) {
            return Err(row.cell_error(STEM_COLUMN, "stem not listed earlier"));
        }
    }
    Ok(stems)
}

fn load_undergo() -> Result<HashMap<&'static str, &'static str>, String> {
    let rows = data_table::load_rows(&PASSIVE_UNDERGO)?;
    let mut words = HashMap::default();
    for row in &rows {
        if words.insert(row.cell(VERB_COLUMN), row.cell(WORD_COLUMN)).is_some() {
            return Err(row.cell_error(VERB_COLUMN, "verb not listed earlier"));
        }
    }
    Ok(words)
}

pub(crate) static IN_USE: DataTable<HashSet<&'static str>> = DataTable::new(load_in_use);
pub(crate) static UNDERGO: DataTable<HashMap<&'static str, &'static str>> = DataTable::new(load_undergo);

fn in_use(passive: &str) -> bool {
    let head = passive.rsplit_once(' ').map_or(passive, |(_, head)| head);
    IN_USE.get().contains(head)
}

pub fn undergoing_for_unused(active: &Stem, passive: &Stem, verb: &str) -> Option<Stem> {
    if active.outer_is_causative()
        || in_use(&passive.text)
        || lexical_passive_of(&active.text) == Some(passive.text.as_str())
    {
        return None;
    }
    let word = *UNDERGO.get().get(verb)?;
    Some(match word.strip_suffix(SUFFERING_SUFFIX) {
        Some(noun) => Stem::layered_text_regular_over(active, noun, PredKind::Action, Layer::passive_dang()),
        None => Stem::regular(word, PredKind::Action)
            .derived_from(active)
            .marked(PredOp::Passive { form: PassiveForm::Bada, lexical: true }),
    })
}
