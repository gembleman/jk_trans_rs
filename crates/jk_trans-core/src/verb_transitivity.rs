use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::lemma::headword_of;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::VERB_TRANSITIVITY;
use crate::token::Token;

const LEMMA_COLUMN: usize = 0;
const CLASS_COLUMN: usize = 1;
const INTRANSITIVE_CLASS: &str = "vi";
const TRANSITIVE_CLASS: &str = "vt";
const LABILE_CLASS: &str = "vi|vt";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Transitivity {
    Intransitive,
    Transitive,
    Both,
}

impl Transitivity {
    fn parse(text: &str) -> Option<Self> {
        match text {
            INTRANSITIVE_CLASS => Some(Self::Intransitive),
            TRANSITIVE_CLASS => Some(Self::Transitive),
            LABILE_CLASS => Some(Self::Both),
            _ => None,
        }
    }
}

pub struct TransitivityTable {
    classes: HashMap<&'static str, Transitivity>,
}

fn load_table() -> Result<TransitivityTable, String> {
    let mut classes = HashMap::default();
    for row in VERB_TRANSITIVITY.read_rows(VERB_TRANSITIVITY.text())? {
        let row = row?;
        let class = Transitivity::parse(row.cell(CLASS_COLUMN))
            .ok_or_else(|| row.cell_error(CLASS_COLUMN, "unknown transitivity class"))?;
        classes.insert(row.cell(LEMMA_COLUMN), class);
    }
    Ok(TransitivityTable { classes })
}

pub static TABLE: DataTable<TransitivityTable> = DataTable::new(load_table);

pub fn transitivity_of_verb(key: &str) -> Option<Transitivity> {
    TABLE.get().classes.get(headword_of(key)).copied()
}

fn is_intransitive(headword: &str) -> bool {
    TABLE.get().classes.get(headword) == Some(&Transitivity::Intransitive)
}

pub fn is_intransitive_verb(key: &str) -> bool {
    is_intransitive(headword_of(key))
}

fn is_path_motion(headword: &str) -> bool {
    semantic_class::has(headword, SemClass::PathMotionVerb)
}

fn is_ga_potential_transitive_base(base: &str) -> bool {
    semantic_class::has(base, SemClass::GaPotentialTransitive)
}

fn keeps_ga_by_spelling(token: &Token) -> bool {
    if let Some(spelling) = token.godan_potential_orthography() {
        return !is_ga_potential_transitive_base(&spelling.base)
            && (is_intransitive(&spelling.base) || is_intransitive(spelling.potential));
    }
    let base = token.lemma_base_untagged();
    token.godan_potential_spelling().is_some_and(|potential| {
        !is_ga_potential_transitive_base(base) && (is_intransitive(base) || is_intransitive(&potential))
    })
}

pub fn is_potential_of_intransitive(token: &Token, noun_is_path: bool) -> bool {
    let path_object = noun_is_path && is_path_motion(headword_of(token.lemma_base()));
    !path_object && keeps_ga_by_spelling(token)
}

pub fn takes_accusative(key: &str, noun_is_place: bool) -> bool {
    let headword = headword_of(key);
    !is_intransitive(headword) || (noun_is_place && is_path_motion(headword))
}

pub fn is_intransitive_without_path_object(key: &str) -> bool {
    let headword = headword_of(key);
    is_intransitive(headword) && !is_path_motion(headword)
}
