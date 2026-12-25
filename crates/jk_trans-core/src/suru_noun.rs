use crate::data_table::DataTable;
use crate::fast_hash::HashSet;
use crate::table_schema::SURU_NOUNS;

const NOUN_COLUMN: usize = 0;

pub(crate) struct SuruNouns {
    headwords: HashSet<&'static str>,
    longest: usize,
}

fn load_table() -> Result<SuruNouns, String> {
    let headwords = SURU_NOUNS
        .read_rows(SURU_NOUNS.text())?
        .map(|row| Ok(row?.cell(NOUN_COLUMN)))
        .collect::<Result<HashSet<&'static str>, String>>()?;
    let longest = headwords.iter().map(|headword| headword.len()).max().unwrap_or(0);
    Ok(SuruNouns { headwords, longest })
}

pub(crate) static TABLE: DataTable<SuruNouns> = DataTable::new(load_table);

pub fn is_suru_verb_noun(headword: &str) -> bool {
    let table = TABLE.get();
    headword.len() <= table.longest && table.headwords.contains(headword)
}
