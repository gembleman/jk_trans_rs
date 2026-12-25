mod arena;
mod baked;
mod collocation_parts;
mod derived_dump;
mod hit_counts;
pub mod hit_fault;
mod hit_report;
mod load;
mod phrase_trie;
mod recorded_rows;
mod row_origins;
mod word_index;

use std::fmt::{self, Display};

use crate::conjugate::{ConjOverride, PredKind, Stem};
use crate::document_names::DocumentNames;
use crate::dictionary_baked::BakedLayer;
use crate::fast_hash::{HashMap, HashSet};
use crate::gloss_shape::GlossShape;
use crate::ko_gloss::{GlossCache, KoGloss, is_adverb_candidate};
use crate::korean_predicate_pos;
use crate::proper_noun::ProperNounTable;
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use jk_trans_rules_ir::table_ir::OpId;
use jk_trans_text::tsv_rows::{DataRow, data_rows};
use arena::KoreanArena;
use collocation_parts::PhraseSplit;
use hit_counts::{CounterShape, HitFrame, HitStore};
use hit_report::OverwrittenRow;
use phrase_trie::PhraseTrie;
pub use baked::InvalidBakedLayer;
pub use collocation_parts::{
    CollocationHead, CollocationObject, CollocationParts, LeadParticle, is_reduplicated,
};
pub use hit_counts::HitLog;
pub use load::{LoadCounts, check_collocation_conjugations};
pub use phrase_trie::{PhraseNode, PinnedPhraseKind, PinnedPhraseTrie};
pub use recorded_rows::{RowLayer, SurfaceRow, TracedWordRow};
use row_origins::RowOrigins;
pub use row_origins::SourceLine;
pub use word_index::{NO_WORD_KEY, WordIndex, WordKey};
use word_index::WordSpanFilter;

pub const PHRASE_POS: &str = "句";
pub const PLACE_PHRASE_POS: &str = "句-地名";
const PERSON_PHRASE_POS: &str = "句-人名";
pub const PROMOTE_MARK: &str = "p";
pub const ATTESTED_MARK: &str = "att";
pub const ADVERBIAL_MARK_PREFIX: &str = "adv=";

pub fn is_phrase_pos(pos_prefix: &str) -> bool {
    matches!(pos_prefix, PHRASE_POS | PLACE_PHRASE_POS | PERSON_PHRASE_POS)
}
const NAME_WORD_POS: &str = "名詞-固有名詞";
const NOUN_WORD_POS: &str = "名詞";
const PRONOUN_WORD_POS: &str = "代名詞";
const PERSON_NAME_WORD_POS: &str = "名詞-固有名詞-人名";
const ADVERB_WORD_POS: &str = "副詞";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DictSide {
    Main,
    Gap,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowHandle {
    side: DictSide,
    layer: EntryLayer,
    phrase: bool,
    entry: CompactEntry,
}

impl DictSide {
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "main",
            Self::Gap => "gap",
        }
    }
}

impl RowHandle {
    fn new(side: DictSide, layer: EntryLayer, phrase: bool, entry: CompactEntry) -> Self {
        Self { side, layer, phrase, entry }
    }

    pub fn side(&self) -> DictSide {
        self.side
    }

    pub fn order(&self) -> u32 {
        self.entry.order
    }

    pub fn layer(&self) -> RowLayer {
        RowLayer::of(self.layer, self.side == DictSide::Gap)
    }

    pub fn entry_layer(&self) -> EntryLayer {
        self.layer
    }

    pub fn is_phrase(&self) -> bool {
        self.phrase
    }

    pub fn is_attested(&self) -> bool {
        self.entry.flags.is_attested()
    }

    pub fn same_row(&self, other: &Self) -> bool {
        self.side == other.side && self.order() == other.order()
    }
}

impl Display for RowHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}:{}", self.side.label(), self.order())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EntryRef<'a> {
    pub korean: &'a str,
    pub kind: Option<PredKind>,
    pub conj: ConjOverride,
    pub spaced: bool,
    pub adverbial: Option<&'a str>,
    pub shape: GlossShape,
    pub ko: KoGloss,
    pub phrase: bool,
    pub order: u32,
    pub row: Option<RowHandle>,
}

impl<'a> EntryRef<'a> {
    pub const UNLISTED_ORDER: u32 = u32::MAX;

    pub fn is_attested(&self) -> bool {
        self.row.is_some_and(|row| row.is_attested())
    }

    pub fn with_korean(self, korean: &'a str) -> Self {
        Self {
            korean,
            adverbial: None,
            shape: GlossShape::of(korean),
            ko: KoGloss::ABSENT,
            ..self
        }
    }

