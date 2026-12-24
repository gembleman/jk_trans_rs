use std::cell::OnceCell;
use std::cmp::Ordering;
use std::hash::BuildHasher;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use hashbrown::HashTable;

use crate::conjugate::{ConjOverride, conjugation_class_is_ambiguous};
use crate::dictionary::{Dictionary, EntryRef};
use crate::fast_hash::FixedState;
use crate::gloss_choice::{self, Claim, GlossEntries, Marker, Morpheme, Sentence, TokenGlosses};
use crate::ko_gloss::{KoGloss, KoSource, is_predicate_gloss};
use crate::korean_verb;
use crate::sense_choice::Probability;
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::pattern_trace::{self, Phase, Record};

const MAGIC: &[u8] = b"OWNERR01";
const HEADER_BYTES: usize = 40;
const WORD_BYTES: usize = 16;
const KEY_BYTES: usize = 20;
const CANDIDATE_BYTES: usize = 36;
const RIVAL_BYTES: usize = 8;
const WEIGHT_BYTES: usize = 2;
const MAX_WEIGHT_BITS: usize = 28;

const NOUN_FORM: u8 = 1;
const PREDICATE_FORM: u8 = 2;
const TAKES_COPULA: u8 = 16;
const TAKES_PARTICLE: u8 = 32;
const TAKES_TOPIC: u8 = 64;
const STEM_ONLY_FORM: u8 = 128;
const HADA: &str = "하다";
const DOEDA: &str = "되다";

const OUTSIDE_SENTENCE: i64 = -1;
const NO_WORD: i64 = 0;
const NEIGHBOR_OFFSETS: [isize; 4] = [-2, -1, 1, 2];
const HEAD_REACH: usize = 8;
const EARLIER_REACH: usize = 8;
const LATER_REACH: usize = 6;
const EARLIER_NOUNS: i64 = 2;
const BAG_WORDS: usize = 9;
const FEATURE_CAPACITY: usize = 24;

const NEIGHBOR_TEMPLATE: i64 = 10;
const OWN_PARTICLE_TEMPLATE: i64 = 20;
const HEAD_TEMPLATE: i64 = 21;
const PARTICLE_HEAD_TEMPLATE: i64 = 22;
const EARLIER_NOUN_TEMPLATE: i64 = 23;
const EARLIER_LEMMA_TEMPLATE: i64 = 26;
const LATER_NOUN_TEMPLATE: i64 = 27;
const LAST_WORD_TEMPLATE: i64 = 28;
const LAST_PAIR_TEMPLATE: i64 = 29;
const BAG_TEMPLATE: i64 = 30;

const CANDIDATE_KEY: i64 = 7;
const BIAS_KEY: i64 = 1;
const CANDIDATE_BIN_KEY: i64 = 100;
const PRESENT_BIN_KEY: i64 = 101;
const BIN_PAIR_KEY: i64 = 102;
const KEEP_KEY: i64 = 103;
const KEEP_CANDIDATE: i64 = -1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnErrorVerdict {
    Switch,
    BelowMargin,
    NoUsableForm,
    Rival,
    AlreadyInSentence,
    AmbiguousConjugation,
    NounOfSuru,
    ObjectWithoutSlot,
}

impl OwnErrorVerdict {
    fn name(self) -> &'static str {
        match self {
            Self::Switch => "switch",
            Self::BelowMargin => "below_margin",
            Self::NoUsableForm => "no_usable_form",
            Self::Rival => "rival",
            Self::AlreadyInSentence => "already_in_sentence",
            Self::AmbiguousConjugation => "ambiguous_conjugation",
            Self::NounOfSuru => "noun_of_suru",
            Self::ObjectWithoutSlot => "object_without_slot",
        }
    }
}

#[derive(Clone, Copy)]
enum Unasked {
    NoPlainGloss,
    GlossWithoutKey,
    NoUsableForm,
    OnlyAdverbBeforeMarker,
}

