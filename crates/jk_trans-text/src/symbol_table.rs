use fnv::FnvHasher;
use std::hash::Hasher;

const HIGH_HALF_SHIFT: u32 = 32;
const LOAD_FACTOR_INVERSE: usize = 2;

pub const VACANT_SLOT: u32 = 0;
pub const TAG_SEPARATOR: char = '_';
pub const GLOSS_SEPARATOR: char = '-';

pub fn untagged_of(text: &str) -> &str {
    match text.find(TAG_SEPARATOR) {
        Some(index) if index > 0 => &text[..index],
        _ => text,
    }
}

const HANGUL_RANGES: [std::ops::RangeInclusive<char>; 3] = ['가'..='힣', 'ᄀ'..='ᇿ', 'ㄱ'..='ㆎ'];

pub fn sense_tag_base(text: &str) -> Option<&str> {
    let base = untagged_of(text);
    let tag = text[base.len()..].strip_prefix(TAG_SEPARATOR)?;
    let first = tag.chars().next()?;
    HANGUL_RANGES.iter().any(|range| range.contains(&first)).then_some(base)
}

pub fn hash_text(text: &str) -> u64 {
    let mut hasher = FnvHasher::default();
    hasher.write(text.as_bytes());
    hasher.finish()
}

fn first_slot(text: &str, mask: usize) -> usize {
    let hash = hash_text(text);
    ((hash ^ (hash >> HIGH_HALF_SHIFT)) as usize) & mask
}

fn next_slot(slot: usize, mask: usize) -> usize {
    (slot + 1) & mask
}

fn slot_count(symbol_count: usize) -> usize {
    (symbol_count * LOAD_FACTOR_INVERSE).next_power_of_two()
}

pub fn build_slots(texts: &[&str]) -> Vec<u32> {
    let mut slots = vec![VACANT_SLOT; slot_count(texts.len())];
    let mask = slots.len() - 1;
    for (index, text) in texts.iter().enumerate() {
        let mut slot = first_slot(text, mask);
        while slots[slot] != VACANT_SLOT {
            slot = next_slot(slot, mask);
        }
        slots[slot] = u32::try_from(index + 1).expect("symbol count fits in u32");
    }
    slots
}

pub fn find(texts: &[&str], slots: &[u32], text: &str) -> Option<usize> {
    let mask = slots.len() - 1;
    let mut slot = first_slot(text, mask);
    loop {
        match slots[slot] {
            VACANT_SLOT => return None,
            stored if texts[stored as usize - 1] == text => return Some(stored as usize - 1),
            _ => slot = next_slot(slot, mask),
        }
    }
}
