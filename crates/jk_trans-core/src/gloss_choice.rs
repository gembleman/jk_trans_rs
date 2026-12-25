use std::borrow::Cow;
use std::cell::OnceCell;
use std::fs::File;
use std::io;
use std::ops::Range;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use jk_trans_text::kana_char::is_katakana_spelling;
use memmap2::Mmap;

use crate::conjugate::{ConjOverride, conjugation_class_is_ambiguous};
use crate::data_table;
use crate::dictionary::{Dictionary, EntryRef};
use crate::fast_hash::HashMap;
use crate::gloss_shape::GlossShape;
use crate::hada_verb;
use crate::kana::sounds_like_transliteration;
use crate::ko_gloss::KoGloss;
use crate::korean_verb;
use crate::lemma::TailKind;
use crate::rewrite::{Rewrite, original_range};
use crate::semantic_class::{self, SemClass};
use crate::sense_choice::Probability;
use crate::table_schema::NOUN_CLASS;
use crate::token::{PosClass, Token, pos};
use crate::transfer::grammar::koto_knower::knower_of_koto;
use crate::transfer::grammar::nominal_chain::reading::sino_word_reading;
use crate::transfer::lexical_passive::lexical_passive_of;
use crate::transfer::lexicon::unchosen_content_word;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use crate::transfer::pattern_trace::{self, Phase, Record};
use crate::verb_government::korean_verb_has_no_object_slot;
use crate::verb_transitivity::is_intransitive_verb;

const MAGIC: &[u8] = b"GLOSSCH2";
const MAGIC_FAMILY: &[u8] = b"GLOSSCH";
const HEADER_BYTES: usize = 36;
const WORD_BYTES: usize = 24;
const CLASS_BYTES: usize = 23;
const CLASS_FLAGS_OFFSET: usize = 22;
const ADVERB_FLAG: u8 = 1;
const UNIT_FLAG: u8 = 2;
const STEM_ONLY_FLAG: u8 = 4;
const FEATURE_BYTES: usize = 8;
const CLASS_INTERCEPT_OFFSET: usize = 18;
const WEIGHT_BYTES: usize = 2;
const RIVAL_BYTES: usize = 4;
const STRING_RIVAL_BIT: u32 = 1 << 31;
const FEATURES_PER_WORD: usize = 64;

const NOUN_LEMMA_COLUMN: usize = 0;
const NOUN_CLASSES_COLUMN: usize = 2;
const NOUN_CLASSES_PER_LEMMA: usize = 2;

const KEY_SEPARATOR: char = '\t';
const LEMMA_GLOSS_SEPARATOR: char = '-';
const EDGE: &str = "<e>";
const NO_PARTICLE: &str = "-";
const SENTENCE_END: &str = "<end>";
const NO_PUNCTUATION: &str = "<none>";
const JOINER: &str = "_";
const FULL_WIDTH_OFFSET: u32 = 0xFEE0;

const DIRECTION_NOUN: &str = "方";

const NOUN_POS: &str = "名詞";
const PRONOUN_POS: &str = "代名詞";
const VERB_POS: &str = "動詞";
const ADJECTIVE_POS: &str = "形容詞";
const SHAPED_POS: &str = "形状詞";
const ADVERB_POS: &str = "副詞";
const PARTICLE_POS: &str = "助詞";
const PUNCTUATION_POS: &str = "補助記号";
const DEPENDENT_POS_SUFFIX: &str = "非自立可能";

const NONE_CLASS: &str = "none";
const NEGATION_LEMMAS: [&str; 2] = ["ず", "ぬ"];
const KOREAN_NEGATIVE_ENDINGS: [&str; 2] = ["없다", "못하다"];
const HADA: &str = "하다";
const KOREAN_LIGHT_ENDINGS: [&str; 2] = [HADA, "되다"];

const WINDOW: [(isize, &str, &str); 6] = [
    (-3, "w-3=", "p-3="),
    (-2, "w-2=", "p-2="),
    (-1, "w-1=", "p-1="),
    (1, "w1=", "p1="),
    (2, "w2=", "p2="),
    (3, "w3=", "p3="),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlossVerdict {
    Switch,
    BelowMargin,
    NeverTarget,
    ProtectedWord,
    Rival,
    AlreadyInSentence,
    AmbiguousConjugation,
    NounOfSuru,
    VoiceOfAuxiliary,
    ObjectWithoutSlot,
    NegatedNegative,
    RepeatsWordBefore,
}

impl GlossVerdict {
    fn name(self) -> &'static str {
        match self {
            Self::Switch => "switch",
            Self::BelowMargin => "below_margin",
            Self::NeverTarget => "never_target",
            Self::ProtectedWord => "protected_word",
            Self::Rival => "rival",
            Self::AlreadyInSentence => "already_in_sentence",
            Self::AmbiguousConjugation => "ambiguous_conjugation",
            Self::NounOfSuru => "noun_of_suru",
            Self::VoiceOfAuxiliary => "voice_of_auxiliary",
            Self::ObjectWithoutSlot => "object_without_slot",
            Self::NegatedNegative => "negated_negative",
            Self::RepeatsWordBefore => "repeats_word_before",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlossDecision {
    word: u32,
    present: u16,
    target: u16,
    present_share: Probability,
    target_share: Probability,
    verdict: GlossVerdict,
}

struct WordRow {
    classes: Range<usize>,
    features: Range<usize>,
    scale: f32,
}

#[derive(Clone, Copy)]
struct ClassRow {
    lemma: &'static str,
    form: &'static str,
    rivals: (usize, usize),
    adverb: bool,
    unit: bool,
    stem_only: bool,
}

struct Counts {
    words: usize,
    classes: usize,
    features: usize,
    weights: usize,
    rivals: usize,
}

pub(crate) fn damaged(section: &str, row: usize) -> String {
    format!("row {row} of the {section} table is broken")
}

struct Offsets {
    words: usize,
    classes: usize,
    features: usize,
    weights: usize,
    rivals: usize,
}

pub struct GlossModel {
    bytes: &'static [u8],
    strings: &'static str,
    offsets: Offsets,
    word_indices: HashMap<&'static str, u32>,
    margin: f32,
    noun_classes: HashMap<&'static str, [Option<&'static str>; NOUN_CLASSES_PER_LEMMA]>,
}

static MODEL: OnceLock<GlossModel> = OnceLock::new();

pub fn installed() -> bool {
    MODEL.get().is_some()
}

pub fn install(model: GlossModel) {
    let _ = MODEL.set(model);
}

pub(crate) fn map_model(path: &Path) -> io::Result<&'static [u8]> {
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Ok(&[]);
    }
    let mapping: &'static Mmap = Box::leak(Box::new(unsafe { Mmap::map(&file) }?));
    Ok(mapping)
}

fn array<const N: usize>(bytes: &[u8], at: usize) -> [u8; N] {
    bytes.get(at..at + N).and_then(|slice| slice.try_into().ok()).unwrap_or([0; N])
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(array(bytes, at))
}

fn u32_at(bytes: &[u8], at: usize) -> usize {
    u32::from_le_bytes(array(bytes, at)) as usize
}

fn f32_at(bytes: &[u8], at: usize) -> f32 {
    f32::from_le_bytes(array(bytes, at))
}

fn noun_class_heads() -> Result<
    HashMap<&'static str, [Option<&'static str>; NOUN_CLASSES_PER_LEMMA]>,
    String,
