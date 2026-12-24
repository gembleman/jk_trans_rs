use std::sync::OnceLock;

use jk_trans_rules_ir::class_ir::{CLASS_WORDS, ClassTable};

use crate::fast_hash::HashMap;
use crate::lemma::{Lemma, TailKind};
use crate::rules_data::baked_rules_data;
use crate::symbol_table::sense_tag_base;
use crate::symbols::{SymbolId, compiled_symbol_text, symbol_of, symbol_text};
use crate::token::{Token, pos};
use crate::token_text::TokenText;
use crate::transfer::rules_loaded;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/classes.rs"));

const NO_ROW: u32 = u32::MAX;

pub(crate) struct ClassTables {
    rows: Vec<u32>,
    symbols: &'static [u32],
    bits: &'static [[u128; CLASS_WORDS]],
    sense_mask: [u128; CLASS_WORDS],
    longest_member_bytes: Vec<usize>,
    member_shapes: Vec<MemberShape>,
    sense_union: OnceLock<HashMap<u32, [u128; CLASS_WORDS]>>,
}

impl ClassTables {
    pub(crate) fn compiled() -> ClassTables {
        let data = baked_rules_data();
        ClassTables {
            rows: row_numbers(data.class_present),
            symbols: data.class_symbols,
            bits: data.class_bits,
            sense_mask: data.class_sense_mask,
            longest_member_bytes: longest_member_bytes(
                data.class_symbols,
                data.class_bits,
                compiled_symbol_text,
            ),
            member_shapes: member_shapes(data.class_symbols, data.class_bits, compiled_symbol_text),
            sense_union: OnceLock::new(),
        }
    }

    fn sense_union(&self) -> &HashMap<u32, [u128; CLASS_WORDS]> {
        self.sense_union.get_or_init(|| {
            let mut union: HashMap<u32, [u128; CLASS_WORDS]> = HashMap::default();
            for (raw, bits) in self.symbols.iter().zip(self.bits) {
                let Some(base) = sense_tag_base(symbol_text(SymbolId::from_raw(*raw))) else {
                    continue;
                };
                let base_id = symbol_of(base);
                if base_id.is_none() {
                    continue;
                }
                let row = union.entry(base_id.raw()).or_default();
                for (word, extra) in row.iter_mut().zip(bits) {
                    *word |= extra;
                }
            }
            union
        })
    }

    pub(crate) fn loaded(
        table: ClassTable,
        text_of: impl Fn(SymbolId) -> &'static str,
    ) -> ClassTables {
        let symbols: &'static [u32] = Box::leak(table.symbols.into_boxed_slice());
        let bits: &'static [[u128; CLASS_WORDS]] = Box::leak(table.bits.into_boxed_slice());
        ClassTables {
            rows: row_numbers(&table.present),
            symbols,
            bits,
            sense_mask: table.sense_mask,
            longest_member_bytes: longest_member_bytes(symbols, bits, &text_of),
            member_shapes: member_shapes(symbols, bits, text_of),
            sense_union: OnceLock::new(),
        }
    }
}

#[track_caller]
fn class_tables() -> &'static ClassTables {
    rules_loaded::class_tables()
}

impl SemClass {
    fn word(self) -> usize {
        self as usize / ClassSet::WORD_BITS
    }

