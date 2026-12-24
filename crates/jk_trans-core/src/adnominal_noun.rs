use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::ADNOMINAL_NOUNS;

const NOUN_COLUMN: usize = 0;
const ADNOMINAL_COLUMN: usize = 1;

fn load_table() -> Result<HashMap<&'static str, &'static str>, String> {
    let rows = data_table::load_rows(&ADNOMINAL_NOUNS)?;
    let mut nouns = HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        if nouns.insert(row.cell(NOUN_COLUMN), row.cell(ADNOMINAL_COLUMN)).is_some() {
            return Err(row.cell_error(NOUN_COLUMN, "noun not listed earlier"));
        }
    }
    Ok(nouns)
}

pub(crate) static TABLE: DataTable<HashMap<&'static str, &'static str>> = DataTable::new(load_table);

pub fn adnominal_form(noun: &str) -> Option<&'static str> {
    TABLE.get().get(noun).copied()
}
