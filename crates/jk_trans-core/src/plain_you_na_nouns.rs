use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::table_schema::PLAIN_YOU_NA_NOUNS;

const NOUN_COLUMN: usize = 0;

fn load_table() -> Result<HashSet<&'static str>, String> {
    let rows = data_table::load_rows(&PLAIN_YOU_NA_NOUNS)?;
    let mut nouns = HashSet::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        if !nouns.insert(row.cell(NOUN_COLUMN)) {
            return Err(row.cell_error(NOUN_COLUMN, "noun not listed earlier"));
        }
    }
    Ok(nouns)
}

pub(crate) static TABLE: DataTable<HashSet<&'static str>> = DataTable::new(load_table);

pub fn reads_plain(noun: &str) -> bool {
    TABLE.get().contains(noun)
}