> {
    let rows = data_table::load_rows(&NOUN_CLASS)?;
    let mut heads = HashMap::default();
    for row in &rows {
        let mut classes = row.cell(NOUN_CLASSES_COLUMN).split(',').filter(|name| !name.is_empty());
        let first_two = [classes.next(), classes.next()];
        if first_two[0].is_some() {
            heads.insert(row.cell(NOUN_LEMMA_COLUMN), first_two);
        }
    }
    Ok(heads)
}

impl GlossModel {
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = map_model(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(bytes).map_err(|reason| format!("{}: {reason}", path.display()))
    }

    fn parse(bytes: &'static [u8]) -> Result<Self, String> {
        if bytes.len() >= HEADER_BYTES && bytes.starts_with(MAGIC_FAMILY) && !bytes.starts_with(MAGIC) {
            return Err("old-format model. rebuild the GLOSSCH2 model".to_string());
        }
        if bytes.len() < HEADER_BYTES || !bytes.starts_with(MAGIC) {
            return Err("not a GLOSSCH2 header".to_string());
        }
        let counts: [usize; 6] = std::array::from_fn(|index| u32_at(bytes, MAGIC.len() + 4 * index));
        let [word_count, class_count, feature_count, weight_count, rival_count, string_bytes] = counts;
        let margin = f32_at(bytes, MAGIC.len() + 4 * counts.len());
        let words = HEADER_BYTES;
        let classes = words + word_count * WORD_BYTES;
        let features = classes + class_count * CLASS_BYTES;
        let weights = features + (feature_count + 1) * FEATURE_BYTES;
        let rivals = weights + weight_count * WEIGHT_BYTES;
        let strings = rivals + rival_count * RIVAL_BYTES;
        if strings + string_bytes != bytes.len() {
            let expected = strings + string_bytes;
            return Err(format!("size differs from the header (expected {expected}, got {})", bytes.len()));
        }
        if !margin.is_finite() {
            return Err("margin value is not a number".to_string());
        }
        let (bytes, strings) = bytes.split_at(strings);
        let strings = simdutf8::basic::from_utf8(strings)
            .map_err(|_| "string section is not UTF-8".to_string())?;
        let offsets = Offsets { words, classes, features, weights, rivals };
        let counts = Counts {
            words: word_count,
            classes: class_count,
            features: feature_count,
            weights: weight_count,
            rivals: rival_count,
        };
        let word_indices = word_indices(bytes, strings, words, word_count);
        let noun_classes = noun_class_heads()?;
        let model = Self { bytes, strings, offsets, word_indices, margin, noun_classes };
        model.check(&counts)?;
        Ok(model)
    }

    fn check(&self, counts: &Counts) -> Result<(), String> {
        self.check_words(counts)?;
        self.check_classes(counts)?;
        self.check_features(counts)?;
        self.check_word_weights(counts)?;
        self.check_rivals(counts)
    }

    fn holds_string(&self, offset: usize, length: usize) -> bool {
        self.strings.get(offset..offset + length).is_some()
    }

    fn check_words(&self, counts: &Counts) -> Result<(), String> {
        for word in 0..counts.words {
            let at = self.offsets.words + word * WORD_BYTES;
            let key_length = usize::from(u16_at(&self.bytes, at + 4));
            let row = self.word(word);
            let sound = self.holds_string(u32_at(&self.bytes, at), key_length)
                && row.classes.end <= counts.classes
                && row.features.end <= counts.features
                && row.scale.is_finite();
            if !sound {
                return Err(damaged("word", word));
            }
        }
        Ok(())
    }

    fn check_classes(&self, counts: &Counts) -> Result<(), String> {
        for class in 0..counts.classes {
            let at = self.offsets.classes + class * CLASS_BYTES;
            let lemma_length = usize::from(u16_at(&self.bytes, at + 4));
            let form_length = usize::from(u16_at(&self.bytes, at + 10));
            let rivals_end = u32_at(&self.bytes, at + 12) + usize::from(u16_at(&self.bytes, at + 16));
            let sound = self.holds_string(u32_at(&self.bytes, at), lemma_length)
                && self.holds_string(u32_at(&self.bytes, at + 6), form_length)
                && rivals_end <= counts.rivals
                && f32_at(&self.bytes, at + 18).is_finite()
                && array::<1>(&self.bytes, at + CLASS_FLAGS_OFFSET)[0] <= ADVERB_FLAG | UNIT_FLAG | STEM_ONLY_FLAG;
            if !sound {
                return Err(damaged("sense", class));
            }
        }
        Ok(())
    }

    fn check_features(&self, counts: &Counts) -> Result<(), String> {
        let first_weight_of = |&[_, _, _, _, a, b, c, d]: &[u8; FEATURE_BYTES]| u32::from_le_bytes([a, b, c, d]);
        let rows = self.feature_rows(&(0..counts.features + 1));
        let falls = rows.iter().zip(rows.iter().skip(1))
            .map(|(row, next)| u32::from(first_weight_of(row) > first_weight_of(next)))
            .sum::<u32>();
        if falls == 0 && self.first_weight(counts.features) == counts.weights {
            return Ok(());
        }
        let mut previous = 0;
        let broken = rows.iter().map(first_weight_of).position(|first| {
            let falls = first < previous;
            previous = first;
            falls || first as usize > counts.weights
        });
        Err(damaged("feature", broken.unwrap_or(counts.features)))
    }

    fn check_word_weights(&self, counts: &Counts) -> Result<(), String> {
        let hash_of = |&[a, b, c, d, ..]: &[u8; FEATURE_BYTES]| u32::from_le_bytes([a, b, c, d]);
        for word in 0..counts.words {
            let row = self.word(word);
            let rows = self.feature_rows(&row.features);
            let out_of_order = rows.iter().zip(rows.iter().skip(1))
                .map(|(row, next)| u32::from(hash_of(row) >= hash_of(next)))
                .sum::<u32>();
            let first = self.first_weight(row.features.start);
            let end = self.first_weight(row.features.end);
            let weights = self.weights_between(first, end);
            let highest = weights.iter().fold(0, |highest, &[class, _]| class.max(highest));
            let foreign = !weights.is_empty() && usize::from(highest) >= row.classes.len();
            if out_of_order != 0 || foreign {
                return Err(damaged("weight", word));
            }
        }
        Ok(())
    }

    fn check_rivals(&self, counts: &Counts) -> Result<(), String> {
        let last_terminator = self.strings.rfind('\0');
        for rival in 0..counts.rivals {
            let entry = self.rival_entry(rival);
            let sound = if entry & STRING_RIVAL_BIT == 0 {
                (entry as usize) < counts.words
            } else {
                let from = (entry & !STRING_RIVAL_BIT) as usize;
                self.strings.is_char_boundary(from) && last_terminator.is_some_and(|last| from <= last)
            };
            if !sound {
                return Err(damaged("competitor", rival));
            }
        }
        Ok(())
    }

