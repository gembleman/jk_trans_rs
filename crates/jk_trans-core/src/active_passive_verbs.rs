use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::table_schema::ACTIVE_PASSIVE_VERBS;

const VERB_COLUMN: usize = 0;

fn load_table() -> Result<HashSet<&'static str>, String> {
    let rows = data_table::load_rows(&ACTIVE_PASSIVE_VERBS)?;
    let mut verbs = HashSet::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        if !verbs.insert(row.cell(VERB_COLUMN)) {
            return Err(row.cell_error(VERB_COLUMN, "verb not listed earlier"));
        }
    }
    Ok(verbs)
}

pub(crate) static TABLE: DataTable<HashSet<&'static str>> = DataTable::new(load_table);

pub fn prefers_active(verb: &str) -> bool {
    TABLE.get().contains(verb)
}
