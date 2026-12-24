use crate::data_table::DataTable;
use crate::fast_hash::HashSet;
use crate::table_schema::UNIDIC_VERBS;

const VERB_COLUMN: usize = 0;

fn load_table() -> Result<HashSet<&'static str>, String> {
    UNIDIC_VERBS.read_rows(UNIDIC_VERBS.text())?.map(|row| Ok(row?.cell(VERB_COLUMN))).collect()
}

pub(crate) static TABLE: DataTable<HashSet<&'static str>> = DataTable::new(load_table);

pub fn is_verb(dictionary_form: &str) -> bool {
    TABLE.get().contains(dictionary_form)
}