    fn string(&'static self, offset: usize, length: usize) -> &'static str {
        self.strings.get(offset..offset + length).unwrap_or("")
    }

    fn word_key(&'static self, word: usize) -> &'static str {
        let at = self.offsets.words + word * WORD_BYTES;
        self.string(u32_at(&self.bytes, at), usize::from(u16_at(&self.bytes, at + 4)))
    }

    fn find_word(&self, key: &str) -> Option<usize> {
        self.word_indices.get(key).map(|&word| word as usize)
    }

    fn word(&self, word: usize) -> WordRow {
        let at = self.offsets.words + word * WORD_BYTES;
        let class_count = usize::from(u16_at(&self.bytes, at + 6));
        let first_class = u32_at(&self.bytes, at + 8);
        let first_feature = u32_at(&self.bytes, at + 12);
        let feature_count = u32_at(&self.bytes, at + 16);
        WordRow {
            classes: first_class..first_class + class_count,
            features: first_feature..first_feature + feature_count,
            scale: f32_at(&self.bytes, at + 20),
        }
    }

    fn class(&'static self, class: usize) -> ClassRow {
        let at = self.offsets.classes + class * CLASS_BYTES;
        let lemma = self.string(u32_at(&self.bytes, at), usize::from(u16_at(&self.bytes, at + 4)));
        let form = self.string(u32_at(&self.bytes, at + 6), usize::from(u16_at(&self.bytes, at + 10)));
        let rivals = (u32_at(&self.bytes, at + 12), usize::from(u16_at(&self.bytes, at + 16)));
        let flags = array::<1>(&self.bytes, at + CLASS_FLAGS_OFFSET)[0];
        ClassRow {
            lemma,
            form,
            rivals,
            adverb: flags & ADVERB_FLAG != 0,
            unit: flags & UNIT_FLAG != 0,
            stem_only: flags & STEM_ONLY_FLAG != 0 && form == lemma,
        }
    }

    fn classes_of_noun(&self, lemma: &str) -> impl Iterator<Item = &'static str> + '_ {
        self.noun_classes.get(lemma).into_iter().flatten().flatten().copied()
    }

    fn intercept(&self, class: usize) -> f32 {
        f32_at(&self.bytes, self.offsets.classes + class * CLASS_BYTES + CLASS_INTERCEPT_OFFSET)
    }

    fn rival_entry(&self, rival: usize) -> u32 {
        u32::from_le_bytes(array(&self.bytes, self.offsets.rivals + rival * RIVAL_BYTES))
    }

    fn rival_key(&'static self, rival: usize) -> &'static str {
        let entry = self.rival_entry(rival);
        if entry & STRING_RIVAL_BIT == 0 {
            return self.word_key(entry as usize);
        }
        let from = (entry & !STRING_RIVAL_BIT) as usize;
        self.strings.get(from..).and_then(|rest| rest.split('\0').next()).unwrap_or("")
    }

    fn first_weight(&self, row: usize) -> usize {
        u32_at(&self.bytes, self.offsets.features + row * FEATURE_BYTES + 4)
    }

    fn feature_rows(&self, rows: &Range<usize>) -> &[[u8; FEATURE_BYTES]] {
        let from = self.offsets.features + rows.start * FEATURE_BYTES;
        let to = self.offsets.features + rows.end * FEATURE_BYTES;
        self.bytes.get(from..to).unwrap_or_default().as_chunks().0
    }

    fn weights_between(&self, first: usize, end: usize) -> &[[u8; WEIGHT_BYTES]] {
        let from = self.offsets.weights + first * WEIGHT_BYTES;
        let to = self.offsets.weights + end * WEIGHT_BYTES;
        self.bytes.get(from..to).unwrap_or_default().as_chunks().0
    }

    fn probabilities(&'static self, word: &WordRow, mut features: Vec<u32>) -> Vec<f64> {
        let mut scores: Vec<f64> =
            word.classes.clone().map(|class| f64::from(self.intercept(class))).collect();
        let scale = f64::from(word.scale);
        let rows = self.feature_rows(&word.features);
        features.retain_mut(|value| {
            let found = row_of(rows, *value);
            *value = found.unwrap_or(0) as u32;
            found.is_some()
        });
        features.sort_unstable();
        features.dedup();
        for local in features {
            let row = word.features.start + local as usize;
            let (first, end) = (self.first_weight(row), self.first_weight(row + 1));
            for &[class, value] in self.weights_between(first, end) {
                if let Some(score) = scores.get_mut(usize::from(class)) {
                    *score += f64::from(value as i8) * scale;
                }
            }
        }
        softmax(scores)
    }

    fn claim(&'static self, word: usize, (present, target): (u16, u16)) -> Claim {
        let row = self.word(word);
        let key = self.word_key(word);
        let lemma = key.split_once(KEY_SEPARATOR).map_or(key, |(lemma, _)| lemma);
        let present = self.local_class(&row, present).lemma;
        Claim::new(lemma, present, self.local_class(&row, target).lemma)
    }

    fn class_of(&'static self, word: &WordRow, korean: &str) -> Option<usize> {
        let classes = || word.classes.clone().map(|class| self.class(class)).enumerate();
        classes()
            .find(|(_, class)| !class.form.is_empty() && class.form == korean)
            .or_else(|| classes().find(|(_, class)| is_korean_lemma_of(class.lemma, korean)))
            .map(|(local, _)| local)
    }

    fn local_class(&'static self, word: &WordRow, local: u16) -> ClassRow {
        self.class(word.classes.start + usize::from(local))
    }

    fn has_target_besides(&'static self, word: &WordRow, present: Option<usize>) -> bool {
        word.classes
            .clone()
            .enumerate()
            .any(|(local, class)| Some(local) != present && self.class(class).is_target())
    }
}

impl ClassRow {
    fn is_target(&self) -> bool {
        self.lemma != NONE_CLASS && !self.form.is_empty() && !is_protected(self.lemma) && !is_rule_decided(self.form)
    }
}

pub(crate) fn is_rule_decided(form: &str) -> bool {
    semantic_class::has(form, SemClass::RuleDecidedKorean)
}

fn is_protected(lemma: &str) -> bool {
    semantic_class::has(lemma, SemClass::GlossProtectedKorean)
}

fn word_indices(
    bytes: &[u8],
    strings: &'static str,
    words: usize,
    count: usize,
) -> HashMap<&'static str, u32> {
    (0..count)
        .filter_map(|word| {
            let at = words + word * WORD_BYTES;
            let (from, length) = (u32_at(bytes, at), usize::from(u16_at(bytes, at + 4)));
            strings.get(from..from + length).map(|key| (key, word as u32))
        })
        .collect()
}

fn row_hash(row: &[u8; FEATURE_BYTES]) -> u32 {
    u32::from_le_bytes([row[0], row[1], row[2], row[3]])
}

fn row_of(rows: &[[u8; FEATURE_BYTES]], hash: u32) -> Option<usize> {
    let count = rows.len();
    if count == 0 {
        return None;
    }
    let spread = |span: i64| (span * count as i64) >> u32::BITS;
    let hash_at = |at: usize| row_hash(&rows[at]);
    let first = spread(i64::from(hash));
    let missed = i64::from(hash) - i64::from(hash_at(first as usize));
    let mut at = (first + spread(missed)).clamp(0, count as i64 - 1) as usize;
    if hash_at(at) < hash {
        while at + 1 < count && hash_at(at + 1) <= hash {
            at += 1;
        }
    } else {
        while at > 0 && hash_at(at) > hash {
            at -= 1;
        }
    }
    (hash_at(at) == hash).then_some(at)
}

fn softmax(mut scores: Vec<f64>) -> Vec<f64> {
    let highest = scores.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    scores.iter_mut().for_each(|score| *score = (*score - highest).exp());
    let total: f64 = scores.iter().sum();
    scores.iter_mut().for_each(|score| *score /= total);
    scores
}

pub(crate) fn is_korean_lemma_of(lemma: &str, korean: &str) -> bool {
    korean == lemma
        || KOREAN_LIGHT_ENDINGS.iter().any(|ending| korean.strip_suffix(ending) == Some(lemma))
}

pub(crate) fn contains_head(lemma: &str, head: &str) -> bool {
    lemma != head && !head.is_empty() && lemma.ends_with(head)
}

pub(crate) struct Morpheme<'a> {
    pub(crate) lemma: Cow<'a, str>,
    pub(crate) pos: &'a str,
}

fn unidic_spelling(lemma: &str) -> Cow<'_, str> {
    if !lemma.is_empty() && lemma.chars().all(|character| character.is_ascii_graphic()) {
        let widen = |character: char| {
            char::from_u32(u32::from(character) + FULL_WIDTH_OFFSET).unwrap_or(character)
        };
        Cow::Owned(lemma.chars().map(widen).collect())
    } else if lemma.contains(' ') {
        Cow::Owned(lemma.replace(' ', JOINER))
    } else {
        Cow::Borrowed(lemma)
    }
}

