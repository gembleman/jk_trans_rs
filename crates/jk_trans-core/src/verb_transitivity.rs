use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::lemma::headword_of;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::VERB_TRANSITIVITY;
use crate::token::{Token, e_row_end_to_u_row};
use crate::transfer::rewrite_syntax::Filter;
use crate::transfer::rewrite_table::matcher::apply_filter;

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

pub fn has_intransitive_godan_partner(token: &Token) -> bool {
    let headword = headword_of(token.lemma_base());
    let Some(stem) = headword.strip_suffix('る') else { return false };
    let partner = apply_filter(Filter::Edan, stem);
    TABLE.get().classes.get(headword) == Some(&Transitivity::Transitive) && is_intransitive(&partner)
}

fn is_path_motion(headword: &str) -> bool {
    semantic_class::has(headword, SemClass::PathMotionVerb)
}

pub fn is_potential_of_transitive(key: &str) -> bool {
    headword_of(key)
        .strip_suffix('る')
        .and_then(e_row_end_to_u_row)
        .is_some_and(|base| transitivity_of_verb(&base) == Some(Transitivity::Transitive))
}

pub fn is_path_motion_verb(key: &str) -> bool {
    is_path_motion(headword_of(key))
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
