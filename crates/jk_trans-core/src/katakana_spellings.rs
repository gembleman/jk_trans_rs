use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::KATAKANA_SPELLINGS;

const SPELLING_COLUMN: usize = 0;
const KOREAN_COLUMN: usize = 1;
const USE_COLUMN: usize = 2;

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum SpellingUse {
    Always,
    Name,
    Called,
    Joined,
}

type FormsBySpelling = HashMap<&'static str, (SpellingUse, &'static str)>;

#[derive(Default)]
pub struct ReferenceForms {
    anywhere: FormsBySpelling,
    called: HashMap<&'static str, &'static str>,
    joined: HashMap<&'static str, &'static str>,
}

fn spelling_use(cell: &str) -> Result<SpellingUse, String> {
    match cell {
        "always" => Ok(SpellingUse::Always),
        "name" => Ok(SpellingUse::Name),
        "called" => Ok(SpellingUse::Called),
        "joined" => Ok(SpellingUse::Joined),
        other => Err(format!("katakana_spellings: unknown use {other}")),
    }
}

fn load_table() -> Result<ReferenceForms, String> {
    let mut forms = ReferenceForms::default();
    for row in data_table::load_rows(&KATAKANA_SPELLINGS)? {
        let (spelling, korean) = (row.cell(SPELLING_COLUMN), row.cell(KOREAN_COLUMN));
        match spelling_use(row.cell(USE_COLUMN))? {
            SpellingUse::Called => {
                forms.called.insert(spelling, korean);
            }
            SpellingUse::Joined => {
                forms.joined.insert(spelling, korean);
            }
            everywhere => {
                forms.anywhere.insert(spelling, (everywhere, korean));
            }
        }
    }
    Ok(forms)
}

pub static TABLE: DataTable<ReferenceForms> = DataTable::new(load_table);

fn form_for(spelling: &str, wanted: SpellingUse) -> Option<&'static str> {
    TABLE.get().anywhere.get(spelling).filter(|(kept, _)| *kept == wanted).map(|&(_, korean)| korean)
}

pub fn reference_form(spelling: &str) -> Option<&'static str> {
    form_for(spelling, SpellingUse::Always)
}

pub fn foreign_form(spelling: &str) -> Option<&'static str> {
    TABLE.get().anywhere.get(spelling).map(|&(_, korean)| korean)
}

pub fn is_known_spelling(spelling: &str) -> bool {
    TABLE.get().anywhere.contains_key(spelling)
}

pub fn one_word_form(spelling: &str) -> Option<&'static str> {
    TABLE.get().joined.get(spelling).copied().or_else(|| foreign_form(spelling))
}

pub fn called_form(spelling: &str) -> Option<&'static str> {
    TABLE.get().called.get(spelling).copied()
}

pub fn name_only_form(spelling: &str) -> Option<&'static str> {
    form_for(spelling, SpellingUse::Name)
}