impl Unasked {
    fn name(self) -> &'static str {
        match self {
            Self::NoPlainGloss => "no_plain_gloss",
            Self::GlossWithoutKey => "gloss_without_key",
            Self::NoUsableForm => "no_usable_form",
            Self::OnlyAdverbBeforeMarker => "only_adverb_before_marker",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnErrorDecision {
    word: u32,
    key: u32,
    candidate: u32,
    keep_share: Probability,
    best_share: Probability,
    verdict: OwnErrorVerdict,
    hosts_stem: bool,
}

struct WordRow {
    index: usize,
    id: i64,
    keys: Range<usize>,
}

struct KeyRow {
    lemma: &'static str,
    id: i64,
    present_bin: i64,
    candidates: Range<usize>,
}

struct CandidateRow {
    lemma: &'static str,
    noun: Option<&'static str>,
    predicate: Option<&'static str>,
    hada: Option<&'static str>,
    doeda: Option<&'static str>,
    forms: u8,
    mine: f32,
    rivals: Range<usize>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum UnitPos {
    Noun,
    Verb,
    Adjective,
    Particle,
    Punctuation,
    OtherContent,
    Other,
}

impl UnitPos {
    fn of(token: &Token) -> Self {
        if token.is(pos::NOUN) {
            Self::Noun
        } else if token.is(pos::VERB) {
            Self::Verb
        } else if token.is(pos::ADJECTIVE) {
            Self::Adjective
        } else if token.is(pos::PARTICLE) {
            Self::Particle
        } else if token.is(pos::SUPPLEMENTARY_SYMBOL) {
            Self::Punctuation
        } else if token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::ADVERB) {
            Self::OtherContent
        } else {
            Self::Other
        }
    }

    fn is_content(self) -> bool {
        matches!(self, Self::Noun | Self::Verb | Self::Adjective | Self::OtherContent)
    }
}

struct Unit<'a> {
    pos: UnitPos,
    lemma: &'a str,
    word: OnceCell<Option<WordRow>>,
}

impl Unit<'_> {
    fn word(&self, model: &'static OwnErrorModel) -> Option<&WordRow> {
        self.word.get_or_init(|| model.word(gloss_choice::word_lemma(self.lemma))).as_ref()
    }

    fn id(&self, model: &'static OwnErrorModel) -> Option<i64> {
        self.word(model).map(|word| word.id)
    }
}

pub struct OwnErrorModel {
    bytes: &'static [u8],
    strings: &'static str,
    word_count: usize,
    keys: usize,
    candidates: usize,
    rivals: usize,
    weights: usize,
    weight_mask: u64,
    weight_step: f64,
    margin: f32,
    word_index: HashTable<u32>,
}

static MODEL: OnceLock<OwnErrorModel> = OnceLock::new();

pub fn installed() -> bool {
    MODEL.get().is_some()
}

pub fn install(model: OwnErrorModel) {
    let _ = MODEL.set(model);
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes.get(at..at + N).and_then(|slice| slice.try_into().ok()).unwrap_or([0; N])
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(array(bytes, at)) as usize
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    usize::from(u16::from_le_bytes(array(bytes, at)))
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(array(bytes, at))
}

fn mix(a: i64, b: i64) -> i64 {
    let mut x = a.wrapping_mul(-7_046_029_254_386_353_131)
        ^ b.wrapping_mul(-4_658_895_280_553_007_687);
    x ^= x >> 31;
    x = x.wrapping_mul(-7_723_592_293_110_705_685);
    x ^ (x >> 29)
}

struct Counts {
    words: usize,
    keys: usize,
    candidates: usize,
    rivals: usize,
    weight_bits: usize,
}

struct Layout {
    counts: Counts,
    keys: usize,
    candidates: usize,
    rivals: usize,
    weights: usize,
    strings: usize,
    margin: f32,
    weight_step: f32,
}

fn section_end(
    start: usize,
    (count, row_bytes): (usize, usize),
    file_bytes: u64,
    section: &str,
) -> Result<usize, String> {
    count
        .checked_mul(row_bytes)
        .and_then(|length| start.checked_add(length))
        .filter(|&end| end as u64 <= file_bytes)
        .ok_or_else(|| format!("{section} section runs past the end of the file (file {file_bytes} bytes)"))
}

