use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::table_schema::LASTING_STATE_STEMS;

const STEM_COLUMN: usize = 0;

fn load_table() -> Result<HashSet<&'static str>, String> {
    let rows = data_table::load_rows(&LASTING_STATE_STEMS)?;
    let mut stems = HashSet::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        if !stems.insert(row.cell(STEM_COLUMN)) {
            return Err(row.cell_error(STEM_COLUMN, "stem not listed earlier"));
        }
    }
    Ok(stems)
}

pub(crate) static TABLE: DataTable<HashSet<&'static str>> = DataTable::new(load_table);

pub fn keeps_state(stem: &str) -> bool {
    stem.rsplit(' ').next().is_some_and(|last_word| TABLE.get().contains(last_word))
}
