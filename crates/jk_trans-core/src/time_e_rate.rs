use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::{TIME_E_RATE, TIME_E_RATE_JA};

const KOREAN_COLUMN: usize = 0;
const BARE_RATE_COLUMN: usize = 1;
const TOPIC_RATE_COLUMN: usize = 3;
const TOPIC_COUNT_COLUMN: usize = 4;
const ALSO_RATE_COLUMN: usize = 5;
const ALSO_COUNT_COLUMN: usize = 6;
const JA_LEMMA_COLUMN: usize = 0;
const JA_CONTEXT_COLUMN: usize = 1;
const JA_COUNT_COLUMN: usize = 2;
const JA_RATE_COLUMN: usize = 3;
const MIN_JA_COUNT: u32 = 20;
const MIN_DECISIVE_JA_COUNT: u32 = 200;
const WORD_SEPARATOR: char = ' ';
const MIN_CONTEXT_COUNT: u32 = 30;
const MIN_BARE_RATE: f32 = 0.15;
const MIN_PARTICLE_RATE: f32 = 0.5;
const MIN_FIXED_PARTICLE_RATE: f32 = 0.9;

#[derive(Clone, Copy)]
pub enum ParticleContext {
    Bare,
    Topic,
    Also,
}

struct ContextRate {
    rate: f32,
    count: u32,
}

struct WordRates {
    bare: f32,
    topic: ContextRate,
    also: ContextRate,
}

impl WordRates {
    fn takes_e(&self, context: ParticleContext) -> bool {
        let particle = match context {
            ParticleContext::Bare => None,
            ParticleContext::Topic => Some(&self.topic),
            ParticleContext::Also => Some(&self.also),
        };
        match particle {
            Some(found) if found.count >= MIN_CONTEXT_COUNT => found.rate >= MIN_PARTICLE_RATE,
            _ => self.bare >= MIN_BARE_RATE,
        }
    }
}

pub struct TimeERateTable {
    rates: HashMap<&'static str, WordRates>,
}

fn load_table() -> Result<TimeERateTable, String> {
    let rows = data_table::load_rows(&TIME_E_RATE)?;
    let mut rates = HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let rate_at = |column: usize| {
            row.cell(column)
                .parse::<f32>()
                .map_err(|_| row.cell_error(column, "ratio is not a number"))
        };
        let count_at = |column: usize| {
            row.cell(column)
                .parse::<u32>()
                .map_err(|_| row.cell_error(column, "sample count is not an integer"))
        };
        let word_rates = WordRates {
            bare: rate_at(BARE_RATE_COLUMN)?,
            topic: ContextRate {
                rate: rate_at(TOPIC_RATE_COLUMN)?,
                count: count_at(TOPIC_COUNT_COLUMN)?,
            },
            also: ContextRate {
                rate: rate_at(ALSO_RATE_COLUMN)?,
                count: count_at(ALSO_COUNT_COLUMN)?,
            },
        };
        rates.insert(row.cell(KOREAN_COLUMN), word_rates);
    }
    Ok(TimeERateTable { rates })
}

pub static TABLE: DataTable<TimeERateTable> = DataTable::new(load_table);

pub fn takes_e(korean: &str, context: ParticleContext) -> Option<bool> {
    let rates = &TABLE.get().rates;
    let mut rest = korean;
    loop {
        if let Some(word_rates) = rates.get(rest) {
            return Some(word_rates.takes_e(context));
        }
        rest = rest.split_once(WORD_SEPARATOR)?.1;
    }
}

#[derive(Default)]
struct JaRates {
    bare: Option<ContextRate>,
    topic: Option<ContextRate>,
    also: Option<ContextRate>,
}

impl JaRates {
    fn slot(&mut self, context_name: &str) -> Option<&mut Option<ContextRate>> {
        match context_name {
            "bare" => Some(&mut self.bare),
            "topic" => Some(&mut self.topic),
            "also" => Some(&mut self.also),
            _ => None,
        }
    }

    fn get(&self, context: ParticleContext) -> Option<&ContextRate> {
        match context {
            ParticleContext::Bare => self.bare.as_ref(),
            ParticleContext::Topic => self.topic.as_ref(),
            ParticleContext::Also => self.also.as_ref(),
        }
    }
}

pub struct JaTimeERateTable {
    rates: HashMap<&'static str, JaRates>,
}

fn load_ja_table() -> Result<JaTimeERateTable, String> {
    let rows = data_table::load_rows(&TIME_E_RATE_JA)?;
    let mut rates: HashMap<&'static str, JaRates> =
        HashMap::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let rate = row
            .cell(JA_RATE_COLUMN)
            .parse::<f32>()
            .map_err(|_| row.cell_error(JA_RATE_COLUMN, "ratio is not a number"))?;
        let count = row
            .cell(JA_COUNT_COLUMN)
            .parse::<u32>()
            .map_err(|_| row.cell_error(JA_COUNT_COLUMN, "sample count is not an integer"))?;
        let slot = rates
            .entry(row.cell(JA_LEMMA_COLUMN))
            .or_default()
            .slot(row.cell(JA_CONTEXT_COLUMN))
            .ok_or_else(|| row.cell_error(JA_CONTEXT_COLUMN, "context is not bare·topic·also"))?;
        *slot = Some(ContextRate { rate, count });
    }
    Ok(JaTimeERateTable { rates })
}

pub static JA_TABLE: DataTable<JaTimeERateTable> = DataTable::new(load_ja_table);

fn rate_by_ja(ja_lemma: &str, context: ParticleContext) -> Option<&'static ContextRate> {
    let found = JA_TABLE.get().rates.get(ja_lemma)?.get(context)?;
    (found.count >= MIN_JA_COUNT).then_some(found)
}

pub fn takes_e_by_ja(ja_lemma: &str, context: ParticleContext) -> Option<bool> {
    let ContextRate { rate, count } = *rate_by_ja(ja_lemma, context)?;
    let left_to_korean_word = matches!(context, ParticleContext::Bare)
        && count < MIN_DECISIVE_JA_COUNT
        && (MIN_BARE_RATE..MIN_PARTICLE_RATE).contains(&rate);
    (!left_to_korean_word).then_some(rate >= MIN_PARTICLE_RATE)
}

pub fn always_takes_e_by_ja(ja_lemma: &str, context: ParticleContext) -> bool {
    rate_by_ja(ja_lemma, context).is_some_and(|found| found.rate >= MIN_FIXED_PARTICLE_RATE)
}