pub(crate) fn morpheme(token: &Token) -> Morpheme<'_> {
    morpheme_of(token.lemma.as_str(), token.pos.as_str())
}

fn morpheme_of<'a>(lemma: &'a str, pos: &'a str) -> Morpheme<'a> {
    let lemma = unidic_spelling(lemma);
    let pos = pos.split(LEMMA_GLOSS_SEPARATOR).next().unwrap_or_default();
    Morpheme { lemma, pos }
}

pub(crate) fn word_lemma(lemma: &str) -> &str {
    let mut characters = lemma.char_indices();
    characters.next();
    characters
        .find(|&(_, character)| character == LEMMA_GLOSS_SEPARATOR)
        .map_or(lemma, |(at, _)| &lemma[..at])
}

fn key_of(morpheme: &Morpheme<'_>, key: &mut String) {
    key.clear();
    key.push_str(word_lemma(&morpheme.lemma));
    key.push(KEY_SEPARATOR);
    key.push_str(morpheme.pos);
}

fn matches_key(morpheme: &Morpheme<'_>, key: &str) -> bool {
    key.split_once(KEY_SEPARATOR)
        .is_some_and(|(lemma, pos)| morpheme.pos == pos && word_lemma(&morpheme.lemma) == lemma)
}

fn is_content_pos(pos: &str) -> bool {
    matches!(pos, NOUN_POS | VERB_POS | ADJECTIVE_POS | SHAPED_POS | ADVERB_POS)
}

const COOKED_MEAL: &str = "밥";

fn names_hada_verb(korean: &str) -> bool {
    let noun = korean.strip_suffix(HADA).unwrap_or(korean);
    let head = noun.rsplit(' ').next().unwrap_or(noun);
    hada_verb::is_hada_verb(noun) || hada_verb::is_hada_verb(head)
}

fn is_noun_like(pos: &str) -> bool {
    matches!(pos, NOUN_POS | PRONOUN_POS)
}

struct FeatureSet {
    hashes: Vec<u32>,
}

#[derive(Default)]
struct MorphemeFeatures {
    nearest_noun: OnceCell<Vec<u32>>,
    noun_by_particle: OnceCell<Vec<u32>>,
    noun_after: OnceCell<Vec<u32>>,
    follower: OnceCell<u32>,
}

#[derive(Default)]
struct SharedFeatures {
    morphemes: OnceCell<Box<[MorphemeFeatures]>>,
    ending: OnceCell<Vec<u32>>,
}

impl SharedFeatures {
    fn of_morphemes(&self, count: usize) -> &[MorphemeFeatures] {
        self.morphemes.get_or_init(|| (0..count).map(|_| MorphemeFeatures::default()).collect())
    }
}

impl FeatureSet {
    fn new() -> Self {
        Self { hashes: Vec::with_capacity(FEATURES_PER_WORD) }
    }

    fn hash_of(parts: &[&str]) -> u32 {
        let mut hasher = crc32fast::Hasher::new();
        parts.iter().for_each(|part| hasher.update(part.as_bytes()));
        hasher.finalize()
    }

    fn add(&mut self, parts: &[&str]) {
        self.hashes.push(Self::hash_of(parts));
    }

    fn add_shared(&mut self, shared: &OnceCell<Vec<u32>>, build: impl FnOnce(&mut Self)) {
        let hashes = shared.get_or_init(|| {
            let mut own = Self { hashes: Vec::new() };
            build(&mut own);
            own.hashes
        });
        self.hashes.extend_from_slice(hashes);
    }

    fn add_joined<'a>(&mut self, prefix: &str, words: impl Iterator<Item = &'a str>) {
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(prefix.as_bytes());
        for (index, word) in words.enumerate() {
            if index > 0 {
                hasher.update(JOINER.as_bytes());
            }
            hasher.update(word.as_bytes());
        }
        self.hashes.push(hasher.finalize());
    }

}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Marker {
    Copula,
    Topic,
    Particle,
}

pub(crate) struct Sentence<'a> {
    pub(crate) morphemes: &'a [Morpheme<'a>],
    pub(crate) tokens: &'a [NormalizedToken],
    pub(crate) original: &'a str,
    pub(crate) rewrites: &'a [Rewrite],
}

impl<'a> Sentence<'a> {
    pub(crate) fn of(document: &'a NormalizedDocument, morphemes: &'a [Morpheme<'a>]) -> Self {
        let original = document.original_source();
        Self { morphemes, tokens: &document.tokens, original, rewrites: &document.rewrites }
    }

    fn lemma(&self, at: usize) -> Option<&'a str> {
        self.morphemes.get(at).map(|morpheme| &*morpheme.lemma)
    }

