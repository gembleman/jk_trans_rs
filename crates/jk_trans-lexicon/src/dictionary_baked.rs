#![allow(dead_code)]

use crate::conjugate::{ConjOverride, PredKind};
use crate::dictionary::{
    CompactEntry, NO_WORD_ENTRY, NO_WORD_KEY, PhraseNode, RowFlags, WordEntry, WordIndex, WordKey,
};
use crate::gloss_shape::GlossShape;
use crate::ko_gloss::KoGloss;

const BAKED_MAGIC: &[u8; 4] = b"GLDB";
pub const BAKED_VERSION: u32 = 24;

pub const SECTION_COUNT: usize = 13;
pub const KEY_ARENA: usize = 0;
pub const KEYS: usize = 1;
pub const BUCKETS: usize = 2;
pub const WORD_ENTRIES: usize = 3;
pub const KOREAN_ARENA: usize = 4;
pub const TRIE_STARTS: usize = 5;
pub const TRIE_EDGES: usize = 6;
pub const TRIE_TERMINALS: usize = 7;
pub const PHRASE_ENTRIES: usize = 8;
pub const SMALL_TABLES: usize = 9;
pub const WORD_PREFIX_LENGTHS: usize = 10;
pub const TRIE_ROOT: usize = 11;
pub const LONG_KEY_STARTS: usize = 12;

const ROOT_TABLE_FIRST: u32 = 0x3000;
const ROOT_TABLE_SPAN: u32 = 0x7000;
const START_BITMAP_BYTES: usize = 0x10000 / u8::BITS as usize;

const HEADER_BYTES: usize = BAKED_MAGIC.len() + 4 + SECTION_COUNT * 4;
const WORD_BYTES: usize = 4;
const KEY_FIELDS: usize = 4;
const KEY_HASH: usize = 0;
const KEY_OFFSET: usize = 1;
const KEY_LENGTH: usize = 2;
const KEY_HEAD: usize = 3;
const BUCKET_FIELDS: usize = 1;
const BUCKET_BYTES: usize = BUCKET_FIELDS * WORD_BYTES;
const KEY_BYTES: usize = KEY_FIELDS * WORD_BYTES;
const WORD_PREFIX_FIELDS: usize = 4;
const WORD_PREFIX_MIN_BUCKETS: usize = 8;
const WORD_PREFIX_HASH_MULTIPLIER: u64 = 0x9e3779b97f4a7c15;
const ENTRY_FIELDS: usize = 6;
const WORD_ENTRY_FIELDS: usize = ENTRY_FIELDS + 2;
const WORD_ENTRY_NEXT: usize = ENTRY_FIELDS;
const WORD_ENTRY_PREFIX: usize = ENTRY_FIELDS + 1;
const EDGE_FIELDS: usize = 2;
const NO_TERMINAL: u32 = u32::MAX;
const CORRUPT: &str = "baked dictionary section is valid";

const FLAGS_CONJ_SHIFT: u32 = 3;
const FLAGS_ROW_SHIFT: u32 = 6;

#[inline]
fn field(bytes: &[u8], index: usize) -> u32 {
    u32::from_le_bytes(bytes.as_chunks::<WORD_BYTES>().0[index])
}

#[inline]
fn field_u64(bytes: &[u8], index: usize) -> u64 {
    let from_index = &bytes[index * WORD_BYTES..];
    u64::from_le_bytes(*from_index.first_chunk().expect(CORRUPT))
}

#[inline]
fn word_prefix_slot(prefix: u64, shift: u32) -> usize {
    (prefix.wrapping_mul(WORD_PREFIX_HASH_MULTIPLIER) >> shift) as usize
}

fn push(bytes: &mut Vec<u8>, value: u32) {
    bytes.extend_from_slice(&value.to_le_bytes());
}

fn count_u32(value: usize) -> u32 {
    u32::try_from(value).expect("baked dictionary section is too large")
}

