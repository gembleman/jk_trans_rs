use std::sync::LazyLock;

use crate::conjugate::{PredKind, Stem};
use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::table_schema::LEXICAL_PASSIVE;
use crate::verb_government::korean_stem_takes_only_object_senses;

const ACTIVE_COLUMN: usize = 0;
const PASSIVE_COLUMN: usize = 1;
const INCHOATIVE_ENDING: char = '지';
const PASSIVE_AFFIXES: [char; 4] = ['이', '히', '리', '기'];

fn load_pairs() -> Result<HashMap<&'static str, &'static str>, String> {
    let mut pairs = HashMap::default();
    for row in LEXICAL_PASSIVE.read_rows(LEXICAL_PASSIVE.text())? {
        let row = row?;
        if pairs.insert(row.cell(ACTIVE_COLUMN), row.cell(PASSIVE_COLUMN)).is_some() {
            return Err(row.error("an earlier row has the same active"));
        }
    }
    Ok(pairs)
}

pub static TABLE: DataTable<HashMap<&'static str, &'static str>> = DataTable::new(load_pairs);

pub fn lexical_passive_of(active: &str) -> Option<&'static str> {
    TABLE.get().get(active).copied()
}

struct PassiveHead {
    passive: &'static str,
    connective: String,
}

static AFFIXED_HEADS: LazyLock<Vec<PassiveHead>> = LazyLock::new(|| {
    TABLE
        .get()
        .values()
        .filter(|passive| passive.ends_with(PASSIVE_AFFIXES))
        .map(|&passive| {
            let connective = Stem::regular(passive, PredKind::Action).a_form();
            PassiveHead { passive, connective }
        })
        .collect()
});

pub fn reads_as_passive(stem: &str) -> bool {
    stem.ends_with(INCHOATIVE_ENDING) || TABLE.get().values().any(|&passive| passive == stem)
}

pub fn is_compound_passive(stem: &str) -> bool {
    let longer = |rest: &str| !rest.is_empty();
    !korean_stem_takes_only_object_senses(stem) && AFFIXED_HEADS.iter().any(|head| {
        stem.strip_prefix(head.connective.as_str()).is_some_and(longer)
            || stem.strip_suffix(head.passive).is_some_and(longer)
    })
}
