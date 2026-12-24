use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::KATAKANA_WORDS;

const SPELLING_COLUMN: usize = 0;
const WORD_COLUMN: usize = 1;

#[derive(Clone, Copy)]
pub enum CorpusReading {
    Word(&'static str),
    Name,
}

type CorpusReadings = HashMap<&'static str, CorpusReading>;

fn load_table() -> Result<CorpusReadings, String> {
    let rows = data_table::load_rows(&KATAKANA_WORDS)?;
    Ok(rows
        .iter()
        .map(|row| {
            let word = row.optional(WORD_COLUMN);
            (row.cell(SPELLING_COLUMN), word.map_or(CorpusReading::Name, CorpusReading::Word))
        })
        .collect())
}

pub static TABLE: DataTable<CorpusReadings> = DataTable::new(load_table);

pub fn corpus_reading(spelling: &str) -> Option<CorpusReading> {
    TABLE.get().get(spelling).copied()
}
