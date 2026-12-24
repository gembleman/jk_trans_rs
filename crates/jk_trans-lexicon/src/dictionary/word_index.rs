use std::hash::BuildHasher;

use super::NO_WORD_ENTRY;
use crate::dictionary_baked::BakedLayer;
use crate::fast_hash::{HashMap, HashSet};

#[derive(Clone, Debug, Default)]
pub struct WordIndex {
    pub(super) arena: String,
    pub(super) keys: Vec<WordKey>,
    buckets: Vec<u32>,
}

#[derive(Clone, Copy, Debug)]
pub struct WordKey {
    pub hash: u32,
    pub offset: u32,
    pub length: u32,
    pub head: u32,
}

pub const NO_WORD_KEY: u32 = u32::MAX;
const INITIAL_WORD_BUCKETS: usize = 8;
const WORD_HASH_STATE: foldhash::quality::FixedState = foldhash::quality::FixedState::with_seed(0);

const WORD_FILTER_PREFIX_CHARACTERS: usize = 3;
const WORD_FILTER_CHARACTER_BITS: usize = 21;

#[derive(Default)]
struct WordFilterPrefix {
    packed: u64,
    characters: usize,
}

impl WordFilterPrefix {
    fn extend(&mut self, surface: &str) {
        for character in surface
            .chars()
            .take(WORD_FILTER_PREFIX_CHARACTERS - self.characters)
        {
            self.packed |=
                (u64::from(character) + 1) << (self.characters * WORD_FILTER_CHARACTER_BITS);
            self.characters += 1;
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct WordSpanFilter {
    pub(super) prefix_lengths: HashMap<u64, u64>,
    pub(super) long_key_starts: HashSet<char>,
}

impl WordSpanFilter {
    fn length_bit(bytes: usize) -> u64 {
        1 << bytes.min(u64::BITS as usize - 1)
    }

    pub(super) fn insert(&mut self, key: &str) {
        let mut prefix = WordFilterPrefix::default();
        prefix.extend(key);
        *self.prefix_lengths.entry(prefix.packed).or_default() |= Self::length_bit(key.len());
        let mut characters = key.chars();
        if let (Some(first), Some(_)) = (characters.next(), characters.next()) {
            self.long_key_starts.insert(first);
        }
    }

    fn lengths_under(&self, packed: u64, base: &BakedLayer) -> u64 {
        let overlay = self.prefix_lengths.get(&packed).copied().unwrap_or(0);
        base.word_prefix_lengths(packed) | overlay
    }

    pub(super) fn may_hold_key(&self, key: &str, base: &BakedLayer) -> bool {
        let mut prefix = WordFilterPrefix::default();
        prefix.extend(key);
        self.lengths_under(prefix.packed, base) & Self::length_bit(key.len()) != 0
    }

    pub(super) fn may_start_long_key(&self, start: &str, base: &BakedLayer) -> bool {
        let mut prefix = WordFilterPrefix::default();
        prefix.extend(start);
        match (prefix.characters, start.chars().next()) {
            (1, Some(first)) => {
                base.may_start_long_key(first) || self.long_key_starts.contains(&first)
            }
            (WORD_FILTER_PREFIX_CHARACTERS, _) => self.lengths_under(prefix.packed, base) != 0,
            _ => true,
        }
    }

    pub(super) fn span_candidates<'surface, I>(&self, surfaces: I, base: &BakedLayer) -> u32
    where
        I: IntoIterator<Item = &'surface str>,
    {
        let mut prefix = WordFilterPrefix::default();
        let mut bytes = 0;
        let mut allowed_lengths = 0;
        let mut candidates = 0;
        let mut queried_prefix = 0;
        let has_overlay = !self.prefix_lengths.is_empty();
        for (offset, surface) in surfaces.into_iter().enumerate() {
            bytes += surface.len();
            if prefix.characters < WORD_FILTER_PREFIX_CHARACTERS {
                prefix.extend(surface);
            }
            if offset == 0 {
                continue;
            }
            if prefix.packed != queried_prefix {
                queried_prefix = prefix.packed;
                allowed_lengths = base.word_prefix_lengths(prefix.packed);
                if has_overlay {
                    allowed_lengths |= self
                        .prefix_lengths
                        .get(&prefix.packed)
                        .copied()
                        .unwrap_or(0);
                }
                if prefix.characters == WORD_FILTER_PREFIX_CHARACTERS && allowed_lengths == 0 {
                    return candidates;
                }
            }
            if allowed_lengths & Self::length_bit(bytes) != 0 {
                candidates |= 1 << (offset + 1);
            }
        }
        candidates
    }
}

impl WordIndex {
    #[inline]
    pub fn hash(key: &str) -> u32 {
        WORD_HASH_STATE.hash_one(key) as u32
    }

    pub(super) fn reserve(&mut self, additional: usize) {
        self.keys.reserve(additional);
        let required = self.keys.len().saturating_add(additional);
        self.ensure_bucket_capacity(required);
    }

    fn required_buckets(key_count: usize) -> usize {
        key_count
            .saturating_mul(10)
            .saturating_add(6)
            .checked_div(7)
            .unwrap_or(usize::MAX)
            .max(INITIAL_WORD_BUCKETS)
    }

    fn bucket_capacity(key_count: usize) -> usize {
        Self::required_buckets(key_count)
            .checked_next_power_of_two()
            .expect("dictionary hash index is too large")
    }

    fn ensure_bucket_capacity(&mut self, key_count: usize) {
        if Self::required_buckets(key_count) <= self.buckets.len() {
            return;
        }
        self.buckets = self.build_buckets(Self::bucket_capacity(key_count));
    }

    pub fn baked_buckets(&self) -> Vec<u32> {
        self.build_buckets(Self::bucket_capacity(self.keys.len()))
    }

    fn build_buckets(&self, capacity: usize) -> Vec<u32> {
        debug_assert!(capacity.is_power_of_two());
        let mut buckets = vec![NO_WORD_KEY; capacity];
        let mask = capacity - 1;
        for (index, key) in self.keys.iter().enumerate() {
            let index = u32::try_from(index).expect("dictionary contains too many words");
            let mut slot = key.hash as usize & mask;
            loop {
                if buckets[slot] == NO_WORD_KEY {
                    buckets[slot] = index;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
        buckets
    }

    #[inline]
    fn key_bytes(&self, key: &WordKey) -> &[u8] {
        let start = key.offset as usize;
        let end = start + key.length as usize;
        &self.arena.as_bytes()[start..end]
    }

    pub(super) fn find_hashed(&self, key: &str, hash: u32) -> Option<u32> {
        if self.buckets.is_empty() {
            return None;
        }
        let mask = self.buckets.len() - 1;
        let mut slot = hash as usize & mask;
        loop {
            let index = self.buckets[slot];
            if index == NO_WORD_KEY {
                return None;
            }
            let candidate = &self.keys[index as usize];
            if candidate.hash == hash
                && candidate.length as usize == key.len()
                && self.key_bytes(candidate) == key.as_bytes()
            {
                return Some(index);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub(super) fn get_or_insert(&mut self, key: &str) -> u32 {
        let hash = Self::hash(key);
        if let Some(index) = self.find_hashed(key, hash) {
            return index;
        }

        self.ensure_bucket_capacity(self.keys.len().saturating_add(1));
        let index = u32::try_from(self.keys.len()).expect("dictionary contains too many words");
        let offset = u32::try_from(self.arena.len()).expect("dictionary key arena is too large");
        let length = u32::try_from(key.len()).expect("dictionary key is too long");
        self.arena.push_str(key);
        self.keys.push(WordKey {
            hash,
            offset,
            length,
            head: NO_WORD_ENTRY,
        });

        let mask = self.buckets.len() - 1;
        let mut slot = hash as usize & mask;
        loop {
            if self.buckets[slot] == NO_WORD_KEY {
                self.buckets[slot] = index;
                break;
            }
            slot = (slot + 1) & mask;
        }
        index
    }

    #[inline]
    pub(super) fn head(&self, index: u32) -> u32 {
        self.keys[index as usize].head
    }

    #[inline]
    pub(super) fn set_head(&mut self, index: u32, head: u32) {
        self.keys[index as usize].head = head;
    }

    pub(super) fn key_strs(&self) -> impl Iterator<Item = &str> {
        self.keys.iter().map(|key| std::str::from_utf8(self.key_bytes(key)).unwrap_or(""))
    }

    pub(super) fn shrink_to_fit(&mut self) {
        self.arena.shrink_to_fit();
        self.keys.shrink_to_fit();
        self.buckets.shrink_to_fit();
    }
}
