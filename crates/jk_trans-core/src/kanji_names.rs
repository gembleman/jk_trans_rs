use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::KANJI_NAMES;

const SPELLING_COLUMN: usize = 0;
const KOREAN_COLUMN: usize = 1;
const TITLED_COLUMN: usize = 2;
const BARE_COLUMN: usize = 3;

pub struct ReferenceName {
    korean: &'static str,
    holds_before_title: bool,
    stands_alone: bool,
}

fn is_yes(cell: &str) -> Result<bool, String> {
    match cell {
        "yes" => Ok(true),
        "no" => Ok(false),
        other => Err(format!("kanji_names: expected yes or no, found {other}")),
    }
}

fn load_table() -> Result<HashMap<&'static str, ReferenceName>, String> {
    data_table::load_rows(&KANJI_NAMES)?
        .iter()
        .map(|row| {
            let holds_before_title = is_yes(row.cell(TITLED_COLUMN))?;
            let stands_alone = is_yes(row.cell(BARE_COLUMN))?;
            let name = ReferenceName { korean: row.cell(KOREAN_COLUMN), holds_before_title, stands_alone };
            Ok((row.cell(SPELLING_COLUMN), name))
        })
        .collect()
}

pub static TABLE: DataTable<HashMap<&'static str, ReferenceName>> = DataTable::new(load_table);

pub fn listed_form(spelling: &str) -> Option<&'static str> {
    TABLE.get().get(spelling).map(|name| name.korean)
}

pub fn name_without_title(spelling: &str) -> Option<&'static str> {
    TABLE.get().get(spelling).filter(|name| name.stands_alone).map(|name| name.korean)
}

pub fn reads_otherwise_before(spelling: &str, honorific: &str) -> bool {
    TABLE.get().get(spelling).is_some_and(|name| !name.holds_before_title)
        && semantic_class::has(honorific, SemClass::TitleClanHonorific)
}

pub fn reference_name(spelling: &str, honorific: &str) -> Option<&'static str> {
    let name = TABLE.get().get(spelling)?;
    (!reads_otherwise_before(spelling, honorific)).then_some(name.korean)
}