impl Layout {
    fn of(header: &[u8], file_bytes: u64) -> Result<Self, String> {
        if !header.starts_with(MAGIC) {
            return Err("header section is not OWNERR01".to_string());
        }
        let numbers: [usize; 6] =
            std::array::from_fn(|index| u32_at(header, MAGIC.len() + 4 * index));
        let [words, keys, candidates, rivals, string_bytes, weight_bits] = numbers;
        let margin = f32_at(header, MAGIC.len() + 4 * numbers.len());
        let weight_step = f32_at(header, MAGIC.len() + 4 * numbers.len() + 4);
        if !margin.is_finite() || !weight_step.is_finite() || weight_bits > MAX_WEIGHT_BITS {
            return Err("invalid header section value".to_string());
        }
        let counts = Counts { words, keys, candidates, rivals, weight_bits };
        let keys_at = section_end(HEADER_BYTES, (words, WORD_BYTES), file_bytes, "word")?;
        let candidates_at = section_end(keys_at, (keys, KEY_BYTES), file_bytes, "key")?;
        let rivals_at =
            section_end(candidates_at, (candidates, CANDIDATE_BYTES), file_bytes, "candidate")?;
        let weights_at = section_end(rivals_at, (rivals, RIVAL_BYTES), file_bytes, "competitor")?;
        let weight_rows = (1usize << weight_bits, WEIGHT_BYTES);
        let strings_at = section_end(weights_at, weight_rows, file_bytes, "weight")?;
        let end = section_end(strings_at, (string_bytes, 1), file_bytes, "string")?;
        if end as u64 != file_bytes {
            return Err(format!("size differs from the header (expected {end}, got {file_bytes})"));
        }
        Ok(Self {
            counts,
            keys: keys_at,
            candidates: candidates_at,
            rivals: rivals_at,
            weights: weights_at,
            strings: strings_at,
            margin,
            weight_step,
        })
    }
}