    fn pos(&self, at: usize) -> &'a str {
        self.morphemes.get(at).map_or("", |morpheme| morpheme.pos)
    }

    fn lemma_or_edge(&self, at: Option<usize>) -> &'a str {
        at.and_then(|at| self.lemma(at)).unwrap_or(EDGE)
    }

    fn particle_after(&self, at: usize) -> &'a str {
        let next = at + 1;
        if self.pos(next) == PARTICLE_POS { self.lemma(next).unwrap_or(NO_PARTICLE) } else { NO_PARTICLE }
    }

    pub(crate) fn marker_after(&self, at: usize) -> Option<Marker> {
        let next = self.tokens.get(at + 1).filter(|_| is_noun_like(self.pos(at)))?;
        if next.token.is_lemma(pos::PARTICLE, "は") {
            Some(Marker::Topic)
        } else if next.token.is(pos::PARTICLE) {
            Some(Marker::Particle)
        } else {
            let copula = next.token.is_lemma(pos::AUX_VERB, "だ")
                || next.token.is_lemma(pos::AUX_VERB, "です");
            copula.then_some(Marker::Copula)
        }
    }

    fn follows_number(&self, at: usize) -> bool {
        at.checked_sub(1)
            .and_then(|before| self.tokens.get(before))
            .is_some_and(|before| before.token.is(pos::NOUN_NUMERAL))
    }

    pub(crate) fn genitive_head(&self, at: usize) -> Option<usize> {
        let (link, head) = (at + 1, at + 2);
        let is_genitive = is_noun_like(self.pos(at))
            && is_noun_like(self.pos(head))
            && self.lemma(head) != Some(DIRECTION_NOUN)
            && self.tokens[link].token.is_lemma(pos::PARTICLE, "の");
        is_genitive.then_some(head)
    }

    pub(crate) fn takes_marker(&self, at: usize) -> bool {
        self.marker_after(at).is_some()
    }

    fn is_modified_noun(&self, at: usize) -> bool {
        is_noun_like(self.pos(at))
            && at.checked_sub(1).and_then(|before| self.tokens.get(before)).is_some_and(|before| {
                before.token.is(pos::ADNOMINAL) || before.token.is_plain_adnominal_da()
            })
    }

    fn surface_and_following(&self, at: usize) -> (&'a str, &'a str) {
        let range = original_range(self.rewrites, self.tokens[at].source_range.clone());
        let surface = self.original.get(range.clone()).unwrap_or("");
        let rest = self.original.get(range.end..).unwrap_or("");
        let end = rest.char_indices().nth(2).map_or(rest.len(), |(end, _)| end);
        (surface, &rest[..end])
    }

    fn features(&self, model: &GlossModel, shared: &SharedFeatures, at: usize) -> Vec<u32> {
        let mut set = FeatureSet::new();
        let morphemes = shared.of_morphemes(self.morphemes.len());
        self.surface_features(&mut set, at);
        self.window_features(&mut set, at);
        let clause = self.clause_of(at);
        self.following_features(&mut set, morphemes, at, clause.end);
        self.noun_features(&mut set, model, morphemes, at, &clause);
        self.head_features(&mut set, at, clause.end);
        set.add_shared(&shared.ending, |set| self.ending_features(set));
        set.hashes
    }

    fn surface_features(&self, set: &mut FeatureSet, at: usize) {
        let (surface, following) = self.surface_and_following(at);
        set.add(&["sf=", surface]);
        set.add(&["sf2=", following]);
    }

    fn window_features(&self, set: &mut FeatureSet, at: usize) {
        for (offset, lemma_key, pos_key) in WINDOW {
            match at.checked_add_signed(offset).filter(|&other| other < self.morphemes.len()) {
                Some(other) => {
                    set.add(&[lemma_key, &self.morphemes[other].lemma]);
                    set.add(&[pos_key, self.pos(other)]);
                }
                None => set.add(&[lemma_key, EDGE]),
            }
        }
        let before_two = self.lemma_or_edge(at.checked_sub(2));
        let before = self.lemma_or_edge(at.checked_sub(1));
        let after = self.lemma_or_edge(Some(at + 1));
        let after_two = self.lemma_or_edge(Some(at + 2));
        set.add(&["b2=", before_two, JOINER, before]);
        set.add(&["a2=", after, JOINER, after_two]);
        set.add(&["b1a1=", before, JOINER, after]);
    }

    fn clause_of(&self, at: usize) -> Range<usize> {
        let is_boundary = |other: &Morpheme<'_>| other.pos == PUNCTUATION_POS;
        let start = self.morphemes[..at].iter().rposition(is_boundary).map_or(0, |found| found + 1);
        let end = self.morphemes[at + 1..]
            .iter()
            .position(is_boundary)
            .map_or(self.morphemes.len(), |found| at + 1 + found);
        start..end
    }

    fn following_features(
        &self,
        set: &mut FeatureSet,
        shared: &[MorphemeFeatures],
        at: usize,
        clause_end: usize,
    ) {
        let followers = at + 1..clause_end.min(at + 7);
        set.hashes.extend(followers.clone().map(|other| {
            let hash = || FeatureSet::hash_of(&["fl=", &self.morphemes[other].lemma]);
            *shared[other].follower.get_or_init(hash)
        }));
        let lemmas = || self.morphemes[followers.clone()].iter().map(|found| found.lemma.as_ref());
        set.add_joined("f2=", lemmas().take(2));
        set.add_joined("f4=", lemmas().take(4));
        set.add(&["bnd=", self.lemma(clause_end).unwrap_or(SENTENCE_END)]);
    }

    fn noun_features(
        &self,
        set: &mut FeatureSet,
        model: &GlossModel,
        shared: &[MorphemeFeatures],
        at: usize,
        clause: &Range<usize>,
    ) {
        let mut seen: Vec<&str> = Vec::new();
        let mut near = false;
        for other in (clause.start..at).rev() {
            if !is_noun_like(self.pos(other)) {
                continue;
            }
            if !near {
                near = true;
                set.add_shared(&shared[other].nearest_noun, |set| {
                    self.nearest_noun_features(set, model, other)
                });
            }
            let particle = self.particle_after(other);
            if particle != NO_PARTICLE && !seen.contains(&particle) {
                seen.push(particle);
                set.add_shared(&shared[other].noun_by_particle, |set| {
                    self.particle_noun_features(set, model, other)
                });
            }
        }
        if !near {
            set.add(&["nn=<none>"]);
        }
        if let Some(other) = (at + 1..clause.end).find(|&other| is_noun_like(self.pos(other))) {
            set.add_shared(&shared[other].noun_after, |set| {
                self.following_noun_features(set, model, other)
            });
        }
    }

    fn nearest_noun_features(&self, set: &mut FeatureSet, model: &GlossModel, other: usize) {
        let lemma = self.morphemes[other].lemma.as_ref();
        let particle = self.particle_after(other);
        set.add(&["nn=", lemma, JOINER, particle]);
        set.add(&["nnl=", lemma]);
        set.add(&["nnp=", particle]);
        for class in model.classes_of_noun(lemma) {
            set.add(&["nnc=", class]);
            set.add(&["nncp=", class, JOINER, particle]);
        }
    }

    fn particle_noun_features(&self, set: &mut FeatureSet, model: &GlossModel, other: usize) {
        let lemma = self.morphemes[other].lemma.as_ref();
        let particle = self.particle_after(other);
        set.add(&["np[", particle, "]=", lemma]);
        for class in model.classes_of_noun(lemma) {
            set.add(&["npc[", particle, "]=", class]);
        }
    }

    fn following_noun_features(&self, set: &mut FeatureSet, model: &GlossModel, other: usize) {
        let lemma = self.morphemes[other].lemma.as_ref();
        set.add(&["an=", lemma]);
        set.add(&["anp=", lemma, JOINER, self.particle_after(other)]);
        for class in model.classes_of_noun(lemma) {
            set.add(&["anc=", class]);
        }
    }

    fn head_features(&self, set: &mut FeatureSet, at: usize, clause_end: usize) {
        let own = self.particle_after(at);
        set.add(&["own=", own]);
        let predicate = |other: &usize| {
            matches!(self.pos(*other), VERB_POS | ADJECTIVE_POS | SHAPED_POS)
        };
        if let Some(other) = (at + 1..clause_end).find(predicate) {
            let lemma = self.morphemes[other].lemma.as_ref();
            set.add(&["head=", lemma]);
            set.add(&["ownhead=", own, JOINER, lemma]);
        }
    }

    fn ending_features(&self, set: &mut FeatureSet) {
        let mut backwards = self
            .morphemes
            .iter()
            .rev()
            .filter(|morpheme| morpheme.pos != PUNCTUATION_POS)
            .map(|morpheme| morpheme.lemma.as_ref());
        let last = backwards.next();
        set.add(&["end1=", last.unwrap_or("")]);
        set.add_joined("end2=", backwards.next().into_iter().chain(last));
        let punctuation = self
            .morphemes
            .last()
            .filter(|morpheme| morpheme.pos == PUNCTUATION_POS)
            .map_or(NO_PUNCTUATION, |morpheme| morpheme.lemma.as_ref());
        set.add(&["punct=", punctuation]);
    }

    fn follows_te_as_dependent(&self, at: usize) -> bool {
        let token = &self.tokens[at].token;
        at > 0
            && self.tokens[at - 1].token.is(pos::CONJUNCTIVE_PARTICLE)
            && token.pos.as_str().ends_with(DEPENDENT_POS_SUFFIX)
    }

    pub(crate) fn is_open_to_choice(&self, at: usize) -> bool {
        let token = &self.tokens[at].token;
        is_content_pos(self.pos(at))
            && token.lemma.tail_kind() == TailKind::None
            && !token.mark.collocation
            && !self.follows_te_as_dependent(at)
            && !self.is_manner_of_suru(at)
    }

    fn repeats_word_before(&self, at: usize, present: &str, chosen: &str) -> bool {
        let Some(before) = at.checked_sub(1).map(|before| &self.tokens[before]) else { return false };
        let joined = &self.tokens[at];
        before.source_range.end == joined.source_range.start
            && is_katakana_spelling(joined.token.surface.as_ref())
            && is_katakana_spelling(before.token.surface.as_ref())
            && chosen.strip_suffix(present).is_some_and(|added| {
                added.chars().count() > 1 && sounds_like_transliteration(added, before.token.surface.as_ref())
            })
    }

    fn is_negated_predicate(&self, at: usize) -> bool {
        self.tokens[at + 1..]
            .iter()
            .map(|next| &next.token)
            .take_while(|next| next.is(pos::AUX_VERB) || next.is_nai_adjective())
            .any(says_not)
    }

    fn is_manner_of_suru(&self, at: usize) -> bool {
        let token = &self.tokens[at].token;
        token.is(pos::ADVERB)
            && semantic_class::has_base(&token.lemma, SemClass::SuruMannerAdverb)
            && self.precedes_suru(at)
    }

    fn restates_bound_neighbor(&self, at: usize, old: &str, new: &str) -> bool {
        let reading_of = |index: usize, class: PosClass| {
            let token = &self.tokens.get(index)?.token;
            token.is(class).then(|| sino_word_reading(&token.surface))?
        };
        if !self.tokens[at].token.is(pos::NOUN) {
            return false;
        }
        let prefix = at.checked_sub(1).and_then(|index| reading_of(index, pos::PREFIX));
        let suffix = reading_of(at + 1, pos::SUFFIX);
        prefix.is_some_and(|reading| new.starts_with(&reading) && !old.starts_with(&reading))
            || suffix.is_some_and(|reading| new == reading)
    }

    fn precedes_suru(&self, at: usize) -> bool {
        self.tokens.get(at + 1).is_some_and(|next| next.token.is_lemma(pos::VERB, "為る"))
    }

    pub(crate) fn hosts_stem(&self, at: usize) -> bool {
        self.tokens.get(at + 1).is_some_and(|next| {
            next.token.is(pos::VERB)
                && semantic_class::has_base(&next.token.lemma, SemClass::StemHostVerb)
        })
    }

    fn precedes_passive_aux(&self, at: usize) -> bool {
        self.tokens.get(at + 1).is_some_and(|next| next.token.is_passive_aux())
    }

    fn precedes_marked_suru(&self, at: usize) -> bool {
        self.tokens
            .get(at + 1)
            .is_some_and(|next| next.token.is(pos::PARTICLE) && matches!(next.token.surface.as_ref(), "を" | "も" | "は"))
            && self.precedes_suru(at + 1)
    }

    pub(crate) fn breaks_suru_verb(&self, at: usize, present: &str, form: &str) -> bool {
        let suru_verb = (is_noun_like(self.pos(at)) || self.pos(at) == SHAPED_POS)
            && (self.precedes_suru(at)
                || form == COOKED_MEAL && self.precedes_marked_suru(at)
                || self.tokens.get(at + 1).is_some_and(|next| {
                    next.token.is_lemma(pos::VERB, "出来る")
                        || next.token.is(pos::SUFFIX_NOMINAL) && next.token.surface.as_ref() == "中"
                }));
        suru_verb && names_hada_verb(present) && !names_hada_verb(form)
    }

    pub(crate) fn leaves_object_without_slot(&self, at: usize, present: &str, form: &str) -> bool {
        self.pos(at) == VERB_POS
            && !korean_verb_has_no_object_slot(present)
            && korean_verb_has_no_object_slot(form)
            && !self.voice_aux_frees_object(at, present, form)
            && (self.governs_object(at) || self.knows_a_named_thing(at))
    }

    fn voice_aux_frees_object(&self, at: usize, present: &str, form: &str) -> bool {
        self.precedes_passive_aux(at) && is_affixed_passive(present, form)
            || self.tokens.get(at + 1).is_some_and(|next| next.token.is_causative_aux())
    }

    fn knows_a_named_thing(&self, at: usize) -> bool {
        let knows = self.lemma(at).is_some_and(|lemma| {
            semantic_class::has(lemma, SemClass::UnderstandKnowVerb)
                && semantic_class::has(lemma, SemClass::GaPotentialVerb)
        });
        let Some(koto) = at.checked_sub(2).filter(|_| knows) else { return false };
        self.lemma(koto) == Some("事")
            && self.tokens[koto + 1].token.is_surface(pos::CASE_PARTICLE, "が")
            && (!self.states_a_fact(koto) || self.is_known_by_a_person(koto))
    }

    fn is_known_by_a_person(&self, koto: usize) -> bool {
        knower_of_koto(|at| self.tokens.get(at).map(|normalized| &normalized.token), koto).is_some()
    }

    fn states_a_fact(&self, koto: usize) -> bool {
        let marks_argument = |before: &NormalizedToken| {
            before.token.is(pos::PARTICLE)
                && matches!(before.token.surface.as_ref(), "が" | "は" | "を" | "に")
        };
        let closes_clause = |at: usize| {
            let mark = &self.tokens[at].token;
            (mark.is(pos::PERIOD) || mark.is(pos::COMMA))
                && !self.tokens[at + 1].token.is(pos::NOUN_NUMERAL)
        };
        let start = (0..koto).rev().find(|&at| closes_clause(at)).map_or(0, |at| at + 1);
        let before_pause = start.checked_sub(2).map(|last| &self.tokens[last]);
        self.tokens[start..koto].iter().chain(before_pause).any(marks_argument)
    }

    fn governs_object(&self, at: usize) -> bool {
        if self.lemma(at).is_some_and(is_intransitive_verb) {
            return false;
        }
        self.tokens[self.clause_of(at).start..at]
            .iter()
            .rev()
            .map(|before| &before.token)
            .take_while(|before| !before.is(pos::VERB) && !before.is(pos::ADJECTIVE))
            .any(|before| before.is_surface(pos::CASE_PARTICLE, "を"))
    }
}

