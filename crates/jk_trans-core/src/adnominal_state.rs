use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::symbol_table::sense_tag_base;
use crate::table_schema::ADNOMINAL_STATE;
use crate::teiru_aspect;
use crate::token::Token;

const LEMMA_COLUMN: usize = 0;
const VOICE_COLUMN: usize = 1;
const HEAD_COLUMN: usize = 2;
const PLAIN_VOICE: &str = "plain";
const PASSIVE_VOICE: &str = "passive";
const CAUSATIVE_VOICE: &str = "causative";
const ANY_HEAD: &str = "any";
const PERSON_HEAD: &str = "person";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateVoice {
    Plain,
    Passive,
    Causative,
}

impl StateVoice {
    fn parse(text: &str) -> Option<Self> {
        match text {
            PLAIN_VOICE => Some(Self::Plain),
            PASSIVE_VOICE => Some(Self::Passive),
            CAUSATIVE_VOICE => Some(Self::Causative),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HeadScope {
    Any,
    Person,
}

impl HeadScope {
    fn parse(text: &str) -> Option<Self> {
        match text {
            ANY_HEAD => Some(Self::Any),
            PERSON_HEAD => Some(Self::Person),
            _ => None,
        }
    }
}

pub struct AdnominalStateTable {
    voices: HashMap<&'static str, Vec<(StateVoice, HeadScope)>>,
}

fn load_table() -> Result<AdnominalStateTable, String> {
    let rows = data_table::load_rows(&ADNOMINAL_STATE)?;
    let mut voices: HashMap<&'static str, Vec<(StateVoice, HeadScope)>> =
        HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let voice = StateVoice::parse(row.cell(VOICE_COLUMN))
            .ok_or_else(|| row.cell_error(VOICE_COLUMN, "unknown voice"))?;
        let scope = HeadScope::parse(row.cell(HEAD_COLUMN))
            .ok_or_else(|| row.cell_error(HEAD_COLUMN, "unknown head"))?;
        let known = voices.entry(row.cell(LEMMA_COLUMN)).or_default();
        if known.iter().any(|(other, _)| *other == voice) {
            return Err(row.cell_error(VOICE_COLUMN, "an earlier row has the same (lemma, voice)"));
        }
        known.push((voice, scope));
    }
    Ok(AdnominalStateTable { voices })
}

pub static TABLE: DataTable<AdnominalStateTable> = DataTable::new(load_table);

pub fn reads_as_state(content: &[Token], voice: StateVoice, person_head: bool) -> bool {
    let Some(key) = teiru_aspect::content_key(content) else {
        return false;
    };
    let voices = &TABLE.get().voices;
    voices.get(&*key).or_else(|| voices.get(sense_tag_base(&key)?)).is_some_and(|known| {
        known.iter().any(|&(listed, scope)| {
            listed == voice && (scope == HeadScope::Any || person_head)
        })
    })
}