impl OwnErrorModel {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::read(path).map_err(|reason| format!("{}: {reason}", path.display()))
    }

    fn read(path: &Path) -> Result<Self, String> {
        let bytes = gloss_choice::map_model(path).map_err(|error| error.to_string())?;
        let header = bytes
            .get(..HEADER_BYTES)
            .ok_or_else(|| "header section runs past the end of the file".to_string())?;
        Self::parse(bytes, Layout::of(header, bytes.len() as u64)?)
    }

    fn parse(bytes: &'static [u8], layout: Layout) -> Result<Self, String> {
        let (bytes, strings) = bytes.split_at(layout.strings);
        let strings = simdutf8::basic::from_utf8(strings)
            .map_err(|_| "string section is not UTF-8".to_string())?;
        let mut model = Self {
            bytes,
            strings,
            word_count: layout.counts.words,
            keys: layout.keys,
            candidates: layout.candidates,
            rivals: layout.rivals,
            weights: layout.weights,
            weight_mask: (1u64 << layout.counts.weight_bits) - 1,
            weight_step: f64::from(layout.weight_step),
            margin: layout.margin,
            word_index: HashTable::new(),
        };
        model.check(&layout.counts)?;
        model.index_words();
        Ok(model)
    }

    fn check(&self, counts: &Counts) -> Result<(), String> {
        self.check_words(counts)?;
        self.check_keys(counts)?;
        self.check_candidates(counts)?;
        self.check_rivals(counts)
    }

    fn holds_string(&self, at: usize) -> bool {
        let from = u32_at(&self.bytes, at);
        self.strings.get(from..from + u16_at(&self.bytes, at + 4)).is_some()
    }

    fn check_words(&self, counts: &Counts) -> Result<(), String> {
        for word in 0..counts.words {
            let at = HEADER_BYTES + word * WORD_BYTES;
            if !self.holds_string(at) || self.word_row(word).keys.end > counts.keys {
                return Err(gloss_choice::damaged("word", word));
            }
        }
        Ok(())
    }

    fn check_keys(&self, counts: &Counts) -> Result<(), String> {
        for key in 0..counts.keys {
            let at = self.keys + key * KEY_BYTES;
            let end = u32_at(&self.bytes, at + 12) + u16_at(&self.bytes, at + 6);
            if !self.holds_string(at) || end > counts.candidates {
                return Err(gloss_choice::damaged("key", key));
            }
        }
        Ok(())
    }

    fn check_candidates(&self, counts: &Counts) -> Result<(), String> {
        for candidate in 0..counts.candidates {
            let at = self.candidates + candidate * CANDIDATE_BYTES;
            let rivals_end = u32_at(&self.bytes, at + 16) + u32_at(&self.bytes, at + 20);
            let sound = [at, at + 24, at + 30].into_iter().all(|text| self.holds_string(text))
                && rivals_end <= counts.rivals
                && f32_at(&self.bytes, at + 12).is_finite();
            if !sound {
                return Err(gloss_choice::damaged("candidate", candidate));
            }
        }
        Ok(())
    }

    fn check_rivals(&self, counts: &Counts) -> Result<(), String> {
        for rival in 0..counts.rivals {
            let at = self.rivals + rival * RIVAL_BYTES;
            if !f32_at(&self.bytes, at + 4).is_finite() {
                return Err(gloss_choice::damaged("competitor", rival));
            }
        }
        Ok(())
    }

    fn text(&self, at: usize) -> &'static str {
        let from = u32_at(&self.bytes, at);
        self.strings.get(from..from + u16_at(&self.bytes, at + 4)).unwrap_or("")
    }

    fn optional_text(&'static self, at: usize) -> Option<&'static str> {
        Some(self.text(at)).filter(|text| !text.is_empty())
    }

    fn word_text(&self, word: usize) -> &'static str {
        self.text(HEADER_BYTES + word * WORD_BYTES)
    }

    fn index_words(&mut self) {
        let hasher = FixedState::default();
        let mut index = HashTable::with_capacity(self.word_count);
        for word in 0..self.word_count {
            let hash = hasher.hash_one(self.word_text(word));
            index.insert_unique(hash, word as u32, |&other| {
                hasher.hash_one(self.word_text(other as usize))
            });
        }
        self.word_index = index;
    }

    fn word(&'static self, lemma: &str) -> Option<WordRow> {
        let hash = FixedState::default().hash_one(lemma);
        let found = self.word_index.find(hash, |&word| self.word_text(word as usize) == lemma);
        found.map(|&word| self.word_row(word as usize))
    }

    fn word_row(&self, index: usize) -> WordRow {
        let at = HEADER_BYTES + index * WORD_BYTES;
        let first = u32_at(&self.bytes, at + 12);
        WordRow {
            index,
            id: u32_at(&self.bytes, at + 8) as i64,
            keys: first..first + u16_at(&self.bytes, at + 6),
        }
    }

    fn key(&'static self, key: usize) -> KeyRow {
        let at = self.keys + key * KEY_BYTES;
        let first = u32_at(&self.bytes, at + 12);
        KeyRow {
            lemma: self.text(at),
            id: u32_at(&self.bytes, at + 8) as i64,
            present_bin: u32_at(&self.bytes, at + 16) as i64,
            candidates: first..first + u16_at(&self.bytes, at + 6),
        }
    }

    fn candidate_id_bin(&self, candidate: usize) -> (i64, i64) {
        let at = self.candidates + candidate * CANDIDATE_BYTES;
        let [bin] = array(&self.bytes, at + 6);
        (u32_at(&self.bytes, at + 8) as i64, i64::from(bin))
    }

    fn candidate(&'static self, candidate: usize) -> CandidateRow {
        let at = self.candidates + candidate * CANDIDATE_BYTES;
        let [_, forms] = array(&self.bytes, at + 6);
        let lemma = self.text(at);
        let first = u32_at(&self.bytes, at + 16);
        let analysis = korean_verb::analysis(lemma).unwrap_or_default();
        let nominal = !reads_as_predicate(lemma, analysis);
        let attested = |form: u8| forms & form != 0;
        CandidateRow {
            lemma,
            noun: (attested(NOUN_FORM) || attested(PREDICATE_FORM) && nominal).then_some(lemma),
            predicate: (attested(PREDICATE_FORM) && !nominal).then_some(lemma),
            hada: self.optional_text(at + 24),
            doeda: self.optional_text(at + 30),
            forms,
            mine: f32_at(&self.bytes, at + 12),
            rivals: first..first + u32_at(&self.bytes, at + 20),
        }
    }

    fn rival_share(&self, rivals: &Range<usize>, word: i64) -> Option<f32> {
        let (mut low, mut high) = (rivals.start, rivals.end);
        while low < high {
            let middle = low + (high - low) / 2;
            let at = self.rivals + middle * RIVAL_BYTES;
            match (u32_at(&self.bytes, at) as i64).cmp(&word) {
                Ordering::Less => low = middle + 1,
                Ordering::Greater => high = middle,
                Ordering::Equal => return Some(f32_at(&self.bytes, at + 4)),
            }
        }
        None
    }

    fn weight(&self, hash: i64) -> i32 {
        let slot = (hash as u64 & self.weight_mask) as usize;
        i32::from(i16::from_le_bytes(array(&self.bytes, self.weights + slot * WEIGHT_BYTES)))
    }

    fn score(&self, features: &[i64], word: i64, key: &KeyRow, candidate: (i64, i64)) -> f64 {
        let (candidate, bin) = candidate;
        let shared = mix(CANDIDATE_KEY, candidate);
        let specific = mix(mix(word, key.id), candidate);
        let mut score = 0;
        for &feature in features {
            score += self.weight(mix(shared, feature));
            score += self.weight(mix(specific, feature));
        }
        let extra = [
            mix(specific, BIAS_KEY),
            mix(shared, BIAS_KEY),
            mix(CANDIDATE_BIN_KEY, bin),
            mix(PRESENT_BIN_KEY, key.present_bin),
            mix(BIN_PAIR_KEY, mix(bin, key.present_bin)),
            mix(KEEP_KEY, i64::from(candidate == KEEP_CANDIDATE)),
        ];
        let steps = extra.into_iter().fold(score, |total, hash| total + self.weight(hash));
        f64::from(steps) * self.weight_step
    }

    fn shares(&'static self, features: &[i64], word: i64, key: &KeyRow) -> Vec<f64> {
        let keep = (KEEP_CANDIDATE, key.present_bin);
        let mut scores = vec![self.score(features, word, key, keep)];
        scores.extend(key.candidates.clone().map(|candidate| {
            self.score(features, word, key, self.candidate_id_bin(candidate))
        }));
        let highest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        scores.iter_mut().for_each(|score| *score = (*score - highest).exp());
        let total: f64 = scores.iter().sum();
        scores.iter_mut().for_each(|score| *score /= total);
        scores
    }

    fn key_for(&'static self, word: &WordRow, korean: &str) -> Option<usize> {
        let keys = || word.keys.clone().map(|key| (key, self.key(key).lemma));
        keys()
            .find(|(_, lemma)| *lemma == korean)
            .or_else(|| keys().find(|(_, lemma)| gloss_choice::is_korean_lemma_of(lemma, korean)))
            .map(|(key, _)| key)
    }
}

