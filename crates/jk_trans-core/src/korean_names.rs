use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::KOREAN_NAMES;

const NAME_COLUMN: usize = 0;
const KOREAN_COLUMN: usize = 1;

fn load_table() -> Result<HashMap<&'static str, &'static str>, String> {
    let rows = data_table::load_rows(&KOREAN_NAMES)?;
    Ok(rows.iter().map(|row| (row.cell(NAME_COLUMN), row.cell(KOREAN_COLUMN))).collect())
}

pub static TABLE: DataTable<HashMap<&'static str, &'static str>> = DataTable::new(load_table);

pub fn reference_name(surname: &str, given: &str) -> Option<&'static str> {
    TABLE.get().get(format!("{surname}・{given}").as_str()).copied()
}