    fn bit(self) -> u128 {
        1 << (self as usize % ClassSet::WORD_BITS)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClassSet([u128; CLASS_WORDS]);

impl ClassSet {
    const WORD_BITS: usize = 128;

    pub fn contains(self, class: SemClass) -> bool {
        self.0[class.word()] & class.bit() != 0
    }

    pub fn contains_any(self, classes: &[SemClass]) -> bool {
        classes.iter().any(|class| self.contains(*class))
    }

    fn without_sense_classes(self) -> ClassSet {
        let mut kept = self.0;
        for (word, sense) in kept.iter_mut().zip(class_tables().sense_mask) {
            *word &= !sense;
        }
        ClassSet(kept)
    }

    pub fn union(self, other: ClassSet) -> ClassSet {
        let mut merged = self.0;
        for (word, extra) in merged.iter_mut().zip(other.0) {
            *word |= extra;
        }
        ClassSet(merged)
    }
}

fn bits_of(word: &str) -> Option<ClassSet> {
    let id = symbol_of(word);
    if !id.is_none() {
        return bits_of_sym(id);
    }
    let inherited = bits_of_sym(symbol_of(sense_tag_base(word)?))?;
    Some(inherited.without_sense_classes())
}

#[derive(Clone, Copy)]
pub struct ClassRow(&'static [u128; CLASS_WORDS]);

impl ClassRow {
    pub fn has(self, class: SemClass) -> bool {
        self.0[class.word()] & class.bit() != 0
    }
}

pub fn row_of_sym(id: SymbolId) -> Option<ClassRow> {
    if id.is_none() {
        return None;
    }
    let tables = class_tables();
    let at = *tables.rows.get(id.raw() as usize)?;
    tables.bits.get(at as usize).map(ClassRow)
}

fn bits_of_sym(id: SymbolId) -> Option<ClassSet> {
    row_of_sym(id).map(|row| ClassSet(*row.0))
}

pub fn classes_of_sym(id: SymbolId) -> ClassSet {
    bits_of_sym(id).unwrap_or_default()
}

fn inherited_has_sym(id: SymbolId, class: SemClass) -> bool {
    row_of_sym(id).is_some_and(|row| {
        let sense = class_tables().sense_mask[class.word()];
        row.0[class.word()] & !sense & class.bit() != 0
    })
}

fn for_each_membership(
    symbols: &[u32],
    bits: &[[u128; CLASS_WORDS]],
    text_of: impl Fn(SymbolId) -> &'static str,
    mut visit: impl FnMut(usize, &'static str),
) {
    for (raw, row) in symbols.iter().zip(bits) {
        let member = text_of(SymbolId::from_raw(*raw));
        for (word_at, word) in row.iter().enumerate() {
            let mut rest = *word;
            while rest != 0 {
                visit(word_at * ClassSet::WORD_BITS + rest.trailing_zeros() as usize, member);
                rest &= rest - 1;
            }
        }
    }
}

fn longest_member_bytes(
    symbols: &[u32],
    bits: &[[u128; CLASS_WORDS]],
    text_of: impl Fn(SymbolId) -> &'static str,
) -> Vec<usize> {
    let mut longest = vec![0; CLASS_NAMES.len()];
    for_each_membership(symbols, bits, text_of, |class_at, member| {
        longest[class_at] = longest[class_at].max(member.len());
    });
    longest
}

#[derive(Clone, Copy, Default)]
struct MemberShape {
    lengths: u64,
    last_bytes: [u64; 4],
    first_chars: [u64; 8],
}

impl MemberShape {
    const LONG_LENGTH_BIT: usize = 63;
    const FIRST_CHAR_BITS: usize = 512;

    fn length_bit(word: &str) -> u64 {
        1 << word.len().min(Self::LONG_LENGTH_BIT)
    }

    fn first_char_bit(word: &str) -> Option<(usize, u64)> {
        let first = u32::from(word.chars().next()?) as usize % Self::FIRST_CHAR_BITS;
        Some((first / 64, 1 << (first % 64)))
    }

    fn may_start(&self, word: &str) -> bool {
        Self::first_char_bit(word).is_none_or(|(at, bit)| self.first_chars[at] & bit != 0)
    }

    fn add(&mut self, member: &str) {
        self.lengths |= Self::length_bit(member);
        if let Some((at, bit)) = Self::first_char_bit(member) {
            self.first_chars[at] |= bit;
        }
        if let Some(&last) = member.as_bytes().last() {
            self.last_bytes[usize::from(last >> 6)] |= 1 << (last & 63);
        }
    }

    fn may_hold_started(&self, word: &str) -> bool {
        self.lengths & Self::length_bit(word) != 0
            && word
                .as_bytes()
                .last()
                .is_none_or(|&last| self.last_bytes[usize::from(last >> 6)] & (1 << (last & 63)) != 0)
    }
}

fn member_shapes(
    symbols: &[u32],
    bits: &[[u128; CLASS_WORDS]],
    text_of: impl Fn(SymbolId) -> &'static str,
) -> Vec<MemberShape> {
    let mut shapes = vec![MemberShape::default(); CLASS_NAMES.len()];
    for_each_membership(symbols, bits, text_of, |class_at, member| shapes[class_at].add(member));
    shapes
}

fn row_numbers(present: &[u64]) -> Vec<u32> {
    let mut rows = vec![NO_ROW; present.len() * 64];
    let present_bit = |raw: &usize| present[raw / 64] & (1 << (raw % 64)) != 0;
    for (row, raw) in (0..rows.len()).filter(present_bit).enumerate() {
        rows[raw] = row as u32;
    }
    rows
}

pub fn classes(word: &str) -> ClassSet {
    bits_of(word).unwrap_or_default()
}

pub fn classes_sym(id: SymbolId) -> ClassSet {
    bits_of_sym(id).unwrap_or_default()
}

pub fn members(class: SemClass) -> Vec<&'static str> {
    let tables = class_tables();
    tables
        .symbols
        .iter()
        .zip(tables.bits.iter())
        .filter(|(_, bits)| ClassSet(**bits).contains(class))
        .map(|(raw, _)| symbol_text(SymbolId::from_raw(*raw)))
        .collect()
}

static CLASS_BY_NAME: OnceLock<HashMap<&'static str, SemClass>> = OnceLock::new();

pub fn class_by_name(name: &str) -> Option<SemClass> {
    CLASS_BY_NAME
        .get_or_init(|| {
            CLASS_NAMES
                .iter()
                .filter_map(|&key| SemClass::from_name(key).map(|class| (key, class)))
                .collect()
        })
        .get(name)
        .copied()
}

pub fn has(word: &str, class: SemClass) -> bool {
    let shape = &class_tables().member_shapes[class as usize];
    if !shape.may_start(word) {
        return false;
    }
    let shaped = shape.may_hold_started(word);
    if shaped {
        let id = symbol_of(word);
        if !id.is_none() {
            return has_sym(id, class);
        }
    }
    let Some(base) = sense_tag_base(word).filter(|base| shape.may_hold_started(base)) else {
        return false;
    };
    inherited_has_sym(symbol_of(base), class) && (shaped || symbol_of(word).is_none())
}

pub fn has_text(text: &TokenText, class: SemClass) -> bool {
    let id = text.sym();
    if id.is_none() { has(text, class) } else { has_sym(id, class) }
}

pub fn has_untagged(lemma: &Lemma, class: SemClass) -> bool {
    has_sym(lemma.untagged_sym(), class)
}

pub fn has_sense_free(lemma: &Lemma, class: SemClass) -> bool {
    match lemma.tail_kind() {
        TailKind::Composite => has_text(lemma.text(), class),
        TailKind::None | TailKind::Sense => has_untagged(lemma, class),
    }
}

pub fn has_base(lemma: &Lemma, class: SemClass) -> bool {
    let base = lemma.without_gloss();
    if base.len() == lemma.as_str().len() {
        has_text(lemma.text(), class)
    } else if lemma.tail_kind() == TailKind::None && lemma.text().sym().is_none() {
        has_sym(lemma.sym(), class)
    } else {
        has(base, class)
    }
}

pub fn has_in_any_sense(word: &str, class: SemClass) -> bool {
    if has(word, class) {
        return true;
    }
    let id = symbol_of(word);
    !id.is_none()
        && class_tables()
            .sense_union()
            .get(&id.raw())
            .is_some_and(|bits| bits[class.word()] & class.bit() != 0)
}

pub fn has_sym(id: SymbolId, class: SemClass) -> bool {
    row_of_sym(id).is_some_and(|row| row.has(class))
}

pub fn has_exact_lemma(token: &Token, class: SemClass) -> bool {
    token.lemma.tail_kind() != TailKind::Sense && has_sym(token.lemma.sym(), class)
}

pub fn is_juu_extent_suffix(token: &Token) -> bool {
    has_sym(token.lemma.sym(), SemClass::JuuExtentSuffix)
}

pub fn ends_with_class(word: &str, class: SemClass) -> bool {
    word.char_indices().any(|(start, _)| has(&word[start..], class))
}

pub fn negated_subject_takes_topic(noun: &str) -> bool {
    ends_with_class(noun, SemClass::NeunTakingKoreanSuffix)
}

pub fn negated_copula_subject(noun: &str) -> String {
    let particle = if negated_subject_takes_topic(noun) {
        crate::hangul::josa(noun, "은", "는")
    } else {
        crate::hangul::josa(noun, "이", "가")
    };
    format!("{noun}{particle}")
}

pub fn is_honored_title(noun: &Token) -> bool {
    let plain_noun_yo = noun.surface.ends_with('様') && noun.kana.ends_with("ヨウ");
    ends_with_class(noun.surface.as_ref(), SemClass::HonoredSubjectTitle)
        && !noun.surface.ends_with("貴様")
        && !plain_noun_yo
}

pub fn is_honored_or_familiar_title(noun: &Token) -> bool {
    is_honored_title(noun) || ends_with_class(noun.surface.as_ref(), SemClass::HonoredFamiliarTitle)
}

pub fn has_agentive_adverbial(run: &[Token]) -> bool {
    run.iter().enumerate().any(|(at, token)| {
        row_of_sym(token.surface.sym()).is_some_and(|row| {
            row.has(SemClass::AgentiveAdverbial)
                || (row.has(SemClass::ReflexivePronoun)
                    && run.get(at + 1).is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "で")))
        })
    })
}

pub fn has_any(word: &str, classes: &[SemClass]) -> bool {
    bits_of(word).is_some_and(|set| set.contains_any(classes))
}

pub fn has_any_text(text: &TokenText, classes: &[SemClass]) -> bool {
    let id = text.sym();
    if id.is_none() { has_any(text, classes) } else { has_any_sym(id, classes) }
}

pub fn first_of(word: &str, classes: &[SemClass]) -> Option<SemClass> {
    let set = bits_of(word)?;
    classes.iter().copied().find(|&class| set.contains(class))
}

pub fn has_any_sym(id: SymbolId, classes: &[SemClass]) -> bool {
    bits_of_sym(id).is_some_and(|set| set.contains_any(classes))
}

fn candidate_prefixes(word: &str, class: SemClass) -> impl DoubleEndedIterator<Item = &str> {
    let tables = class_tables();
    let starts = tables.member_shapes[class as usize].may_start(word);
    let longest = if starts { tables.longest_member_bytes[class as usize] } else { 0 };
    let bounded_end = word
        .char_indices()
        .map(|(at, character)| at + character.len_utf8())
        .take_while(|end| *end <= longest)
        .last()
        .unwrap_or(0);
    let bounded = &word[..bounded_end];
    bounded.char_indices().map(move |(at, character)| &bounded[..at + character.len_utf8()])
}

pub fn starts_with_class(word: &str, class: SemClass) -> bool {
    candidate_prefixes(word, class).any(|prefix| has(prefix, class))
}

pub fn longest_class_prefix(word: &str, class: SemClass) -> Option<&str> {
    candidate_prefixes(word, class).rev().find(|prefix| has(prefix, class))
}