fn reads_as_predicate(korean: &str, analysis: KoGloss) -> bool {
    is_predicate_gloss(korean)
        && (analysis.source != KoSource::Analyzer || analysis.pred_kind().is_some())
}

const BARE_JOSA: [&str; 10] = ["이", "가", "은", "는", "을", "를", "의", "에", "와", "과"];

fn is_bare_josa(korean: &str) -> bool {
    BARE_JOSA.contains(&korean)
}

fn is_adverb(korean: &str) -> bool {
    korean_verb::analysis(korean).is_some_and(|analysis| analysis.adverb)
}

impl CandidateRow {
    fn takes(&self, marker: Marker) -> bool {
        let bit = match marker {
            Marker::Copula => TAKES_COPULA,
            Marker::Topic => TAKES_TOPIC,
            Marker::Particle => TAKES_PARTICLE,
        };
        self.forms & bit != 0
    }

    fn attached(mut self, hosts_stem: bool) -> Self {
        let bare_noun = self.forms & PREDICATE_FORM == 0 || self.predicate.is_some();
        if !hosts_stem && bare_noun && self.forms & STEM_ONLY_FORM != 0 {
            self.noun = None;
        }
        self
    }

    fn form_replacing(&self, key: &KeyRow, entry: &EntryRef<'_>) -> Option<&'static str> {
        match entry.korean.strip_prefix(key.lemma)? {
            "" if reads_as_predicate(entry.korean, entry.ko) => self.predicate.or(self.hada),
            "" => self.noun,
            HADA => self.predicate.or(self.hada),
            DOEDA => self.doeda,
            _ => None,
        }
    }
}

fn features(model: &'static OwnErrorModel, units: &[Unit<'_>], at: usize) -> Vec<i64> {
    let mut found = Vec::with_capacity(FEATURE_CAPACITY);
    let mut add = |template: i64, value: Option<i64>| {
        if let Some(value) = value {
            found.push(mix(template, value));
        }
    };
    let id_at = |other: usize| units[other].id(model);
    let particle_after = |other: usize| match units.get(other + 1) {
        Some(next) if next.pos == UnitPos::Particle => next.id(model),
        _ => Some(NO_WORD),
    };
    let ahead = |reach: usize| at + 1..units.len().min(at + 1 + reach);
    for offset in NEIGHBOR_OFFSETS {
        let other = at.checked_add_signed(offset).filter(|&other| other < units.len());
        add(NEIGHBOR_TEMPLATE + offset as i64, other.map_or(Some(OUTSIDE_SENTENCE), id_at));
    }
    let own = particle_after(at);
    let head = ahead(HEAD_REACH)
        .find(|&other| matches!(units[other].pos, UnitPos::Verb | UnitPos::Adjective))
        .map_or(Some(NO_WORD), id_at);
    add(OWN_PARTICLE_TEMPLATE, own);
    add(HEAD_TEMPLATE, head);
    add(PARTICLE_HEAD_TEMPLATE, own.zip(head).map(|(own, head)| mix(own, head)));
    let earlier = (at.saturating_sub(EARLIER_REACH)..at)
        .rev()
        .filter(|&other| units[other].pos == UnitPos::Noun);
    for (rank, other) in (0..EARLIER_NOUNS).zip(earlier) {
        let pair = id_at(other).zip(particle_after(other)).map(|(noun, next)| mix(noun, next));
        add(EARLIER_NOUN_TEMPLATE + rank, pair);
        add(EARLIER_LEMMA_TEMPLATE, id_at(other));
    }
    if let Some(other) = ahead(LATER_REACH).find(|&other| units[other].pos == UnitPos::Noun) {
        add(LATER_NOUN_TEMPLATE, id_at(other));
    }
    let last = units.iter().rposition(|unit| unit.pos != UnitPos::Punctuation).unwrap_or(0);
    let before_last = last.checked_sub(1).map_or(Some(OUTSIDE_SENTENCE), id_at);
    add(LAST_WORD_TEMPLATE, id_at(last));
    add(LAST_PAIR_TEMPLATE, before_last.zip(id_at(last)).map(|(first, then)| mix(first, then)));
    let bag = (0..units.len()).filter(|&other| other != at && units[other].pos.is_content());
    for other in bag.take(BAG_WORDS) {
        add(BAG_TEMPLATE, id_at(other));
    }
    found
}

