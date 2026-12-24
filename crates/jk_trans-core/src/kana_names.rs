use std::collections::HashMap;

use crate::data_table::{self, DataTable};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::KANA_NAMES;

const NAME_COLUMN: usize = 0;
const PROVEN_COLUMN: usize = 3;
const REFUSED_COLUMN: usize = 4;

pub struct CountedHonorifics {
    proven: &'static str,
    refused: &'static str,
}

fn load_table() -> Result<HashMap<&'static str, CountedHonorifics>, String> {
    let rows = data_table::load_rows(&KANA_NAMES)?;
    Ok(rows
        .iter()
        .map(|row| {
            let counted = CountedHonorifics { proven: row.cell(PROVEN_COLUMN), refused: row.cell(REFUSED_COLUMN) };
            (row.cell(NAME_COLUMN), counted)
        })
        .collect())
}

pub static TABLE: DataTable<HashMap<&'static str, CountedHonorifics>> = DataTable::new(load_table);

fn lists(honorifics: &str, honorific: &str) -> bool {
    honorifics.split(' ').any(|listed| listed == honorific)
}

pub fn is_name_before_honorific(word: &str) -> bool {
    TABLE.get().contains_key(word)
}

pub fn is_proven_name(word: &str, honorific: &str) -> bool {
    TABLE.get().get(word).is_some_and(|counted| lists(counted.proven, honorific))
}

pub fn is_possible_name(word: &str, honorific: &str) -> bool {
    semantic_class::has(honorific, SemClass::ListedNameHonorific)
        && TABLE.get().get(word).is_some_and(|counted| !lists(counted.refused, honorific))
}