    fn as_phrase(self) -> Self {
        Self {
            phrase: true,
            row: self.row.map(|row| RowHandle { phrase: true, ..row }),
            ..self
        }
    }

    fn in_gap(self) -> Self {
        Self {
            row: self.row.map(|row| RowHandle { side: DictSide::Gap, ..row }),
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TekiBase<'a> {
    pub hangul: &'a str,
    pub attested: bool,
}

#[derive(Debug, Default)]
pub struct TekiBaseRows {
    pub hangul_by_hanja: HashMap<Box<str>, Box<str>>,
    pub open_hanja: HashSet<Box<str>>,
}

#[derive(Clone, Debug)]
pub struct Dictionary {
    base: BakedLayer,
    shadowed_words: usize,
    shadowed_phrases: usize,
    words: WordIndex,
    word_span_filter: WordSpanFilter,
    word_entries: Vec<WordEntry>,
    korean_arena: KoreanArena,
    prefixes: Vec<Box<str>>,
    phrases: PhraseTrie,
    place_phrases: Vec<Box<str>>,
    person_phrases: Vec<Box<str>>,
    pinned_phrases: PinnedPhraseTrie,
    next_order: u32,
    longest_key_chars: usize,
    hit_store: HitStore,
    overwritten_rows: Vec<OverwrittenRow>,
    row_origins: Option<Box<RowOrigins>>,
    declared_ops: HashMap<u32, Box<[OpId]>>,
    adverbial_forms: HashMap<u32, Box<str>>,
    sino_verbal_nouns: SortedStrSet,
    teki_bases: SortedStrMap,
    teki_open_hanja: SortedStrSet,
    teki_hangul: SortedStrSet,
    collocations: HashMap<Box<str>, CollocationByParticle>,
    document_names: Option<std::sync::Arc<DocumentNames>>,
    proper_nouns: Option<std::sync::Arc<ProperNounTable>>,
    gap: Option<Box<Dictionary>>,
}

type CollocationByParticle = HashMap<Box<str>, HashMap<Box<str>, Vec<CollocationValue>>>;

type CollocationSourceId = u32;

#[derive(Clone, Debug)]
struct CollocationValue {
    phrase: Box<str>,
    split: Option<PhraseSplit>,
    cond: CollocCondSet,
    flags: u8,
    voice_phrases: VoicePhrases,
    source: CollocationSourceId,
}

impl CollocationValue {
    fn new(
        phrase: &str,
        cond: CollocCondSet,
        flags: u8,
        voice_phrases: VoicePhrases,
        source: CollocationSourceId,
    ) -> Self {
        let split = PhraseSplit::of(phrase, !voice_phrases.is_empty());
        Self { phrase: phrase.into(), split, cond, flags, voice_phrases, source }
    }

    fn table(&self) -> CollocationTable {
        if self.flags & COLLOCATION_DERIVED != 0 {
            CollocationTable::Derived
        } else {
            CollocationTable::Hand
        }
    }

    fn is_descriptive(&self) -> bool {
        self.flags & COLLOCATION_DESCRIPTIVE != 0
            || (self.is_plain() && korean_predicate_pos::reads_as_adjective(&self.phrase))
    }

    fn is_plain(&self) -> bool {
        self.flags & (COLLOCATION_RESULTATIVE | COLLOCATION_PAST_STATE) == 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollocationVoice {
    Passive,
    Causative,
    CausativePassive,
}

impl CollocationVoice {
    const COUNT: usize = 3;
    const ALL: [Self; Self::COUNT] = [Self::Passive, Self::Causative, Self::CausativePassive];
}

#[derive(Clone, Debug, Default)]
pub struct VoicePhrases([Option<Box<str>>; CollocationVoice::COUNT]);

impl VoicePhrases {
    fn set(&mut self, voice: CollocationVoice, phrase: &str) {
        self.0[voice as usize] = Some(phrase.into());
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(Option::is_none)
    }

    pub fn get(&self, voice: CollocationVoice) -> Option<&str> {
        self.0[voice as usize].as_deref()
    }
}

#[derive(Clone, Copy)]
pub struct CollocationVoicePhrase<'a> {
    pub voice: CollocationVoice,
    pub phrase: &'a str,
    pub result_state: bool,
    pub conj: ConjOverride,
}

impl CollocationVoicePhrase<'_> {
    pub fn stem(&self) -> Option<Stem> {
        let kind = if korean_predicate_pos::reads_as_adjective(self.phrase) {
            PredKind::Descriptive
        } else {
            PredKind::Action
        };
        Stem::from_dictionary_form_with(self.phrase, kind, self.conj)
    }
}

const COLLOCATION_DESCRIPTIVE: u8 = 1;
const COLLOCATION_RESULTATIVE: u8 = 2;
const COLLOCATION_DERIVED: u8 = 4;
const COLLOCATION_PAST_STATE: u8 = 8;
const COLLOCATION_RESULT_STATE: u8 = 16;
const COLLOCATION_CONJ_SHIFT: u32 = 5;
const COLLOCATION_CONJ_MASK: u8 = 0b11;

fn collocation_conj_bits(conj: ConjOverride) -> u8 {
    let code: u8 = match conj {
        ConjOverride::Regular => 1,
        ConjOverride::Reo => 2,
        ConjOverride::Reu => 3,
        ConjOverride::Auto | ConjOverride::FinishedStem | ConjOverride::FinishedNegatedCopula => 0,
    };
    code << COLLOCATION_CONJ_SHIFT
}

fn collocation_conj_from_flags(flags: u8) -> ConjOverride {
    match flags >> COLLOCATION_CONJ_SHIFT & COLLOCATION_CONJ_MASK {
        1 => ConjOverride::Regular,
        2 => ConjOverride::Reo,
        3 => ConjOverride::Reu,
        _ => ConjOverride::Auto,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CollocationTable {
    Hand,
    Derived,
}

impl CollocationTable {
    pub const IN_PRIORITY_ORDER: [Self; 2] = [Self::Hand, Self::Derived];

    fn flag_bits(self) -> u8 {
        match self {
            Self::Hand => 0,
            Self::Derived => COLLOCATION_DERIVED,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Hand => "hand",
            Self::Derived => "derived",
        }
    }
}

pub struct CollocationHit<'a> {
    pub phrase: &'a str,
    pub descriptive: bool,
    pub resultative: bool,
    pub past_state: bool,
    pub result_state: bool,
    pub conj: ConjOverride,
    pub voice_phrases: &'a VoicePhrases,
    split: Option<PhraseSplit>,
}

impl<'a> CollocationHit<'a> {
    pub fn parts(&self) -> CollocationParts<'a> {
        CollocationParts::of(self.phrase, self.split)
    }
}

pub const NO_WORD_ENTRY: u32 = u32::MAX;

type PosPrefixId = u32;
const ANY_POS_PREFIX: PosPrefixId = 0;

#[derive(Clone, Debug)]
pub struct WordEntry {
    pub entry: CompactEntry,
    pub next: u32,
    pub prefix: PosPrefixId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RowFlags(u8);

impl RowFlags {
    const SPACED: u8 = 1 << 0;
    const HAS_ADVERBIAL: u8 = 1 << 1;
    const ATTESTED: u8 = 1 << 2;
    const SENTENCE_MARKED: u8 = 1 << 3;
    const ALL: u8 =
        Self::SPACED | Self::HAS_ADVERBIAL | Self::ATTESTED | Self::SENTENCE_MARKED;

    pub fn of(spaced: bool, has_adverbial: bool, attested: bool, sentence_marked: bool) -> Self {
        Self(
            u8::from(spaced) * Self::SPACED
                | u8::from(has_adverbial) * Self::HAS_ADVERBIAL
                | u8::from(attested) * Self::ATTESTED
                | u8::from(sentence_marked) * Self::SENTENCE_MARKED,
        )
    }

    pub fn bits(self) -> u8 {
        self.0
    }

    pub fn from_bits(bits: u32) -> Option<Self> {
        u8::try_from(bits).ok().filter(|&bits| bits & !Self::ALL == 0).map(Self)
    }

    pub fn is_spaced(self) -> bool {
        self.0 & Self::SPACED != 0
    }

    pub fn has_adverbial(self) -> bool {
        self.0 & Self::HAS_ADVERBIAL != 0
    }

    pub fn is_attested(self) -> bool {
        self.0 & Self::ATTESTED != 0
    }

    pub fn is_sentence_marked(self) -> bool {
        self.0 & Self::SENTENCE_MARKED != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompactEntry {
    pub korean_offset: u32,
    pub korean_length: u32,
    pub kind: Option<PredKind>,
    pub conj: ConjOverride,
    pub flags: RowFlags,
    pub shape: GlossShape,
    pub ko: KoGloss,
    pub order: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryLayer {
    Base,
    Overlay,
}

impl EntryLayer {
    pub fn label(self) -> &'static str {
        match self {
            Self::Base => "main",
            Self::Overlay => "overlay",
        }
    }
}

#[derive(Clone, Debug)]
pub struct EntryRow<'a> {
    pub layer: EntryLayer,
    pub order: u32,
    pub japanese: String,
    pub prefix: &'a str,
    pub korean: &'a str,
}

#[derive(Clone, Copy, Debug)]
struct LayeredEntry {
    layer: EntryLayer,
    entry: CompactEntry,
}

type PrefixedEntry = (usize, LayeredEntry);

impl Default for Dictionary {
    fn default() -> Self {
        Self {
            base: BakedLayer::default(),
            shadowed_words: 0,
            shadowed_phrases: 0,
            words: WordIndex::default(),
            word_span_filter: WordSpanFilter::default(),
            word_entries: Vec::new(),
            korean_arena: KoreanArena::default(),
            prefixes: Vec::new(),
            phrases: PhraseTrie::new(),
            place_phrases: Vec::new(),
            person_phrases: Vec::new(),
            pinned_phrases: PinnedPhraseTrie::default(),
            next_order: 0,
            longest_key_chars: 0,
            hit_store: HitStore::default(),
            overwritten_rows: Vec::new(),
            row_origins: None,
            declared_ops: HashMap::default(),
            adverbial_forms: HashMap::default(),
            sino_verbal_nouns: SortedStrSet::default(),
            teki_bases: SortedStrMap::default(),
            teki_open_hanja: SortedStrSet::default(),
            teki_hangul: SortedStrSet::default(),
            collocations: HashMap::default(),
            document_names: None,
            proper_nouns: None,
            gap: None,
        }
    }
}

pub fn hanja_readings(text: &str) -> HashMap<char, &str> {
    let mut map = HashMap::default();
    for DataRow { text: line, .. } in data_rows(text) {
        let mut columns = line.split('\t');
        let (Some(character), Some(reading)) = (columns.next(), columns.next()) else {
            continue;
        };
        let mut chars = character.chars();
        let (Some(first), None) = (chars.next(), chars.next()) else {
            continue;
        };
        map.insert(first, reading.trim());
    }
    map
}

#[derive(Debug)]
pub enum DictionaryError {
    Io(std::io::Error),
    Format { line: usize, message: String },
}

impl Display for DictionaryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Format { line, message } => write!(formatter, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for DictionaryError {}

impl Dictionary {
    pub fn set_document_names(&mut self, names: Option<DocumentNames>) {
        self.document_names = names.map(std::sync::Arc::new);
    }

    pub fn document_names(&self) -> Option<&DocumentNames> {
        self.document_names.as_deref()
    }

    pub fn declare_phrase_ops(&mut self, surface: &str, ops: &[OpId]) -> bool {
        let Some(order) = self.load_time_phrase_order(surface) else {
            return false;
        };
        self.declared_ops.insert(order, ops.into());
        true
    }

    pub fn declared_ops(&self, order: u32) -> Option<&[OpId]> {
        self.declared_ops.get(&order).map(|ops| &**ops)
    }

    pub fn set_proper_nouns(&mut self, table: Option<ProperNounTable>) {
        self.proper_nouns = table.map(std::sync::Arc::new);
    }

    pub fn proper_nouns(&self) -> Option<&ProperNounTable> {
        self.proper_nouns.as_deref()
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn full(baked: &'static [u8]) -> Self {
        Self::from_baked(baked).expect("baked dictionary is valid")
    }

    fn base_has_prefix(&self, japanese: &str, prefix: PosPrefixId) -> bool {
        self.base
            .chain(japanese, WordIndex::hash(japanese))
            .any(|word_entry| word_entry.prefix == prefix)
    }

    pub fn collocation(
        &self,
        nouns: &[&str],
        particle: &str,
        verbs: &[&str],
        facts: CollocCondSet,
    ) -> Option<CollocationHit<'_>> {
        CollocationTable::IN_PRIORITY_ORDER
            .into_iter()
            .find_map(|table| self.collocation_in_table(table, nouns, particle, verbs, facts))
    }

    pub fn collocation_in_table(
        &self,
        table: CollocationTable,
        nouns: &[&str],
        particle: &str,
        verbs: &[&str],
        facts: CollocCondSet,
    ) -> Option<CollocationHit<'_>> {
        if self.collocations.is_empty() {
            return None;
        }
        for noun in nouns {
            let Some(verb_table) = self
                .collocations
                .get(*noun)
                .and_then(|by_particle| by_particle.get(particle))
            else {
                continue;
            };
            for verb in verbs {
                if let Some(value) = verb_table.get(*verb).and_then(|rows| {
                    rows.iter().find(|value| {
                        value.flags & COLLOCATION_DERIVED == table.flag_bits()
                            && value.cond.holds(facts)
                    })
                }) {
                    self.hit_store.record_collocation(value.source);
                    return Some(CollocationHit {
                        phrase: &value.phrase,
                        descriptive: value.is_descriptive(),
                        resultative: value.flags & COLLOCATION_RESULTATIVE != 0,
                        past_state: value.flags & COLLOCATION_PAST_STATE != 0,
                        result_state: value.flags & COLLOCATION_RESULT_STATE != 0,
                        conj: collocation_conj_from_flags(value.flags),
                        voice_phrases: &value.voice_phrases,
                        split: value.split,
                    });
                }
            }
        }
        None
    }

    fn prefix(&self, id: PosPrefixId) -> &str {
        if id == ANY_POS_PREFIX {
            ""
        } else {
            &self.prefixes[id as usize - 1]
        }
    }

    fn counter_shape(&self) -> CounterShape {
        CounterShape {
            rows: self.next_order,
            base_keys: self.base.key_count(),
            overlay_keys: self.words.keys.len(),
            collocation_sources: self.collocation_source_count(),
        }
    }

    fn collocation_source_count(&self) -> usize {
        let values = self
            .collocations
            .values()
            .flat_map(|by_particle| by_particle.values())
            .flat_map(|by_verb| by_verb.values().flatten());
        values.map(|value| value.source as usize + 1).max().unwrap_or(0)
    }

    pub fn counts_hits(&self) -> bool {
        self.hit_store.is_enabled()
    }

    pub fn enable_hit_counts(&self) {
        self.enable_hit_counts_as(DictSide::Main);
    }

    fn enable_hit_counts_as(&self, side: DictSide) {
        self.hit_store.enable(self.counter_shape(), side);
        if let Some(gap) = self.gap.as_deref() {
            gap.enable_hit_counts_as(DictSide::Gap);
        }
    }

    pub fn capture_hits<T>(&self, run: impl FnOnce() -> T) -> (T, HitLog) {
        let frame = HitFrame::open();
        let value = run();
        (value, frame.close())
    }

    pub fn enable_line_hits(&self) {
        self.hit_store.enable_line_scope(self.counter_shape());
    }

    pub fn begin_line_hits(&self) {
        self.hit_store.begin_line();
    }

    pub fn finish_line_hits(&self, consume: impl FnOnce(&[u32])) {
        self.hit_store.finish_line(consume);
    }

    pub fn enable_line_counts(&self) {
        self.enable_line_counts_as(DictSide::Main);
    }

    fn enable_line_counts_as(&self, side: DictSide) {
        self.hit_store.enable_line_counts(self.counter_shape(), side);
        if let Some(gap) = self.gap.as_deref() {
            gap.enable_line_counts_as(DictSide::Gap);
        }
    }

    pub fn finish_line_counts(&self, consume: impl FnOnce(&[u32])) {
        self.hit_store.finish_line_counts(consume);
    }

    pub fn line_count_columns() -> Vec<String> {
        hit_counts::SIDE_ORDER
            .iter()
            .flat_map(|side| {
                hit_counts::KIND_LABELS.iter().map(move |kind| format!("{}_{kind}", side.label()))
            })
            .collect()
    }

    pub fn track_row_origins(&mut self) {
        self.row_origins = Some(Box::new(RowOrigins::starting_at(self.next_order)));
    }

    pub fn begin_origin_file(&mut self, name: &str) {
        if let Some(origins) = self.row_origins.as_deref_mut() {
            origins.begin_file(name);
        }
    }

    pub fn row_origin(&self, order: u32) -> Option<SourceLine<'_>> {
        self.row_origins.as_deref()?.get(order)
    }

    pub fn entry_rows(&self) -> Vec<EntryRow<'_>> {
        let mut rows: Vec<EntryRow<'_>> = Vec::new();
        for (japanese, found) in self.base.word_rows() {
            rows.push(EntryRow {
                layer: EntryLayer::Base,
                order: found.entry.order,
                japanese: japanese.to_owned(),
                prefix: self.prefix(found.prefix),
                korean: self.base.korean(&found.entry),
            });
        }
        for (japanese, found) in self.overlay_word_rows() {
            rows.push(EntryRow {
                layer: EntryLayer::Overlay,
                order: found.entry.order,
                japanese: japanese.to_owned(),
                prefix: self.prefix(found.prefix),
                korean: self.korean_arena.get(&found.entry),
            });
        }
        self.base.for_each_phrase(&mut |surface, entry| {
            rows.push(EntryRow {
                layer: EntryLayer::Base,
                order: entry.order,
                japanese: surface.to_owned(),
                prefix: PHRASE_POS,
                korean: self.base.korean(&entry),
            });
        });
        self.phrases.for_each_phrase(&mut |surface, entry| {
            rows.push(EntryRow {
                layer: EntryLayer::Overlay,
                order: entry.order,
                japanese: surface.to_owned(),
                prefix: PHRASE_POS,
                korean: self.korean_arena.get(&entry),
            });
        });
        rows.sort_by_key(|row| row.order);
        rows
    }

    pub fn lookup_typed(&self, japanese: &str, pos: &str) -> Option<EntryRef<'_>> {
        self.hit_typed_word(japanese, pos)
    }

    pub fn lookup_by_strength<'dict, 'key, const KEYS: usize>(
        &'dict self,
        keys: [&'key str; KEYS],
        pos: &'key str,
        lead_pos: &'key str,
    ) -> impl Iterator<Item = EntryRef<'dict>> {
        self.hit_by_strength(keys, pos, lead_pos)
    }

    pub fn has_exact_pos_entry(&self, japanese: &str, pos_prefix: &str) -> bool {
        self.hit_exact_pos_row(japanese, pos_prefix)
    }

    pub fn lookup(&self, japanese: &str, pos: &str) -> Option<EntryRef<'_>> {
        self.hit_word(japanese, pos)
    }