pub(crate) struct GlossEntries<'d> {
    dictionary: &'d Dictionary,
    entries: Vec<OnceCell<Option<EntryRef<'d>>>>,
}

impl<'d> GlossEntries<'d> {
    fn new(dictionary: &'d Dictionary, count: usize) -> Self {
        Self { dictionary, entries: vec![OnceCell::new(); count] }
    }

    pub(crate) fn of_tokens<'a>(&'a self, tokens: &'a [NormalizedToken]) -> TokenGlosses<'a, 'd> {
        TokenGlosses { dictionary: self.dictionary, tokens, entries: &self.entries }
    }
}

pub(crate) struct TokenGlosses<'a, 'd> {
    dictionary: &'d Dictionary,
    tokens: &'a [NormalizedToken],
    entries: &'a [OnceCell<Option<EntryRef<'d>>>],
}

impl<'d> TokenGlosses<'_, 'd> {
    pub(crate) fn of(&self, at: usize) -> Option<EntryRef<'d>> {
        *self.entries[at].get_or_init(|| {
            unchosen_content_word(self.dictionary, &self.tokens[at].token)
                .filter(|entry| !entry.phrase)
        })
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Claim {
    word: &'static str,
    present: &'static str,
    chosen: &'static str,
}

impl Claim {
    pub(crate) fn new(word: &'static str, present: &'static str, chosen: &'static str) -> Self {
        Self { word, present, chosen }
    }

