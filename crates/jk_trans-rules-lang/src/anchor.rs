use jk_trans_text::data_source::{file, selected_table_text};

use crate::rewrite_ir::AnchorField;
use crate::rewrite_syntax::{Col, Cond, Key, Kind, PatMode, Quant, Slot};
use crate::syntax::SyntaxError;

pub enum RuleAnchor<'a, K> {
    Scan,
    Indexed { key: K, slot: usize, values: Vec<&'a str> },
}

impl<K> RuleAnchor<'_, K> {
    pub fn slot(&self) -> usize {
        match self {
            Self::Scan => 0,
            Self::Indexed { slot, .. } => *slot,
        }
    }
}

pub struct AnchorCandidate<'a, K> {
    pub key: K,
    pub slot: usize,
    pub values: Vec<&'a str>,
    pub function_pos: bool,
}

pub fn is_function_pos(pos: &str) -> bool {
    pos.starts_with("助詞") || pos.starts_with("助動詞") || pos.starts_with("補助記号") || pos.starts_with("記号") || pos.starts_with("接尾辞")
}

fn is_single_kana(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some('\u{3041}'..='\u{30FF}'), None))
}

pub trait AnchorKey {
    fn is_lemma(&self) -> bool;
}

impl AnchorKey for Col {
    fn is_lemma(&self) -> bool {
        *self == Col::Lemma
    }
}

impl AnchorKey for AnchorField {
    fn is_lemma(&self) -> bool {
        *self == AnchorField::Lemma
    }
}

const LEMMA_KEY: &str = "l";
const SURFACE_KEY: &str = "s";
const FREQUENCY_COLUMNS: [&str; 3] = ["key", "value", "count"];

type FrequencyKey = (bool, &'static str);
type FrequencyTable = std::collections::HashMap<FrequencyKey, u64>;

fn frequency_cell_error(row: usize, cells: &[&str], index: usize, detail: &str) -> SyntaxError {
    let before: usize = cells.iter().take(index).map(|cell| cell.len() + 1).sum();
    let len = cells.get(index).map_or(0, |cell| cell.len());
    let message = format!("column {}: {detail}", FREQUENCY_COLUMNS[index.min(FREQUENCY_COLUMNS.len() - 1)]);
    SyntaxError::new(file::ANCHOR_FREQ, row, (before, len), message)
}

fn parse_frequency_row(row: usize, line: &'static str) -> Result<(FrequencyKey, u64), SyntaxError> {
    let cells: Vec<&'static str> = line.split('\t').collect();
    let &[key, value, count] = cells.as_slice() else {
        let message = format!("there must be 3 tab-separated columns (got {})", cells.len());
        return Err(SyntaxError::new(file::ANCHOR_FREQ, row, (0, line.len()), message));
    };
    let lemma = match key {
        LEMMA_KEY => true,
        SURFACE_KEY => false,
        _ => {
            let detail = format!("`{key}` is neither `{LEMMA_KEY}` nor `{SURFACE_KEY}`");
            return Err(frequency_cell_error(row, &cells, 0, &detail));
        }
    };
    if value.is_empty() {
        return Err(frequency_cell_error(row, &cells, 1, "empty cell"));
    }
    let count = count
        .parse::<u64>()
        .map_err(|error| frequency_cell_error(row, &cells, 2, &format!("`{count}`: {error}")))?;
    Ok(((lemma, value), count))
}

fn parse_frequency_table(text: &'static str) -> Result<FrequencyTable, SyntaxError> {
    let mut rows = text.lines().zip(1..);
    let Some((header, header_row)) = rows.next() else {
        return Err(SyntaxError::new(file::ANCHOR_FREQ, 1, (0, 0), "empty file"));
    };
    if !header.split('\t').eq(FREQUENCY_COLUMNS) {
        let message = format!("the header line must be {}", FREQUENCY_COLUMNS.join(", "));
        return Err(SyntaxError::new(file::ANCHOR_FREQ, header_row, (0, header.len()), message));
    }
    rows.map(|(line, row)| parse_frequency_row(row, line)).collect()
}

fn frequency_table() -> &'static Result<FrequencyTable, SyntaxError> {
    static TABLE: std::sync::OnceLock<Result<FrequencyTable, SyntaxError>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| parse_frequency_table(selected_table_text(file::ANCHOR_FREQ)))
}

pub(crate) fn check_frequency_table() -> Result<(), SyntaxError> {
    frequency_table().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn anchor_frequency(lemma: bool, value: &str) -> u64 {
    let table = frequency_table().as_ref().ok();
    table.and_then(|table| table.get(&(lemma, value)).copied()).unwrap_or(0)
}

impl<K: AnchorKey> AnchorCandidate<'_, K> {
    fn is_common(&self) -> bool {
        self.function_pos || self.values.iter().all(|value| is_single_kana(value))
    }

    fn frequency(&self) -> u64 {
        self.values.iter().map(|value| anchor_frequency(self.key.is_lemma(), value)).sum()
    }

    fn selectivity(&self) -> (u64, bool, usize, std::cmp::Reverse<usize>, usize) {
        let shortest = self.values.iter().map(|value| value.chars().count()).min().unwrap_or(0);
        (self.frequency(), self.is_common(), self.values.len(), std::cmp::Reverse(shortest), self.slot)
    }
}

pub fn most_selective_anchor<K: AnchorKey>(candidates: Vec<AnchorCandidate<'_, K>>) -> Option<AnchorCandidate<'_, K>> {
    candidates.into_iter().min_by_key(AnchorCandidate::selectivity)
}

fn is_function_pos_slot(slot: &Slot) -> bool {
    let function_pos_cond = |cond: &Cond| match &cond.kind {
        Kind::Field(Key::Text(Col::Pos), pats) => !cond.neg && pats.iter().all(|pat| is_function_pos(pat.text)),
        _ => false,
    };
    !slot.alts.is_empty() && slot.alts.iter().all(|alt| alt.iter().any(function_pos_cond))
}

pub fn derive_anchor<'a>(slots: &[Slot<'a>]) -> Option<RuleAnchor<'a, Col>> {
    let candidates = slots
        .iter()
        .take_while(|slot| slot.quant == Quant::One)
        .enumerate()
        .filter_map(|(slot, found)| {
            let (key, values) = slot_anchor(found)?;
            Some(AnchorCandidate { key, slot, values, function_pos: is_function_pos_slot(found) })
        })
        .collect::<Vec<_>>();
    most_selective_anchor(candidates).map(|found| RuleAnchor::Indexed { key: found.key, slot: found.slot, values: found.values })
}

pub fn slot_anchor<'a>(slot: &Slot<'a>) -> Option<(Col, Vec<&'a str>)> {
    [Col::Surface, Col::Lemma].into_iter().find_map(|key| slot_key_values(slot, key).map(|values| (key, values)))
}

fn slot_key_values<'a>(slot: &Slot<'a>, key: Col) -> Option<Vec<&'a str>> {
    if slot.alts.is_empty() {
        return None;
    }
    let mut values: Vec<&'a str> = Vec::new();
    for alt in &slot.alts {
        let pats = alt
            .iter()
            .filter_map(|cond| match &cond.kind {
                Kind::Field(field, pats) if !cond.neg && *field == Key::Text(key) && pats.iter().all(|pat| pat.mode == PatMode::Equal) => Some(pats),
                _ => None,
            })
            .min_by_key(|pats| pats.len())?;
        for pat in pats {
            if !values.contains(&pat.text) {
                values.push(pat.text);
            }
        }
    }
    Some(values)
}