fn kind_code(kind: Option<PredKind>) -> u32 {
    match kind {
        None => 0,
        Some(PredKind::Action) => 1,
        Some(PredKind::Descriptive) => 2,
        Some(PredKind::Existence) => 3,
        Some(PredKind::Copula) => 4,
    }
}

fn kind_from_code(code: u32) -> Option<Option<PredKind>> {
    Some(match code {
        0 => None,
        1 => Some(PredKind::Action),
        2 => Some(PredKind::Descriptive),
        3 => Some(PredKind::Existence),
        4 => Some(PredKind::Copula),
        _ => return None,
    })
}

fn conj_code(conj: ConjOverride) -> u32 {
    match conj {
        ConjOverride::Auto => 0,
        ConjOverride::Regular => 1,
        ConjOverride::Reo => 2,
        ConjOverride::FinishedStem => 3,
        ConjOverride::FinishedNegatedCopula => 4,
        ConjOverride::Reu => 5,
    }
}

fn conj_from_code(code: u32) -> Option<ConjOverride> {
    Some(match code {
        0 => ConjOverride::Auto,
        1 => ConjOverride::Regular,
        2 => ConjOverride::Reo,
        3 => ConjOverride::FinishedStem,
        4 => ConjOverride::FinishedNegatedCopula,
        5 => ConjOverride::Reu,
        _ => return None,
    })
}

fn push_entry(bytes: &mut Vec<u8>, entry: &CompactEntry) {
    push(bytes, entry.korean_offset);
    push(bytes, entry.korean_length);
    push(
        bytes,
        kind_code(entry.kind)
            | conj_code(entry.conj) << FLAGS_CONJ_SHIFT
            | u32::from(entry.flags.bits()) << FLAGS_ROW_SHIFT,
    );
    push(bytes, entry.order);
    push(bytes, entry.shape.bits());
    push(bytes, entry.ko.bits());
}

fn read_entry(bytes: &[u8], first: usize) -> CompactEntry {
    let flags = field(bytes, first + 2);
    CompactEntry {
        korean_offset: field(bytes, first),
        korean_length: field(bytes, first + 1),
        kind: kind_from_code(flags & 0b111).expect(CORRUPT),
        conj: conj_from_code(flags >> FLAGS_CONJ_SHIFT & 0b111).expect(CORRUPT),
        flags: RowFlags::from_bits(flags >> FLAGS_ROW_SHIFT).expect(CORRUPT),
        order: field(bytes, first + 3),
        shape: GlossShape::from_bits(field(bytes, first + 4)).expect(CORRUPT),
        ko: KoGloss::from_bits(field(bytes, first + 5)).expect(CORRUPT),
    }
}

pub fn assemble(parts: &[Vec<u8>; SECTION_COUNT]) -> Vec<u8> {
    let total = HEADER_BYTES + parts.iter().map(Vec::len).sum::<usize>();
    let mut bytes = Vec::with_capacity(total);
    bytes.extend_from_slice(BAKED_MAGIC);
    push(&mut bytes, BAKED_VERSION);
    for part in parts {
        push(&mut bytes, count_u32(part.len()));
    }
    for part in parts {
        bytes.extend_from_slice(part);
    }
    bytes
}

pub fn split(data: &'static [u8]) -> Option<[&'static [u8]; SECTION_COUNT]> {
    let header = data.get(..HEADER_BYTES)?;
    if &header[..BAKED_MAGIC.len()] != BAKED_MAGIC || field(header, 1) != BAKED_VERSION {
        return None;
    }
    let mut rest = &data[HEADER_BYTES..];
    let mut parts = [&data[..0]; SECTION_COUNT];
    for (index, part) in parts.iter_mut().enumerate() {
        let length = field(header, 2 + index) as usize;
        let (head, tail) = rest.split_at_checked(length)?;
        *part = head;
        rest = tail;
    }
    rest.is_empty().then_some(parts)
}