    pub(crate) fn bars(self, other: Self) -> bool {
        self.chosen == other.chosen && (self.word, self.present) != (other.word, other.present)
    }
}

struct Choice<'a, 'd> {
    model: &'static GlossModel,
    dictionary: &'d Dictionary,
    sentence: Sentence<'a>,
    glosses: TokenGlosses<'a, 'd>,
    shared: SharedFeatures,
}

impl Choice<'_, '_> {
    fn decide(&self, at: usize, key: &str, accepted: &[Claim]) -> Option<GlossDecision> {
        let word = self.model.find_word(key)?;
        pattern_trace::record(|record| self.trace_scores(record, at, word));
        let row = self.model.word(word);
        if !self.model.has_target_besides(&row, None) {
            return None;
        }
        let present = self.model.class_of(&row, self.glosses.of(at)?.korean)?;
        if is_protected(self.model.local_class(&row, present as u16).lemma)
            || !self.model.has_target_besides(&row, Some(present))
        {
            return None;
        }
        let shares = self.model.probabilities(&row, self.sentence.features(self.model, &self.shared, at));
        let marked = self.sentence.takes_marker(at) || self.sentence.is_modified_noun(at);
        let counted = self.sentence.follows_number(at)
            && self.model.local_class(&row, present as u16).unit;
        let fits = |local: usize| {
            let class = self.model.local_class(&row, local as u16);
            !(marked && class.adverb) && !(counted && !class.unit)
        };
        let target = (0..shares.len())
            .filter(|&local| !(marked || counted) || local == present || fits(local))
            .max_by(|&a, &b| shares[a].total_cmp(&shares[b]))?;
        if target == present {
            return None;
        }
        let (present_share, target_share) = (shares[present], shares[target]);
        let (present, target) = (present as u16, target as u16);
        let verdict = if target_share - present_share < f64::from(self.model.margin) {
            GlossVerdict::BelowMargin
        } else {
            self.checked(at, word, (present, target), accepted)
        };
        let decision = GlossDecision {
            word: word as u32,
            present,
            target,
            present_share: Probability::of(present_share),
            target_share: Probability::of(target_share),
            verdict,
        };
        pattern_trace::record(|record| {
            record.phase(Phase::Interpret).event("gloss_decision").number("at", at);
            describe(record, self.model, &decision);
        });
        Some(decision)
    }

    fn trace_scores(&self, record: &mut Record, at: usize, word: usize) {
        let row = self.model.word(word);
        let shares = self.model.probabilities(&row, self.sentence.features(self.model, &self.shared, at));
        let shares: Vec<String> = (0u16..)
            .zip(shares)
            .map(|(local, share)| format!("{}:{share:.6}", self.model.local_class(&row, local).lemma))
            .collect();
        let tokens: Vec<String> = self
            .sentence
            .morphemes
            .iter()
            .map(|morpheme| format!("{}|{}", morpheme.lemma, morpheme.pos))
            .collect();
        record
            .phase(Phase::Interpret)
            .event("gloss_scores")
            .text("word", self.model.word_key(word))
            .number("at", at)
            .text("tokens", &tokens.join(" "))
            .text("shares", &shares.join(" "));
    }

    fn checked(
        &self,
        at: usize,
        word: usize,
        (present, target): (u16, u16),
        accepted: &[Claim],
    ) -> GlossVerdict {
        let row = self.model.word(word);
        let old = self.model.local_class(&row, present);
        let new = self.model.local_class(&row, target);
        let claim = self.model.claim(word, (present, target));
        let needs_stem_host = new.stem_only && !self.sentence.hosts_stem(at);
        if new.lemma == NONE_CLASS || new.form.is_empty() || needs_stem_host {
            GlossVerdict::NeverTarget
        } else if [old.lemma, new.lemma].iter().any(|lemma| is_protected(lemma)) {
            GlossVerdict::ProtectedWord
        } else if self.has_rival(at, new) {
            GlossVerdict::Rival
        } else if accepted.iter().any(|other| other.bars(claim))
            || self.is_already_translated(at, new.lemma)
            || self.repeats_genitive_head(at, new.lemma)
            || self.sentence.restates_bound_neighbor(at, old.form, new.form)
        {
            GlossVerdict::AlreadyInSentence
        } else if self.lacks_conjugation(at, new.form) {
            GlossVerdict::AmbiguousConjugation
        } else if self.sentence.breaks_suru_verb(at, old.lemma, new.form) {
            GlossVerdict::NounOfSuru
        } else if self.sentence.precedes_passive_aux(at)
            && (is_affixed_passive(old.lemma, new.lemma)
                || jk_trans_lexicon::korean_predicate_pos::reads_as_adjective(new.lemma))
        {
            GlossVerdict::VoiceOfAuxiliary
        } else if self.sentence.leaves_object_without_slot(at, old.lemma, new.form) {
            GlossVerdict::ObjectWithoutSlot
        } else if self.sentence.is_negated_predicate(at) && says_no(new.lemma) {
            GlossVerdict::NegatedNegative
        } else if self.sentence.repeats_word_before(at, old.lemma, new.lemma) {
            GlossVerdict::RepeatsWordBefore
        } else {
            GlossVerdict::Switch
        }
    }

    fn lacks_conjugation(&self, at: usize, form: &str) -> bool {
        conjugation_class_is_ambiguous(form, ConjOverride::Auto)
            && !has_form_row(self.dictionary, &self.sentence.tokens[at].token, form)
    }

    fn other_content(&self, at: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.sentence.morphemes.len())
            .filter(move |&other| other != at && is_content_pos(self.sentence.pos(other)))
    }

    fn has_rival(&self, at: usize, class: ClassRow) -> bool {
        let (first, count) = class.rivals;
        (first..first + count).any(|rival| {
            let key = self.model.rival_key(rival);
            self.other_content(at).any(|other| matches_key(&self.sentence.morphemes[other], key))
        })
    }

    fn repeats_genitive_head(&self, at: usize, lemma: &str) -> bool {
        self.sentence
            .genitive_head(at)
            .and_then(|head| self.glosses.of(head))
            .is_some_and(|entry| contains_head(lemma, entry.korean))
    }

    fn is_already_translated(&self, at: usize, lemma: &str) -> bool {
        self.other_content(at)
            .any(|other| {
                self.glosses.of(other).is_some_and(|entry| is_korean_lemma_of(lemma, entry.korean))
            })
    }
}

