use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::ADNOMINAL_STATE;
use crate::teiru_aspect;
use crate::token::Token;

const LEMMA_COLUMN: usize = 0;
const VOICE_COLUMN: usize = 1;
const PLAIN_VOICE: &str = "plain";
const PASSIVE_VOICE: &str = "passive";
const CAUSATIVE_VOICE: &str = "causative";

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

pub struct AdnominalStateTable {
    voices: HashMap<&'static str, Vec<StateVoice>>,
}

fn load_table() -> Result<AdnominalStateTable, String> {
    let rows = data_table::load_rows(&ADNOMINAL_STATE)?;
    let mut voices: HashMap<&'static str, Vec<StateVoice>> =
        HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let voice = StateVoice::parse(row.cell(VOICE_COLUMN))
            .ok_or_else(|| row.cell_error(VOICE_COLUMN, "unknown voice"))?;
        let known = voices.entry(row.cell(LEMMA_COLUMN)).or_default();
        if known.contains(&voice) {
            return Err(row.cell_error(VOICE_COLUMN, "an earlier row has the same (lemma, voice)"));
        }
        known.push(voice);
    }
    Ok(AdnominalStateTable { voices })
}

pub static TABLE: DataTable<AdnominalStateTable> = DataTable::new(load_table);

pub fn reads_as_state(content: &[Token], voice: StateVoice) -> bool {
    teiru_aspect::content_key(content)
        .and_then(|key| TABLE.get().voices.get(&*key).map(|known| known.contains(&voice)))
        .unwrap_or(false)
}