pub fn encode_keys(keys: &[WordKey]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(keys.len() * KEY_FIELDS * WORD_BYTES);
    for key in keys {
        push(&mut bytes, key.hash);
        push(&mut bytes, key.offset);
        push(&mut bytes, key.length);
        push(&mut bytes, key.head);
    }
    bytes
}

pub fn encode_buckets(buckets: &[u32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(buckets.len() * BUCKET_FIELDS * WORD_BYTES);
    for &bucket in buckets {
        push(&mut bytes, bucket);
    }
    bytes
}

pub fn encode_word_prefix_lengths(
    prefix_lengths: impl Iterator<Item = (u64, u64)>,
) -> Vec<u8> {
    let mut entries: Vec<_> = prefix_lengths.collect();
    if entries.is_empty() {
        return Vec::new();
    }
    entries.sort_unstable_by_key(|&(prefix, _)| prefix);
    let bucket_count = entries
        .len()
        .checked_mul(10)
        .expect("word prefix table is too large")
        .div_ceil(7)
        .max(WORD_PREFIX_MIN_BUCKETS)
        .checked_next_power_of_two()
        .expect("word prefix table is too large");
    let record_bytes = WORD_PREFIX_FIELDS * WORD_BYTES;
    let byte_length = bucket_count
        .checked_mul(record_bytes)
        .expect("word prefix table is too large");
    let mut bytes = vec![0; byte_length];
    let mask = bucket_count - 1;
    let shift = u64::BITS - bucket_count.trailing_zeros();
    for (prefix, lengths) in entries {
        assert_ne!(prefix, 0, "word prefix must not be empty");
        let mut slot = word_prefix_slot(prefix, shift);
        loop {
            let first = slot * WORD_PREFIX_FIELDS;
            let stored = field_u64(&bytes, first);
            if stored == 0 || stored == prefix {
                let lengths = field_u64(&bytes, first + 2) | lengths;
                let start = slot * record_bytes;
                bytes[start..start + 8].copy_from_slice(&prefix.to_le_bytes());
                bytes[start + 8..start + record_bytes].copy_from_slice(&lengths.to_le_bytes());
                break;
            }
            slot = (slot + 1) & mask;
        }
    }
    bytes
}

pub fn encode_trie_root(nodes: &[PhraseNode]) -> Vec<u8> {
    let Some(root) = nodes.first() else { return Vec::new() };
    let mut bytes = vec![0; ROOT_TABLE_SPAN as usize * WORD_BYTES];
    for &(character, child) in &root.edges {
        let slot = u32::from(character).wrapping_sub(ROOT_TABLE_FIRST);
        if slot < ROOT_TABLE_SPAN {
            let start = slot as usize * WORD_BYTES;
            bytes[start..start + WORD_BYTES].copy_from_slice(&child.to_le_bytes());
        }
    }
    bytes
}

pub fn encode_long_key_starts(starts: impl Iterator<Item = char>) -> Vec<u8> {
    let mut bytes = vec![0; START_BITMAP_BYTES];
    for first in starts {
        let code = u32::from(first) as usize;
        if let Some(bits) = bytes.get_mut(code / u8::BITS as usize) {
            *bits |= 1 << (code % u8::BITS as usize);
        }
    }
    bytes
}

pub fn encode_word_entries(entries: &[WordEntry]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(entries.len() * WORD_ENTRY_FIELDS * WORD_BYTES);
    for word_entry in entries {
        push_entry(&mut bytes, &word_entry.entry);
        push(&mut bytes, word_entry.next);
        push(&mut bytes, word_entry.prefix);
    }
    bytes
}

pub struct EncodedTrie {
    pub starts: Vec<u8>,
    pub edges: Vec<u8>,
    pub terminals: Vec<u8>,
    pub entries: Vec<u8>,
}

pub fn encode_trie(nodes: &[PhraseNode]) -> EncodedTrie {
    let mut trie = EncodedTrie {
        starts: Vec::new(),
        edges: Vec::new(),
        terminals: Vec::new(),
        entries: Vec::new(),
    };
    let mut edge_total = 0_usize;
    let mut entry_total = 0_u32;
    for node in nodes {
        push(&mut trie.starts, count_u32(edge_total));
        edge_total += node.edges.len();
        for (character, child) in &node.edges {
            push(&mut trie.edges, u32::from(*character));
            push(&mut trie.edges, *child);
        }
        match &node.terminal {
            Some(entry) => {
                push(&mut trie.terminals, entry_total);
                push_entry(&mut trie.entries, entry);
                entry_total += 1;
            }
            None => push(&mut trie.terminals, NO_TERMINAL),
        }
    }
    if !nodes.is_empty() {
        push(&mut trie.starts, count_u32(edge_total));
    }
    trie
}

pub struct BakedWordEntry {
    pub entry: CompactEntry,
    pub next: u32,
    pub prefix: u32,
}

#[derive(Clone, Copy, Default)]
pub struct BakedLayer {
    key_arena: &'static str,
    keys: &'static [u8],
    buckets: &'static [u8],
    word_prefix_lengths: &'static [u8],
    word_prefix_mask: usize,
    word_prefix_shift: u32,
    word_entries: &'static [u8],
    korean: &'static str,
    trie_starts: &'static [u8],
    trie_edges: &'static [u8],
    trie_terminals: &'static [u8],
    phrase_entries: &'static [u8],
    trie_root: &'static [u8],
    long_key_starts: &'static [u8],
}

impl std::fmt::Debug for BakedLayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("BakedLayer")
            .field("keys", &self.key_count())
            .field("word_entries", &self.word_entry_count())
            .field("phrase_entries", &self.phrase_entry_count())
            .finish()
    }
}

