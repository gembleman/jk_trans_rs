use std::hash::BuildHasher;
use crate::Token;
use crate::token::TokenText;
use crate::fast_hash::FixedState;

const SLOT_BITS: u32 = 12;
const SLOT_COUNT: usize = 1 << SLOT_BITS;
const PARTNER_BIT: usize = 1;
const SLOT_MASK: u64 = SLOT_COUNT as u64 - 1;

struct TokenKey {
    surface: TokenText,
    lemma: TokenText,
    shape: u64,
}

fn same_text(left: &TokenText, right: &TokenText) -> bool {
    if left.sym().is_none() { left.as_str() == right.as_str() } else { left.sym() == right.sym() }
}

fn text_code(text: &TokenText) -> u64 {
    if text.sym().is_none() { FixedState::default().hash_one(text.as_str()) } else { u64::from(text.sym().raw()) }
}

fn shape_of(token: &Token) -> u64 {
    let parts = [token.pos.dense_id(), token.conjugation_type.dense_id(), token.form.dense_id()];
    let marks = u64::from(token.mark.elongated) << 1 | u64::from(token.mark.long_mark);
    parts.iter().fold(marks, |shape, &part| shape << u16::BITS | u64::from(part))
}

impl TokenKey {
    fn of(token: &Token) -> Self {
        Self { surface: token.surface.clone(), lemma: token.lemma.text().clone(), shape: shape_of(token) }
    }

    fn matches(&self, token: &Token) -> bool {
        self.shape == shape_of(token)
            && same_text(&self.surface, &token.surface)
            && same_text(&self.lemma, token.lemma.text())
    }
}

pub struct TokenMemo<V> {
    slots: Box<[Option<(TokenKey, V)>]>,
}

impl<V: Clone> Default for TokenMemo<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V: Clone> TokenMemo<V> {
    pub fn new() -> Self {
        Self { slots: (0..SLOT_COUNT).map(|_| None).collect() }
    }

    pub fn slot_of(token: &Token) -> usize {
        let parts = (text_code(&token.surface), text_code(token.lemma.text()), shape_of(token));
        let hash = FixedState::default().hash_one(parts);
        (hash & SLOT_MASK) as usize
    }

    fn found_in(&self, slot: usize, token: &Token) -> Option<V> {
        match &self.slots[slot] {
            Some((key, value)) if key.matches(token) => Some(value.clone()),
            _ => None,
        }
    }

    pub fn lookup(&self, slot: usize, token: &Token) -> Option<V> {
        self.found_in(slot, token).or_else(|| self.found_in(slot ^ PARTNER_BIT, token))
    }

    pub fn store(&mut self, slot: usize, token: &Token, value: V) {
        self.slots.swap(slot, slot ^ PARTNER_BIT);
        self.slots[slot] = Some((TokenKey::of(token), value));
    }
}