pub(crate) fn mark_choices(document: &mut NormalizedDocument, dictionary: &Dictionary) {
    let lemmas: Vec<Arc<str>> =
        document.tokens.iter().map(|normalized| normalized.token.lemma.arc()).collect();
    let morphemes: Vec<Morpheme<'_>> = lemmas
        .iter()
        .zip(&document.tokens)
        .map(|(lemma, normalized)| morpheme_of(lemma, normalized.token.pos.as_str()))
        .collect();
    let entries = GlossEntries::new(dictionary, morphemes.len());
    mark_document(document, dictionary, &morphemes, &entries);
    crate::own_error::mark_document(document, dictionary, &morphemes, &entries);
}

fn mark_document<'d>(
    document: &mut NormalizedDocument,
    dictionary: &'d Dictionary,
    morphemes: &[Morpheme<'_>],
    entries: &GlossEntries<'d>,
) {
    let Some(model) = MODEL.get() else { return };
    let decisions = decide_all(model, document, dictionary, morphemes, entries);
    for (at, decision) in decisions {
        document.tokens[at].token.mark.gloss = Some(decision);
    }
}

fn decide_all<'d>(
    model: &'static GlossModel,
    document: &NormalizedDocument,
    dictionary: &'d Dictionary,
    morphemes: &[Morpheme<'_>],
    entries: &GlossEntries<'d>,
) -> Vec<(usize, GlossDecision)> {
    let sentence = Sentence::of(document, morphemes);
    let glosses = entries.of_tokens(&document.tokens);
    let shared = SharedFeatures::default();
    let choice = Choice { model, dictionary, sentence, glosses, shared };
    let mut key = String::new();
    let mut accepted: Vec<Claim> = Vec::new();
    (0..document.tokens.len())
        .filter(|&at| choice.sentence.is_open_to_choice(at))
        .filter(|&at| !document.sense_predictions.iter().any(|sense| sense.token == at))
        .filter_map(|at| {
            key_of(&choice.sentence.morphemes[at], &mut key);
            let decision = choice.decide(at, &key, &accepted)?;
            if decision.verdict == GlossVerdict::Switch {
                let chosen = (decision.present, decision.target);
                accepted.push(model.claim(decision.word as usize, chosen));
            }
            Some((at, decision))
        })
        .collect()
}

fn row_keys(token: &Token) -> [&str; 3] {
    [token.lemma.as_str(), token.lemma_base(), token.surface.as_ref()]
}

pub(crate) fn has_form_row(dictionary: &Dictionary, token: &Token, form: &str) -> bool {
    row_keys(token).into_iter().any(|key| dictionary.probe_form(key, &token.pos, form))
}

fn names_word(model: &'static GlossModel, decision: &GlossDecision, token: &Token) -> bool {
    matches_key(&morpheme(token), model.word_key(decision.word as usize))
}

fn says_not(token: &Token) -> bool {
    token.is_nai() || token.is(pos::AUX_VERB) && NEGATION_LEMMAS.contains(&token.lemma_untagged())
}

fn says_no(korean: &str) -> bool {
    KOREAN_NEGATIVE_ENDINGS.iter().any(|ending| korean.ends_with(ending))
}

const PASSIVE_AFFIXES: [char; 4] = ['이', '히', '리', '기'];

fn is_affixed_passive(active: &str, chosen: &str) -> bool {
    let (Some(active), Some(chosen)) = (active.strip_suffix('다'), chosen.strip_suffix('다')) else {
        return false;
    };
    chosen.strip_suffix(PASSIVE_AFFIXES) == Some(active)
        || lexical_passive_of(active) == Some(chosen)
}

fn unlisted_analysis(korean: &str, adverb_row: bool) -> KoGloss {
    let spelled = KoGloss::of_spelling(korean, None);
    let analyzed = spelled.awaits_analysis(korean, adverb_row).then(|| korean_verb::analysis(korean));
    analyzed.flatten().unwrap_or(spelled)
}

pub fn switched<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    entry: EntryRef<'dict>,
) -> EntryRef<'dict> {
    let (Some(decision), Some(model)) = (token.mark.gloss, MODEL.get()) else { return entry };
    if decision.verdict != GlossVerdict::Switch || entry.phrase || !names_word(model, &decision, token) {
        return entry;
    }
    let row = model.word(decision.word as usize);
    if model.class_of(&row, entry.korean) != Some(usize::from(decision.present)) {
        return entry;
    }
    let korean = own_honorific(entry.korean, model.local_class(&row, decision.target).form);
    replaced_entry(dictionary, token, entry, korean)
}

pub(crate) const HONORIFIC_DYING: &str = "돌아가시다";

fn own_honorific<'k>(present: &str, chosen: &'k str) -> &'k str {
    if (present, chosen) == ("죽다", "돌아가다") { HONORIFIC_DYING } else { chosen }
}

pub(crate) fn switches_to(token: &Token, lemma: &str) -> bool {
    let (Some(decision), Some(model)) = (token.mark.gloss, MODEL.get()) else { return false };
    let row = model.word(decision.word as usize);
    decision.verdict == GlossVerdict::Switch
        && model.local_class(&row, decision.target).lemma == lemma
}

pub(crate) fn switched_claim(token: &Token) -> Option<Claim> {
    let (Some(decision), Some(model)) = (token.mark.gloss, MODEL.get()) else { return None };
    let chosen = (decision.present, decision.target);
    (decision.verdict == GlossVerdict::Switch)
        .then(|| model.claim(decision.word as usize, chosen))
}

pub(crate) fn switched_korean(token: &Token) -> Option<&'static str> {
    switched_claim(token)
        .map(|claim| claim.chosen)
        .or_else(|| crate::own_error::switched_predicate(token))
}

pub(crate) fn replaced_entry<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    entry: EntryRef<'dict>,
    korean: &'dict str,
) -> EntryRef<'dict> {
    let row_of_form = row_keys(token)
        .into_iter()
        .find_map(|key| dictionary.hit_form(key, &token.pos, korean));
    if let Some(found) = row_of_form {
        return found;
    }
    EntryRef {
        korean,
        kind: None,
        conj: ConjOverride::Auto,
        spaced: false,
        adverbial: None,
        shape: GlossShape::of(korean),
        ko: unlisted_analysis(korean, token.is(pos::ADVERB)),
        order: EntryRef::UNLISTED_ORDER,
        row: None,
        ..entry
    }
}

pub fn record_decision(record: &mut Record, token: &Token) {
    let (Some(decision), Some(model)) = (token.mark.gloss, MODEL.get()) else { return };
    describe(record, model, &decision);
}

fn describe(record: &mut Record, model: &'static GlossModel, decision: &GlossDecision) {
    let row = model.word(decision.word as usize);
    record
        .text("gloss_word", model.word_key(decision.word as usize))
        .text("gloss_old", model.local_class(&row, decision.present).lemma)
        .text("gloss_new", model.local_class(&row, decision.target).lemma)
        .display("gloss_p_old", decision.present_share)
        .display("gloss_p_new", decision.target_share)
        .text("gloss_verdict", decision.verdict.name());
}