impl BakedLayer {
    pub fn parse(parts: &[&'static [u8]; SECTION_COUNT]) -> Option<Self> {
        let mut layer = Self {
            key_arena: simdutf8::basic::from_utf8(parts[KEY_ARENA]).ok()?,
            keys: parts[KEYS],
            buckets: parts[BUCKETS],
            word_prefix_lengths: parts[WORD_PREFIX_LENGTHS],
            word_prefix_mask: 0,
            word_prefix_shift: 0,
            word_entries: parts[WORD_ENTRIES],
            korean: simdutf8::basic::from_utf8(parts[KOREAN_ARENA]).ok()?,
            trie_starts: parts[TRIE_STARTS],
            trie_edges: parts[TRIE_EDGES],
            trie_terminals: parts[TRIE_TERMINALS],
            phrase_entries: parts[PHRASE_ENTRIES],
            trie_root: parts[TRIE_ROOT],
            long_key_starts: parts[LONG_KEY_STARTS],
        };
        let records = [
            (layer.keys.len(), KEY_FIELDS),
            (layer.word_entries.len(), WORD_ENTRY_FIELDS),
            (layer.trie_edges.len(), EDGE_FIELDS),
            (layer.phrase_entries.len(), ENTRY_FIELDS),
            (layer.buckets.len(), BUCKET_FIELDS),
            (layer.word_prefix_lengths.len(), WORD_PREFIX_FIELDS),
            (layer.trie_terminals.len(), 1),
            (layer.trie_starts.len(), 1),
        ];
        if records.iter().any(|&(length, fields)| length % (fields * WORD_BYTES) != 0) {
            return None;
        }
        let bucket_count = layer.buckets.len() / (BUCKET_FIELDS * WORD_BYTES);
        let nodes = layer.trie_terminals.len() / WORD_BYTES;
        let expected_starts = if nodes == 0 { 0 } else { nodes + 1 };
        let starts_valid = layer.trie_starts.len() / WORD_BYTES == expected_starts;
        let buckets_valid = bucket_count == 0 || bucket_count.is_power_of_two();
        let prefix_bucket_count = layer.word_prefix_lengths.len() / (WORD_PREFIX_FIELDS * WORD_BYTES);
        let prefix_buckets_valid = prefix_bucket_count == 0
            || (prefix_bucket_count >= WORD_PREFIX_MIN_BUCKETS
                && prefix_bucket_count.is_power_of_two());
        let root_bytes = ROOT_TABLE_SPAN as usize * WORD_BYTES;
        let root_valid = layer.trie_root.is_empty() || layer.trie_root.len() == root_bytes;
        let bitmap_valid = matches!(layer.long_key_starts.len(), 0 | START_BITMAP_BYTES);
        if !root_valid || !bitmap_valid {
            return None;
        }
        if !starts_valid || !buckets_valid || !prefix_buckets_valid {
            return None;
        }
        if prefix_bucket_count != 0 {
            layer.word_prefix_mask = prefix_bucket_count - 1;
            layer.word_prefix_shift = u64::BITS - prefix_bucket_count.trailing_zeros();
        }
        Some(layer)
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.trie_terminals.is_empty()
    }

    pub fn key_count(&self) -> usize {
        self.keys.len() / (KEY_FIELDS * WORD_BYTES)
    }

    pub fn word_entry_count(&self) -> usize {
        self.word_entries.len() / (WORD_ENTRY_FIELDS * WORD_BYTES)
    }

    pub fn phrase_entry_count(&self) -> usize {
        self.phrase_entries.len() / (ENTRY_FIELDS * WORD_BYTES)
    }

    #[inline]
    fn key_field(&self, index: u32, which: usize) -> u32 {
        field(self.keys, index as usize * KEY_FIELDS + which)
    }

    pub fn key_str(&self, index: u32) -> &'static str {
        let start = self.key_field(index, KEY_OFFSET) as usize;
        let end = start + self.key_field(index, KEY_LENGTH) as usize;
        &self.key_arena[start..end]
    }