    pub fn has_person_name_entry(&self, japanese: &str, pos: &str) -> bool {
        self.probe_person_name(japanese, pos)
    }

    pub fn word_keys(&self) -> impl Iterator<Item = &str> {
        self.base
            .key_strs()
            .chain(self.words.key_strs().filter(|key| !self.base.has_key(key)))
    }

    pub fn has_gap(&self) -> bool {
        self.gap.is_some()
    }

    pub fn longest_key_chars(&self) -> usize {
        let gap = self.gap.as_deref().map_or(0, |gap| gap.longest_key_chars);
        self.longest_key_chars.max(gap)
    }

    pub fn has_overlay_words(&self) -> bool {
        !self.words.keys.is_empty()
    }

    pub fn lookup_gap(&self, japanese: &str, pos: &str) -> Option<EntryRef<'_>> {
        self.gap.as_deref()?.hit_word(japanese, pos).map(EntryRef::in_gap)
    }

    pub fn gap_span_candidates<'surface, I>(&self, surfaces: I) -> u32
    where
        I: IntoIterator<Item = &'surface str>,
    {
        self.gap.as_deref().map_or(0, |gap| gap.word_span_candidates(surfaces))
    }

    pub fn may_hold_word(&self, japanese: &str) -> bool {
        self.word_span_filter.may_hold_key(japanese, &self.base)
    }

    pub fn may_start_long_word(&self, start: &str) -> bool {
        self.word_span_filter.may_start_long_key(start, &self.base)
    }

    pub fn has_word(&self, japanese: &str) -> bool {
        self.probe_word_key(japanese)
    }

    pub fn word_span_candidates<'surface, I>(&self, surfaces: I) -> u32
    where
        I: IntoIterator<Item = &'surface str>,
    {
        self.word_span_filter.span_candidates(surfaces, &self.base)
    }

    pub fn has_compound_key(&self, surface: &str) -> bool {
        self.has_word(surface) || self.has_phrase_row(surface)
    }

    pub fn has_phrase_row(&self, surface: &str) -> bool {
        self.probe_phrase_row(surface)
    }

    pub fn trace_rows(&self, surface: &str) -> Vec<SurfaceRow> {
        self.trace_rows_of_surface(surface)
    }

    pub fn trace_phrase_row_of(&self, surface: &str) -> Option<EntryRef<'_>> {
        self.trace_phrase_row(surface)
    }

    pub fn trace_word_row_of(&self, surface: &str, pos: &str) -> Option<TracedWordRow<'_>> {
        self.trace_word_row(surface, pos)
    }

    pub fn trace_gap_word_row_of(&self, surface: &str, pos: &str) -> Option<TracedWordRow<'_>> {
        let traced = self.gap.as_deref()?.trace_word_row(surface, pos)?;
        Some(TracedWordRow { entry: traced.entry.in_gap(), ..traced })
    }

    pub fn trace_prefers_phrase(&self, surface: &str, pos: &str) -> bool {
        self.trace_phrase_preferred(surface, pos)
    }

    pub fn trace_has_word_key(&self, japanese: &str) -> bool {
        self.trace_word_key(japanese)
    }

    pub fn is_name_key_unreached_from_head(&self, surface: &str, head_pos: &str) -> bool {
        self.probe_name_key_unreached(surface, head_pos)
    }

    pub fn phrase(&self, surface: &str) -> Option<EntryRef<'_>> {
        self.hit_phrase(surface)
    }

    pub fn is_sino_verbal_noun(&self, word: &str) -> bool {
        self.sino_verbal_nouns.contains(word)
    }

    pub fn teki_base(&self, hanja: &str) -> Option<TekiBase<'_>> {
        let hangul = self.teki_bases.get(hanja)?;
        Some(TekiBase { hangul, attested: !self.teki_open_hanja.contains(hanja) })
    }

    pub fn is_teki_hangul(&self, hangul: &str) -> bool {
        self.teki_hangul.contains(hangul)
    }

    pub fn has_phrase_entry(&self, surface: &str) -> bool {
        self.phrase_entry(surface).is_some()
    }

    pub fn phrase_is_preferred(&self, surface: &str, pos: &str) -> bool {
        self.hit_phrase_preference(surface, pos)
    }

    pub fn is_place_phrase(&self, surface: &str) -> bool {
        self.place_phrases.iter().any(|value| &**value == surface)
    }

    pub fn pinned_phrases(&self) -> &PinnedPhraseTrie {
        &self.pinned_phrases
    }

    fn rebuild_kana_names(&mut self) {
        let mut pins = std::mem::take(&mut self.pinned_phrases);
        pins.rebuild_kana_names(|surface| self.load_time_phrase_gloss(surface));
        self.pinned_phrases = pins;
    }

    pub fn phrase_span_lengths<'surface, I>(&self, surfaces: I) -> u32
    where
        I: IntoIterator<Item = &'surface str>,
    {
        let mut overlay_node = Some(0_u32);
        let mut base_node = self.base.root();
        let mut lengths = 0_u32;
        for (offset, surface) in surfaces.into_iter().enumerate() {
            for ch in surface.chars() {
                overlay_node = overlay_node.and_then(|node| self.phrases.child(node, ch));
                base_node = base_node.and_then(|node| self.base.child(node, ch));
                if overlay_node.is_none() && base_node.is_none() {
                    return lengths;
                }
            }
            if self.has_terminal_at(overlay_node, base_node) {
                lengths |= 1 << (offset + 1);
            }
        }
        lengths
    }

    fn has_terminal_at(&self, overlay: Option<u32>, base: Option<u32>) -> bool {
        let overlay_terminal = overlay.and_then(|node| self.phrases.terminal(node));
        overlay_terminal.is_some() || base.and_then(|node| self.base.terminal(node)).is_some()
    }

    pub fn len(&self) -> usize {
        self.base.word_entry_count() + self.word_entries.len() - self.shadowed_words
            + self.base.phrase_entry_count()
            + self.phrases.entries
            - self.shadowed_phrases
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn attach_gloss_analysis(&mut self, cache: &GlossCache<'_>) -> Vec<String> {
        let adverb_prefixes: Vec<bool> =
            self.prefixes.iter().map(|prefix| prefix.starts_with(ADVERB_WORD_POS)).collect();
        let Self { korean_arena, word_entries, phrases, .. } = self;
        let word_terminals = word_entries.iter_mut().map(|word_entry| {
            let adverb_row = word_entry
                .prefix
                .checked_sub(1)
                .is_some_and(|index| adverb_prefixes[index as usize]);
            (adverb_row, &mut word_entry.entry)
        });
        let phrase_terminals = phrases
            .nodes
            .iter_mut()
            .filter_map(|node| node.terminal.as_mut())
            .map(|entry| (true, entry));
        let mut unanalyzed = std::collections::BTreeSet::new();
        for (adverb_row, entry) in word_terminals.chain(phrase_terminals) {
            let korean = korean_arena.get(entry);
            if !entry.ko.awaits_analysis(korean, adverb_row) {
                continue;
            }
            match cache.get(korean) {
                Some(analysis) => entry.ko = analysis,
                None => {
                    unanalyzed.insert(korean.to_owned());
                }
            }
        }
        unanalyzed.into_iter().collect()
    }

    fn is_adverb_word_prefix(&self, id: PosPrefixId) -> bool {
        self.prefix(id).starts_with(ADVERB_WORD_POS)
    }

    pub fn adverb_candidate_glosses(&self) -> impl Iterator<Item = &str> + '_ {
        let base_words = self
            .base
            .word_glosses()
            .filter(|(prefix, _)| self.is_adverb_word_prefix(*prefix))
            .map(|(_, gloss)| gloss);
        let overlay_words = self
            .word_entries
            .iter()
            .filter(|word_entry| self.is_adverb_word_prefix(word_entry.prefix))
            .map(|word_entry| self.korean_arena.get(&word_entry.entry));
        let overlay_phrases = self
            .phrases
            .nodes
            .iter()
            .filter_map(|node| node.terminal.as_ref())
            .map(|entry| self.korean_arena.get(entry));
        base_words
            .chain(overlay_words)
            .chain(self.base.phrase_glosses())
            .chain(overlay_phrases)
            .filter(|gloss| is_adverb_candidate(gloss))
    }

    pub fn korean_glosses(&self) -> impl Iterator<Item = &str> + '_ {
        let word_glosses = self
            .word_entries
            .iter()
            .map(|word_entry| self.korean_arena.get(&word_entry.entry));
        let phrase_glosses = self
            .phrases
            .nodes
            .iter()
            .filter_map(|node| node.terminal.as_ref())
            .map(|entry| self.korean_arena.get(entry));
        self.base.korean_glosses().chain(word_glosses).chain(phrase_glosses)
    }

    fn word_gloss_row<'a>(
        &self,
        japanese: &'a str,
        korean: &'a str,
        prefix: PosPrefixId,
    ) -> GlossRow<'a> {
        GlossRow { japanese, korean, pos: GlossPos::of_word_prefix(self.prefix(prefix)) }
    }

    pub fn for_each_gloss_row(&self, visit: &mut impl FnMut(GlossRow<'_>)) {
        let name_phrases: HashSet<&str> =
            self.person_phrases.iter().chain(&self.place_phrases).map(|name| &**name).collect();
        for (japanese, found) in self.base.word_rows() {
            let korean = self.base.korean(&found.entry);
            visit(self.word_gloss_row(japanese, korean, found.prefix));
        }
        for (japanese, found) in self.overlay_word_rows() {
            let korean = self.korean_arena.get(&found.entry);
            visit(self.word_gloss_row(japanese, korean, found.prefix));
        }
        self.base.for_each_phrase(&mut |japanese, entry| {
            let korean = self.base.korean(&entry);
            visit(GlossRow { japanese, korean, pos: GlossPos::of_phrase(&name_phrases, japanese) });
        });
        self.phrases.for_each_phrase(&mut |japanese, entry| {
            let korean = self.korean_arena.get(&entry);
            visit(GlossRow { japanese, korean, pos: GlossPos::of_phrase(&name_phrases, japanese) });
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlossPos {
    Name,
    Nominal,
    NonNominal,
}

impl GlossPos {
    fn of_word_prefix(prefix: &str) -> Self {
        if prefix.starts_with(NAME_WORD_POS) {
            Self::Name
        } else if prefix.is_empty()
            || prefix.starts_with(NOUN_WORD_POS)
            || prefix.starts_with(PRONOUN_WORD_POS)
        {
            Self::Nominal
        } else {
            Self::NonNominal
        }
    }

    fn of_phrase(name_phrases: &HashSet<&str>, japanese: &str) -> Self {
        if name_phrases.contains(japanese) { Self::Name } else { Self::Nominal }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GlossRow<'a> {
    pub japanese: &'a str,
    pub korean: &'a str,
    pub pos: GlossPos,
}

#[derive(Clone, Debug, Default)]
struct StrList {
    arena: String,
    ends: Vec<u32>,
}

impl StrList {
    fn push(&mut self, item: &str) {
        self.arena.push_str(item);
        let end = u32::try_from(self.arena.len()).expect("string list arena is too large");
        self.ends.push(end);
    }

    fn item(&self, index: usize) -> &str {
        let start = if index == 0 { 0 } else { self.ends[index - 1] as usize };
        &self.arena[start..self.ends[index] as usize]
    }
}

#[derive(Clone, Debug, Default)]
struct SortedStrSet {
    items: StrList,
}

impl SortedStrSet {
    fn from_set(set: HashSet<Box<str>>) -> Self {
        let mut items: Vec<&str> = set.iter().map(|item| &**item).collect();
        items.sort_unstable();
        let mut result = Self::default();
        for item in items {
            result.items.push(item);
        }
        result
    }

    fn position(&self, word: &str) -> Option<usize> {
        let (mut low, mut high) = (0, self.items.ends.len());
        while low < high {
            let middle = low + (high - low) / 2;
            match self.items.item(middle).cmp(word) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(middle),
            }
        }
        None
    }

    fn contains(&self, word: &str) -> bool {
        self.position(word).is_some()
    }
}

#[derive(Clone, Debug, Default)]
struct SortedStrMap {
    keys: SortedStrSet,
    values: StrList,
}

impl SortedStrMap {
    fn from_map(map: HashMap<Box<str>, Box<str>>) -> Self {
        let mut entries: Vec<(&str, &str)> =
            map.iter().map(|(key, value)| (&**key, &**value)).collect();
        entries.sort_unstable();
        let mut result = Self::default();
        for (key, value) in entries {
            result.keys.items.push(key);
            result.values.push(value);
        }
        result
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.keys.position(key).map(|index| self.values.item(index))
    }
}
