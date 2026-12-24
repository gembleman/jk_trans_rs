use crate::conjugate::PredKind;
use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::korean_verb;
use crate::table_schema::NOMINAL_PREDICATES;

const NOMINAL_COLUMN: usize = 0;
const PREDICATE_COLUMN: usize = 1;
const POS_COLUMN: usize = 2;
const VERB_POS: &str = "동사";
const ADJECTIVE_POS: &str = "형용사";
const EOJEOL_SEPARATOR: char = ' ';
const REPEATED_NOMINAL: &str = "the same noun form appears twice";
const UNKNOWN_POS: &str = "the part of speech is neither verb nor adjective";

#[derive(Clone, Copy)]
struct Predicate {
    lemma: &'static str,
    kind: PredKind,
}

pub(crate) struct NominalPredicates {
    by_nominal: HashMap<&'static str, Predicate>,
}

pub(crate) struct RecoveredPredicate {
    pub dictionary_form: String,
    pub kind: PredKind,
}

fn load_table() -> Result<NominalPredicates, String> {
    let mut by_nominal = HashMap::default();
    for row in NOMINAL_PREDICATES.read_rows(NOMINAL_PREDICATES.text())? {
        let row = row?;
        let kind = match row.cell(POS_COLUMN) {
            VERB_POS => PredKind::Action,
            ADJECTIVE_POS => PredKind::Descriptive,
            _ => return Err(row.cell_error(POS_COLUMN, UNKNOWN_POS)),
        };
        let predicate = Predicate { lemma: row.cell(PREDICATE_COLUMN), kind };
        if by_nominal.insert(row.cell(NOMINAL_COLUMN), predicate).is_some() {
            return Err(row.cell_error(NOMINAL_COLUMN, REPEATED_NOMINAL));
        }
    }
    Ok(NominalPredicates { by_nominal })
}

pub(crate) static TABLE: DataTable<NominalPredicates> = DataTable::new(load_table);

pub(crate) fn recovered(gloss: &str) -> Option<RecoveredPredicate> {
    let nominal = gloss.rsplit(EOJEOL_SEPARATOR).next()?;
    let predicate = TABLE.get().by_nominal.get(nominal)?;
    let lead = gloss.strip_suffix(nominal)?;
    let dictionary_form = crate::hangul::concat(lead, predicate.lemma);
    let kind = match korean_verb::predicate_kind(predicate.lemma) {
        Some(PredKind::Existence) => PredKind::Existence,
        _ => predicate.kind,
    };
    Some(RecoveredPredicate { dictionary_form, kind })
}