    pub fn key_strs(&self) -> impl Iterator<Item = &str> + '_ {
        (0..count_u32(self.key_count())).map(|index| self.key_str(index))
    }

    pub fn find_key(&self, key: &str, hash: u32) -> Option<u32> {
        let buckets = self.buckets.as_chunks::<BUCKET_BYTES>().0;
        if buckets.is_empty() {
            return None;
        }
        let keys = self.keys.as_chunks::<KEY_BYTES>().0;
        let mask = buckets.len() - 1;
        let mut slot = hash as usize & mask;
        loop {
            let index = u32::from_le_bytes(buckets[slot]);
            if index == NO_WORD_KEY {
                return None;
            }
            let row = &keys[index as usize];
            if field(row, KEY_HASH) == hash
                && field(row, KEY_LENGTH) as usize == key.len()
                && self.key_str(index) == key
            {
                return Some(index);
            }
            slot = (slot + 1) & mask;
        }
    }

    pub fn word_prefix_lengths(&self, prefix: u64) -> u64 {
        if self.word_prefix_lengths.is_empty() {
            return 0;
        }
        let mut slot = word_prefix_slot(prefix, self.word_prefix_shift);
        loop {
            let first = slot * WORD_PREFIX_FIELDS;
            let stored = field_u64(self.word_prefix_lengths, first);
            if stored == 0 {
                return 0;
            }
            if stored == prefix {
                return field_u64(self.word_prefix_lengths, first + 2);
            }
            slot = (slot + 1) & self.word_prefix_mask;
        }
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.find_key(key, WordIndex::hash(key)).is_some()
    }

    pub fn word_entry(&self, index: u32) -> BakedWordEntry {
        let first = index as usize * WORD_ENTRY_FIELDS;
        BakedWordEntry {
            entry: read_entry(self.word_entries, first),
            next: field(self.word_entries, first + WORD_ENTRY_NEXT),
            prefix: field(self.word_entries, first + WORD_ENTRY_PREFIX),
        }
    }

    pub fn chain(&self, key: &str, hash: u32) -> impl Iterator<Item = BakedWordEntry> + '_ {
        let head = self
            .find_key(key, hash)
            .map(|index| self.key_field(index, KEY_HEAD))
            .filter(|&head| head != NO_WORD_ENTRY);
        std::iter::successors(head.map(|head| self.word_entry(head)), |previous| {
            (previous.next != NO_WORD_ENTRY).then(|| self.word_entry(previous.next))
        })
    }

    pub fn korean(&self, entry: &CompactEntry) -> &'static str {
        let start = entry.korean_offset as usize;
        &self.korean[start..start + entry.korean_length as usize]
    }

    pub fn word_glosses(&self) -> impl Iterator<Item = (u32, &str)> + '_ {
        (0..count_u32(self.word_entry_count())).map(|index| {
            let found = self.word_entry(index);
            (found.prefix, self.korean(&found.entry))
        })
    }

    pub fn phrase_glosses(&self) -> impl Iterator<Item = &str> + '_ {
        (0..self.phrase_entry_count())
            .map(|slot| self.korean(&read_entry(self.phrase_entries, slot * ENTRY_FIELDS)))
    }

    pub fn korean_glosses(&self) -> impl Iterator<Item = &str> + '_ {
        let words = self.word_glosses().map(|(_, gloss)| gloss);
        words.chain(self.phrase_glosses())
    }

    pub fn root(&self) -> Option<u32> {
        (!self.trie_terminals.is_empty()).then_some(0)
    }

    pub fn may_start_long_key(&self, first: char) -> bool {
        let code = u32::from(first) as usize;
        match self.long_key_starts.get(code / u8::BITS as usize) {
            Some(bits) => bits & (1 << (code % u8::BITS as usize)) != 0,
            None => !self.keys.is_empty(),
        }
    }

    pub fn child(&self, node: u32, character: char) -> Option<u32> {
        let target = u32::from(character);
        let slot = target.wrapping_sub(ROOT_TABLE_FIRST);
        if node == 0 && slot < ROOT_TABLE_SPAN && !self.trie_root.is_empty() {
            let child = field(self.trie_root, slot as usize);
            return (child != 0).then_some(child);
        }
        let mut low = field(self.trie_starts, node as usize) as usize;
        let mut high = field(self.trie_starts, node as usize + 1) as usize;
        while low < high {
            let middle = low + (high - low) / 2;
            let edge = field(self.trie_edges, middle * EDGE_FIELDS);
            match edge.cmp(&target) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => {
                    return Some(field(self.trie_edges, middle * EDGE_FIELDS + 1));
                }
            }
        }
        None
    }

    pub fn terminal(&self, node: u32) -> Option<CompactEntry> {
        let slot = field(self.trie_terminals, node as usize);
        (slot != NO_TERMINAL).then(|| read_entry(self.phrase_entries, slot as usize * ENTRY_FIELDS))
    }

    pub fn word_rows(&self) -> impl Iterator<Item = (&str, BakedWordEntry)> + '_ {
        self.key_strs()
            .flat_map(|key| self.chain(key, WordIndex::hash(key)).map(move |found| (key, found)))
    }

    pub fn for_each_phrase(&self, visit: &mut impl FnMut(&str, CompactEntry)) {
        if let Some(root) = self.root() {
            self.visit_phrase_node(root, &mut String::new(), visit);
        }
    }

    fn visit_phrase_node(
        &self,
        node: u32,
        surface: &mut String,
        visit: &mut impl FnMut(&str, CompactEntry),
    ) {
        if let Some(entry) = self.terminal(node) {
            visit(surface, entry);
        }
        let first = field(self.trie_starts, node as usize) as usize;
        let last = field(self.trie_starts, node as usize + 1) as usize;
        for edge in first..last {
            let character = char::from_u32(field(self.trie_edges, edge * EDGE_FIELDS));
            let child = field(self.trie_edges, edge * EDGE_FIELDS + 1);
            if let Some(character) = character {
                surface.push(character);
                self.visit_phrase_node(child, surface, visit);
                surface.pop();
            }
        }
    }

    pub fn phrase(&self, surface: &str) -> Option<CompactEntry> {
        let mut node = self.root()?;
        for character in surface.chars() {
            node = self.child(node, character)?;
        }
        self.terminal(node)
    }
}
