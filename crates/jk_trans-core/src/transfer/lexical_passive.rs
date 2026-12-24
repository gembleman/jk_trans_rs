use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::table_schema::LEXICAL_PASSIVE;

const ACTIVE_COLUMN: usize = 0;
const PASSIVE_COLUMN: usize = 1;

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