struct Choice<'a, 'd> {
    model: &'static OwnErrorModel,
    dictionary: &'d Dictionary,
    sentence: Sentence<'a>,
    units: Vec<Unit<'a>>,
    glosses: TokenGlosses<'a, 'd>,
    claims: Vec<Claim>,
    forms: Vec<Option<&'static str>>,
}

impl Choice<'_, '_> {
    fn decide(&self, at: usize) -> Option<OwnErrorDecision> {
        let word = self.units[at].word(self.model).filter(|word| !word.keys.is_empty())?;
        let Some(entry) = self.glosses.of(at) else {
            return self.unasked(at, word, Unasked::NoPlainGloss, "");
        };
        let korean = entry.korean;
        let Some(key_index) = self.model.key_for(word, korean) else {
            return self.unasked(at, word, Unasked::GlossWithoutKey, korean);
        };
        let key = self.model.key(key_index);
        let hosts_stem = self.sentence.hosts_stem(at);
        let row_of = |candidate| self.model.candidate(candidate).attached(hosts_stem);
        let form_of = |candidate| row_of(candidate).form_replacing(&key, &entry);
        if !key.candidates.clone().any(|candidate| form_of(candidate).is_some()) {
            return self.unasked(at, word, Unasked::NoUsableForm, korean);
        }
        let features = features(self.model, &self.units, at);
        let shares = self.model.shares(&features, word.id, &key);
        let marker = self.sentence.marker_after(at);
        let allowed = |local: usize| {
            let candidate = key.candidates.start + local - 1;
            marker.is_none_or(|marker| {
                !form_of(candidate).is_some_and(is_adverb)
                    || self.model.candidate(candidate).takes(marker)
            })
        };
        let mut best: Option<(usize, f64)> = None;
        for (local, &share) in shares.iter().enumerate().skip(1) {
            let leads = best.is_none_or(|(_, highest)| share.total_cmp(&highest).is_ge());
            if leads && allowed(local) {
                best = Some((local, share));
            }
        }
        let Some((local, best_share)) = best else {
            return self.unasked(at, word, Unasked::OnlyAdverbBeforeMarker, korean);
        };
        let candidate = key.candidates.start + local - 1;
        let verdict = if best_share - shares[0] < f64::from(self.model.margin) {
            OwnErrorVerdict::BelowMargin
        } else {
            self.checked(at, word, &key, &row_of(candidate), &entry)
        };
        let decision = OwnErrorDecision {
            word: word.index as u32,
            key: key_index as u32,
            candidate: candidate as u32,
            keep_share: Probability::of(shares[0]),
            best_share: Probability::of(best_share),
            verdict,
            hosts_stem,
        };
        pattern_trace::record(|record| {
            record.phase(Phase::Interpret).event("own_error").number("at", at);
            describe(record, self.model, &decision);
        });
        Some(decision)
    }

