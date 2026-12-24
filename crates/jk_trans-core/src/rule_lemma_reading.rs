use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::RULE_LEMMA_READINGS;

const HEADWORD_COLUMN: usize = 0;
const READINGS_COLUMN: usize = 1;
const READING_SEPARATOR: char = '|';

type ReadingsByHeadword = HashMap<&'static str, Vec<&'static str>>;

fn load_table() -> Result<ReadingsByHeadword, String> {
    let rows = data_table::load_rows(&RULE_LEMMA_READINGS)?;
    Ok(rows
        .iter()
        .map(|row| (row.cell(HEADWORD_COLUMN), row.cell(READINGS_COLUMN).split(READING_SEPARATOR).collect()))
        .collect())
}

pub(crate) static TABLE: DataTable<ReadingsByHeadword> = DataTable::new(load_table);

pub(crate) fn readings_of(headword: &str) -> &'static [&'static str] {
    TABLE.get().get(headword).map_or(&[], Vec::as_slice)
}