    fn unasked(
        &self,
        at: usize,
        word: &WordRow,
        reason: Unasked,
        korean: &str,
    ) -> Option<OwnErrorDecision> {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Interpret)
                .event("own_unasked")
                .number("at", at)
                .text("own_word", self.model.word_text(word.index))
                .text("own_old", korean)
                .text("own_verdict", reason.name());
        });
        None
    }

    fn checked(
        &self,
        at: usize,
        word: &WordRow,
        key: &KeyRow,
        candidate: &CandidateRow,
        entry: &EntryRef<'_>,
    ) -> OwnErrorVerdict {
        let Some(form) = candidate.form_replacing(key, entry) else {
            return OwnErrorVerdict::NoUsableForm;
        };
        if gloss_choice::is_rule_decided(form) || (is_bare_josa(form) && self.model.word_text(word.index).chars().nth(1).is_some()) {
            return OwnErrorVerdict::NoUsableForm;
        }
        let claim = self.claim(word, key, candidate);
        if self.has_rival(at, word.id, candidate) {
            OwnErrorVerdict::Rival
        } else if self.claims.iter().any(|accepted| accepted.bars(claim))
            || self.is_already_translated(at, candidate)
            || self.repeats_genitive_head(at, candidate)
        {
            OwnErrorVerdict::AlreadyInSentence
        } else if self.lacks_conjugation(at, form) {
            OwnErrorVerdict::AmbiguousConjugation
        } else if self.sentence.breaks_suru_verb(at, key.lemma, form) {
            OwnErrorVerdict::NounOfSuru
        } else if self.sentence.leaves_object_without_slot(at, key.lemma, form) {
            OwnErrorVerdict::ObjectWithoutSlot
        } else {
            OwnErrorVerdict::Switch
        }
    }

    fn claim(&self, word: &WordRow, key: &KeyRow, candidate: &CandidateRow) -> Claim {
        Claim::new(self.model.word_text(word.index), key.lemma, candidate.lemma)
    }

    fn accept(&mut self, at: usize, decision: &OwnErrorDecision) {
        let key = self.model.key(decision.key as usize);
        let candidate =
            self.model.candidate(decision.candidate as usize).attached(decision.hosts_stem);
        let word = self.model.word_row(decision.word as usize);
        let claim = self.claim(&word, &key, &candidate);
        self.claims.push(claim);
        self.forms[at] =
            self.glosses.of(at).and_then(|entry| candidate.form_replacing(&key, &entry));
    }

    fn other_content(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.units.len())
            .filter(move |&other| other != at && self.units[other].pos.is_content())
    }

    fn has_rival(&self, at: usize, word: i64, candidate: &CandidateRow) -> bool {
        self.other_content(at)
            .filter_map(|other| self.units[other].id(self.model))
            .filter(|&other| other != word)
            .filter_map(|other| self.model.rival_share(&candidate.rivals, other))
            .any(|share| share > candidate.mine)
    }

    fn korean_after_switches(&self, at: usize) -> Option<&str> {
        self.forms[at].or_else(|| {
            let token = &self.sentence.tokens[at].token;
            self.glosses
                .of(at)
                .map(|entry| gloss_choice::switched(self.dictionary, token, entry).korean)
        })
    }

    fn japanese_word(&self, at: usize) -> &str {
        gloss_choice::word_lemma(&self.sentence.morphemes[at].lemma)
    }

    fn repeats_genitive_head(&self, at: usize, candidate: &CandidateRow) -> bool {
        self.sentence
            .genitive_head(at)
            .and_then(|head| self.korean_after_switches(head))
            .is_some_and(|korean| gloss_choice::contains_head(candidate.lemma, korean))
    }

    fn is_already_translated(&self, at: usize, candidate: &CandidateRow) -> bool {
        self.other_content(at)
            .filter(|&other| self.japanese_word(other) != self.japanese_word(at))
            .filter_map(|other| self.korean_after_switches(other))
            .any(|korean| gloss_choice::is_korean_lemma_of(candidate.lemma, korean))
    }

    fn lacks_conjugation(&self, at: usize, form: &str) -> bool {
        conjugation_class_is_ambiguous(form, ConjOverride::Auto)
            && !gloss_choice::has_form_row(self.dictionary, &self.sentence.tokens[at].token, form)
    }
}

pub(crate) fn mark_document<'d>(
    document: &mut NormalizedDocument,
    dictionary: &'d Dictionary,
    morphemes: &[Morpheme<'_>],
    entries: &GlossEntries<'d>,
) {
    let Some(model) = MODEL.get() else { return };
    let decisions = decide_all(model, document, dictionary, morphemes, entries);
    for (at, decision) in decisions {
        document.tokens[at].token.mark.own_error = Some(decision);
    }
}

fn decide_all<'d>(
    model: &'static OwnErrorModel,
    document: &NormalizedDocument,
    dictionary: &'d Dictionary,
    morphemes: &[Morpheme<'_>],
    entries: &GlossEntries<'d>,
) -> Vec<(usize, OwnErrorDecision)> {
    let units: Vec<Unit> = morphemes
        .iter()
        .zip(&document.tokens)
        .map(|(morpheme, normalized)| Unit {
            pos: UnitPos::of(&normalized.token),
            lemma: &morpheme.lemma,
            word: OnceCell::new(),
        })
        .collect();
    let sentence = Sentence::of(document, morphemes);
    let claims = document
        .tokens
        .iter()
        .filter_map(|normalized| gloss_choice::switched_claim(&normalized.token))
        .collect();
    let glosses = entries.of_tokens(&document.tokens);
    let forms = vec![None; document.tokens.len()];
    let mut choice = Choice { model, dictionary, sentence, units, glosses, claims, forms };
    let mut decisions = Vec::new();
    for at in 0..document.tokens.len() {
        if !choice.sentence.is_open_to_choice(at)
            || gloss_choice::switched_claim(&document.tokens[at].token).is_some()
            || document.sense_predictions.iter().any(|sense| sense.token == at)
        {
            continue;
        }
        let Some(decision) = choice.decide(at) else { continue };
        if decision.verdict == OwnErrorVerdict::Switch {
            choice.accept(at, &decision);
        }
        decisions.push((at, decision));
    }
    decisions
}

pub fn switched<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    entry: EntryRef<'dict>,
) -> EntryRef<'dict> {
    if entry.phrase {
        return entry;
    }
    let Some((key, candidate)) = chosen_switch(token) else { return entry };
    match candidate.form_replacing(&key, &entry) {
        Some(form) => gloss_choice::replaced_entry(dictionary, token, entry, form),
        None => entry,
    }
}

pub fn switched_noun(token: &Token, korean: &str) -> Option<&'static str> {
    let (key, candidate) = chosen_switch(token)?;
    if key.lemma == korean { candidate.noun } else { None }
}

pub(crate) fn switched_predicate(token: &Token) -> Option<&'static str> {
    chosen_switch(token)?.1.predicate
}

pub fn is_switched(token: &Token) -> bool {
    chosen_switch(token).is_some()
}

fn chosen_switch(token: &Token) -> Option<(KeyRow, CandidateRow)> {
    let (decision, model) = (token.mark.own_error?, MODEL.get()?);
    let lemma = gloss_choice::morpheme(token).lemma;
    let names_word =
        model.word_text(decision.word as usize) == gloss_choice::word_lemma(&lemma);
    (decision.verdict == OwnErrorVerdict::Switch && names_word).then(|| {
        let candidate = model.candidate(decision.candidate as usize);
        (model.key(decision.key as usize), candidate.attached(decision.hosts_stem))
    })
}

fn describe(record: &mut Record, model: &'static OwnErrorModel, decision: &OwnErrorDecision) {
    record
        .text("own_word", model.word_text(decision.word as usize))
        .text("own_old", model.key(decision.key as usize).lemma)
        .text("own_new", model.candidate(decision.candidate as usize).lemma)
        .display("own_p_keep", decision.keep_share)
        .display("own_p_best", decision.best_share)
        .text("own_verdict", decision.verdict.name());
}
