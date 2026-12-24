use std::borrow::Cow;

use super::char_view::CharView;
use super::{analysis_or_known, is_hiragana, is_kanji, is_small_youon};
use crate::semantic_class::{self, SemClass};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::ja_form::JaForm;
use crate::token::{Token, pos};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use jk_trans_text::kana_char::{
    KanaScript, hiragana_vowel, is_long_mark, is_small_vowel, katakana_to_hiragana,
};
use crate::rewrite::{RewriteLog, Splice};
use super::line_analyzer::{LineAnalyzer, Trial};

const ELONGATION_KIND: &str = "elongation";
const SMALL_TO_LARGE_OFFSET: u32 = 1;
pub const PROLONGED_SOUND_MARK: char = 'ー';
const SMALL_WA: char = 'ゎ';
const SMALL_E: char = 'ぇ';
const E_VOWEL: char = 'え';
const A_VOWEL: char = 'あ';
const U_VOWEL: char = 'う';
const I_VOWEL: char = 'い';
const SOKUON: [char; 2] = ['っ', 'ッ'];
const MIN_TAIL_VOWELS: usize = 2;
const MIN_WORD_LIKE_TAIL_VOWELS: usize = 3;
const MIN_LENGTHENED_MORAE: usize = 2;
const MORAIC_NASALS: [char; 2] = ['ん', 'ン'];
const WAVE_MARKS: [char; 3] = ['〜', '～', '~'];
const MIN_FULL_VOWEL_RUN: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ElongationMode {
    Delete,
    Full,
}

struct ElongationRun {
    base: char,
    base_start: usize,
    start: usize,
    end: usize,
    marks: Vec<char>,
    inside_word: bool,
    phrase_initial: bool,
}

fn is_elongation_mark(character: char) -> bool {
    is_small_vowel(character) || is_long_mark(character)
}

fn base_vowel(base: char) -> Option<char> {
    hiragana_vowel(katakana_to_hiragana(base))
}

fn accepts_run(base: char, marks: &[char]) -> bool {
    let is_kana_base =
        is_hiragana(base) || matches!(KanaScript::of(base), Some(KanaScript::Katakana));
    let untouched_long_run = marks.iter().all(|&mark| is_long_mark(mark)) && !is_hiragana(base);
    let has_vowel_row = is_small_vowel(marks[0]) && marks[0] != SMALL_WA;
    let foreign_spelling =
        has_vowel_row && is_kana_base && base_vowel(base) != hiragana_vowel(marks[0]);
    (is_kana_base || is_kanji(base)) && !untouched_long_run && !foreign_spelling
}

fn is_kana_or_kanji(character: char) -> bool {
    is_hiragana(character)
        || matches!(KanaScript::of(character), Some(KanaScript::Katakana))
        || is_kanji(character)
}

impl ElongationRun {
    fn is_colloquial_e(&self) -> bool {
        is_hiragana(self.base)
            && hiragana_vowel(self.base) == Some(E_VOWEL)
            && self.marks[0] == SMALL_E
    }

    fn full_vowel(&self) -> Option<char> {
        let small = self.marks.iter().copied().find(|&mark| is_small_vowel(mark))?;
        let vowel = base_vowel(self.base).filter(|_| is_hiragana(self.base))?;
        if hiragana_vowel(small) != Some(vowel) {
            return None;
        }
        char::from_u32(small as u32 + SMALL_TO_LARGE_OFFSET)
    }

    fn is_prolonged_sound(&self) -> bool {
        self.marks.iter().all(|&mark| mark == PROLONGED_SOUND_MARK)
    }

    fn belongs_to_long_adverb(&self, document: &NormalizedDocument) -> bool {
        self.is_prolonged_sound()
            && document.tokens.iter().any(|found| {
                found.source_range.start <= self.base_start
                    && self.end <= found.source_range.end
                    && found.token.is(pos::ADVERB)
                    && semantic_class::has_exact_lemma(&found.token, SemClass::LongSpelledAdverb)
            })
    }

    fn replacement(&self, mode: ElongationMode) -> Option<String> {
        let full = mode == ElongationMode::Full || self.is_colloquial_e();
        if self.inside_word {
            let vowel = self.full_vowel().filter(|_| full);
            return Some(vowel.map(String::from).unwrap_or_default());
        }
        if self.phrase_initial || !self.marks.iter().any(|&mark| is_small_vowel(mark)) {
            return None;
        }
        let lead = self.full_vowel().filter(|_| self.is_colloquial_e());
        let rest = self.marks.iter().copied().filter(|&mark| !is_small_vowel(mark));
        Some(lead.into_iter().chain(rest).collect())
    }
}

fn run_at(view: &CharView, index: usize, end: usize) -> Option<ElongationRun> {
    let base_index = index.checked_sub(1)?;
    let base = view.expect_char_at(base_index);
    let base_start = view.byte_at(base_index);
    let marks: Vec<char> = view.chars_in(index..end).collect();
    let following = view.char_at(end);
    let before_base = base_index.checked_sub(1).map(|previous| view.expect_char_at(previous));
    accepts_run(base, &marks).then(|| ElongationRun {
        base,
        base_start,
        start: view.byte_at(index),
        end: view.byte_at(end),
        marks,
        inside_word: following.is_some_and(is_kana_or_kanji),
        phrase_initial: !before_base.is_some_and(is_kana_or_kanji),
    })
}

fn elongation_runs(text: &str) -> Vec<ElongationRun> {
    if !text.chars().any(is_elongation_mark) {
        return Vec::new();
    }
    let view = CharView::new(text);
    let mut runs = Vec::new();
    let mut index = 0;
    while index < view.len() {
        if !is_elongation_mark(view.expect_char_at(index)) {
            index += 1;
            continue;
        }
        let end = view.run_end(index + 1, is_elongation_mark);
        runs.extend(run_at(&view, index, end));
        index = end;
    }
    runs
}

pub fn has_elongation_run(text: &str) -> bool {
    elongation_runs(text).iter().any(|run| run.replacement(ElongationMode::Delete).is_some())
}

pub fn has_full_elongation(text: &str) -> bool {
    elongation_runs(text).iter().any(|run| {
        run.replacement(ElongationMode::Full) != run.replacement(ElongationMode::Delete)
    })
}

pub struct StretchedRun(ElongationRun);

impl StretchedRun {
    pub fn base_start(&self) -> usize {
        self.0.base_start
    }

    pub fn start(&self) -> usize {
        self.0.start
    }

    pub fn end(&self) -> usize {
        self.0.end
    }

    pub fn respelling(&self, mode: ElongationMode) -> String {
        let lead = self.0.full_vowel().filter(|_| mode == ElongationMode::Full);
        let keeps = |mark: char| {
            is_long_mark(mark) && (mode == ElongationMode::Full || mark != PROLONGED_SOUND_MARK)
        };
        let kept_marks = self.0.marks.iter().copied().filter(|&mark| keeps(mark));
        lead.into_iter().chain(kept_marks.filter(|_| !self.0.inside_word)).collect()
    }

    pub fn record_respelling(&self, respelling_len: usize, log: &mut RewriteLog) {
        let base_len = self.0.start - self.0.base_start;
        log.record(ELONGATION_KIND, self.0.base_start, self.0.end, base_len + respelling_len);
    }
}

pub fn stretched_runs(text: &str) -> Vec<StretchedRun> {
    let begins_with_own_vowel =
        |run: &ElongationRun| is_small_vowel(run.marks[0]) && run.full_vowel().is_some();
    let runs = elongation_runs(text).into_iter().filter(begins_with_own_vowel);
    runs.map(StretchedRun).collect()
}

pub fn has_stretched_run(text: &str) -> bool {
    !stretched_runs(text).is_empty()
}

pub fn drop_elongation<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    mode: ElongationMode,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let mut changes: Vec<(ElongationRun, String)> = elongation_runs(&text)
        .into_iter()
        .filter_map(|run| run.replacement(mode).map(|replacement| (run, replacement)))
        .collect();
    if changes.is_empty() {
        return Ok((text, known));
    }
    if changes.iter().any(|(run, _)| run.is_prolonged_sound()) {
        let current = analysis_or_known(analyzer, &text, known)?;
        changes.retain(|(run, _)| !run.belongs_to_long_adverb(&current.document));
        if changes.is_empty() {
            return Ok((text, Some(current)));
        }
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (run, replacement) in &changes {
        result.push_str(&text[last..run.start]);
        let start = result.len() - (run.start - run.base_start);
        result.push_str(replacement);
        let replaced_len = run.end - run.base_start;
        log.record(ELONGATION_KIND, start, start + replaced_len, result.len() - start);
        last = run.end;
    }
    result.push_str(&text[last..]);
    Ok((Cow::Owned(result), None))
}

fn vowel_letter(character: char) -> Option<char> {
    let hiragana = katakana_to_hiragana(character);
    if matches!(hiragana, 'ぁ'..='お') { hiragana_vowel(hiragana) } else { None }
}

fn repeats_vowel_letter(text: &str) -> bool {
    let mut last = None;
    text.chars().filter(|&character| !is_long_mark(character)).any(|character| {
        let vowel = vowel_letter(character);
        let repeated = vowel.is_some() && vowel == last;
        last = vowel;
        repeated
    })
}

const ADJECTIVE_ENDINGS: [char; 2] = ['い', 'イ'];
const SPOKEN_ADJECTIVE_AUXILIARIES: [&str; 3] = ["ない", "たい", "らしい"];

struct InnerStretch {
    base_start: usize,
    start: usize,
    end: usize,
}

impl InnerStretch {
    fn base_len(&self) -> usize {
        self.start - self.base_start
    }

    fn moved_back(&self, removed: usize) -> Self {
        Self {
            base_start: self.base_start - removed,
            start: self.start - removed,
            end: self.end - removed,
        }
    }

    fn belongs_to_another_word(&self, text: &str, document: &NormalizedDocument) -> bool {
        let tail_end = self.end + 'い'.len_utf8();
        document.tokens.iter().any(|found| {
            let range = &found.source_range;
            let covers_both = range.start <= self.base_start && tail_end <= range.end;
            let opens_own_word = range.start == self.end
                && tail_end < range.end
                && !found.token.is(pos::PARTICLE);
            let splits_phrase = found.token.is(pos::INTERJECTION)
                && text[..range.start].chars().next_back().is_some_and(is_kana_or_kanji);
            opens_own_word
                || (covers_both
                    && !splits_phrase
                    && !found.token.is(pos::ADJECTIVE | pos::AUX_VERB))
        })
    }

    fn reads_as_adjective(&self, document: &NormalizedDocument) -> bool {
        let tail_end = self.start + 'い'.len_utf8();
        document.tokens.iter().any(|found| {
            let token = &found.token;
            let range = &found.source_range;
            let spoken_auxiliary = token.is(pos::AUX_VERB)
                && SPOKEN_ADJECTIVE_AUXILIARIES.iter().any(|&lemma| token.lemma.as_str() == lemma);
            range.start <= self.base_start
                && range.end == tail_end
                && !token.kana.is_empty()
                && (token.is(pos::ADJECTIVE) || spoken_auxiliary)
        })
    }
}

fn lengthens_base(view: &CharView, at: usize) -> bool {
    let character = view.expect_char_at(at);
    let Some(before) = at.checked_sub(1).map(|previous| view.expect_char_at(previous)) else {
        return false;
    };
    if character == PROLONGED_SOUND_MARK {
        return true;
    }
    if is_small_vowel(character) {
        return is_long_mark(before)
            || is_kanji(before)
            || base_vowel(before) == hiragana_vowel(character);
    }
    vowel_letter(character)
        .is_some_and(|vowel| vowel != I_VOWEL && base_vowel(before) == Some(vowel))
}

fn inner_stretch_at(view: &CharView, tail: usize) -> Option<InnerStretch> {
    let mut start = tail;
    while start > 1 && lengthens_base(view, start - 1) {
        start -= 1;
    }
    let base = view.expect_char_at(start.checked_sub(1)?);
    (start < tail && is_kana_or_kanji(base)).then(|| InnerStretch {
        base_start: view.byte_at(start - 1),
        start: view.byte_at(start),
        end: view.byte_at(tail),
    })
}

fn inner_stretches(text: &str) -> Vec<InnerStretch> {
    let view = CharView::new(text);
    (0..view.len())
        .filter(|&at| ADJECTIVE_ENDINGS.contains(&view.expect_char_at(at)))
        .filter_map(|tail| inner_stretch_at(&view, tail))
        .collect()
}

fn inflects(token: &Token) -> bool {
    token.is(pos::VERB | pos::ADJECTIVE)
}

const DIALECT_COMMAND_ENDINGS: [char; 3] = ['す', 'や', 'ゃ'];

struct DrawnInside {
    base_start: usize,
    start: usize,
    end: usize,
}

impl DrawnInside {
    fn at(view: &CharView, base: usize) -> Option<Self> {
        let letter = view.expect_char_at(base);
        let small_letter = is_small_vowel(katakana_to_hiragana(letter));
        if !is_kana_or_kanji(letter) || small_letter || is_long_mark(letter) {
            return None;
        }
        let vowel = base_vowel(letter)?;
        let draws = |c: char| is_long_mark(c) || vowel_letter(c) == Some(vowel);
        let end = view.run_end(base + 1, draws);
        let marks: Vec<char> =
            view.chars_in(base + 1..end).filter(|&c| vowel_letter(c).is_some()).collect();
        let small = marks.iter().copied().any(is_small_vowel);
        let drawn = small || marks.len() >= MIN_FULL_VOWEL_RUN;
        drawn.then(|| Self {
            base_start: view.byte_at(base),
            start: view.byte_at(base + 1),
            end: view.byte_at(end),
        })
    }

    fn moved_back(&self, removed: usize) -> Self {
        Self {
            base_start: self.base_start - removed,
            start: self.start - removed,
            end: self.end - removed,
        }
    }

    fn covered_by(&self, found: &NormalizedToken, end: usize) -> bool {
        found.source_range.start <= self.base_start && found.source_range.end >= end
    }

    fn goes_on_as_word(&self, text: &str) -> bool {
        text[self.end..].chars().next().is_some_and(|c| {
            is_kana_or_kanji(c) && !MORAIC_NASALS.contains(&c) && !SOKUON.contains(&c)
        })
    }

    fn closes_word(&self, text: &str) -> bool {
        let rest = text[self.end..].trim_start_matches(SOKUON);
        !rest.chars().next().is_some_and(is_kana_or_kanji)
    }

    fn is_inflected_in(&self, before: &NormalizedDocument) -> bool {
        before.tokens.iter().any(|found| inflects(&found.token) && self.covered_by(found, self.end))
    }

    fn may_end_command(&self, text: &str) -> bool {
        text[self.base_start..].chars().next().is_some_and(|base| {
            !matches!(base_vowel(base), Some(A_VOWEL | U_VOWEL))
                || DIALECT_COMMAND_ENDINGS.contains(&katakana_to_hiragana(base))
        })
    }

    fn is_single_mark_before_sokuon(&self, text: &str) -> bool {
        let mut drawn_on = text[self.start..self.end].chars();
        let single_mark = drawn_on.next().is_some_and(|c| {
            is_small_vowel(katakana_to_hiragana(c)) || c == PROLONGED_SOUND_MARK
        }) && drawn_on.next().is_none();
        single_mark && text[self.end..].starts_with(SOKUON)
    }

    fn word_past_end<'d>(&self, before: &'d NormalizedDocument) -> Option<&'d NormalizedToken> {
        before
            .tokens
            .iter()
            .find(|found| self.covered_by(found, self.start))
            .filter(|old| old.source_range.end > self.end)
    }

    fn may_win(&self, text: &str, before: &NormalizedDocument) -> bool {
        if self.goes_on_as_word(text) {
            !self.is_inflected_in(before)
                || self.cry_inside(before)
                || self.word_past_end(before).is_some()
        } else {
            self.closes_word(text)
                && self.base_start > 0
                && (self.is_single_mark_before_sokuon(text)
                    || (self.may_end_command(text) && !self.is_inflected_in(before)))
        }
    }

    fn plain_reading_wins(
        &self,
        text: &str,
        before: &NormalizedDocument,
        after: &NormalizedDocument,
    ) -> bool {
        let Some(plain) = after.tokens.iter().find(|found| self.covered_by(found, self.start))
        else {
            return false;
        };
        let spans = plain.source_range.end > self.start;
        if self.goes_on_as_word(text) {
            let joined = spans && inflects(&plain.token) && !self.is_inflected_in(before);
            let respelled = spans
                && self
                    .word_past_end(before)
                    .is_some_and(|old| old.token.lemma_kana == plain.token.lemma_kana);
            let severed =
                self.cry_inside(before) && self.rejoins(spans.then_some(&plain.token), after);
            return joined || respelled || severed;
        }
        let ends_longer_word = !spans && plain.source_range.start < self.base_start;
        if !ends_longer_word || !self.closes_word(text) {
            return false;
        }
        let commanded = plain.token.is(pos::VERB)
            && plain.token.form.is(JaForm::Imperative)
            && !self.is_inflected_in(before);
        let clipped =
            self.is_single_mark_before_sokuon(text) && !plain.token.is(pos::INTERJECTION);
        commanded || clipped
    }

    fn cry_inside(&self, document: &NormalizedDocument) -> bool {
        document.tokens.iter().any(|found| {
            found.source_range.start >= self.start
                && found.source_range.end <= self.end
                && found.token.is(pos::INTERJECTION | pos::SUPPLEMENTARY_SYMBOL)
        })
    }

    fn rejoins(&self, spanning: Option<&Token>, after: &NormalizedDocument) -> bool {
        match spanning {
            Some(word) => word.is(pos::CONJUNCTION),
            None => after.tokens.iter().any(|found| {
                found.source_range.start == self.start
                    && found.token.is(pos::AUX_VERB | pos::VERB)
            }),
        }
    }
}

pub fn restore_drawn_words<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let view = CharView::new(&text);
    let found: Vec<DrawnInside> =
        (0..view.len()).filter_map(|base| DrawnInside::at(&view, base)).collect();
    if found.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let mut removed = 0;
    let mut taken = 0;
    for drawn in &found {
        if drawn.base_start < taken {
            continue;
        }
        taken = drawn.end;
        let drawn = drawn.moved_back(removed);
        if log.pinned_ranges().any(|range| range.contains(&drawn.start)) {
            continue;
        }
        if !drawn.may_win(&text, &current.document) {
            continue;
        }
        let splice = Splice { start: drawn.start, end: drawn.end, with: "" };
        let Trial { text: candidate, costed } =
            LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        if !drawn.plain_reading_wins(&text, &current.document, &costed.document) {
            continue;
        }
        let base_len = drawn.start - drawn.base_start;
        log.record(ELONGATION_KIND, drawn.base_start, drawn.end, base_len);
        removed += drawn.end - drawn.start;
        text = Cow::Owned(candidate);
        current = costed;
    }
    Ok((text, Some(current)))
}

pub fn restore_stretched_adjectives<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let stretches = inner_stretches(&text);
    if stretches.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let mut removed = 0;
    for found in &stretches {
        let stretch = found.moved_back(removed);
        let censored = log.pinned_ranges().any(|range| range.contains(&stretch.start));
        if censored || stretch.belongs_to_another_word(&text, &current.document) {
            continue;
        }
        let splice = Splice { start: stretch.start, end: stretch.end, with: "" };
        let Trial { text: candidate, costed } =
            LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
        if !stretch.reads_as_adjective(&costed.document) {
            continue;
        }
        let base_len = stretch.base_len();
        log.record(ELONGATION_KIND, stretch.base_start, stretch.end, base_len);
        removed += stretch.end - stretch.start;
        text = Cow::Owned(candidate);
        current = costed;
    }
    Ok((text, Some(current)))
}

struct VowelTail {
    vowel: char,
    start: usize,
    end: usize,
}

impl VowelTail {
    fn holds(&self, character: char) -> bool {
        vowel_letter(character) == Some(self.vowel) || is_long_mark(character)
    }

    fn is_drawn_on_without_wave(&self, text: &str) -> bool {
        let tail = &text[self.start..self.end];
        let letters = tail.chars().filter(|&c| vowel_letter(c).is_some()).count();
        letters >= MIN_TAIL_VOWELS && !tail.contains(WAVE_MARKS)
    }

    fn is_stray(&self, found: &NormalizedToken, symbols_stray: bool) -> bool {
        let spoken = |character| self.holds(character) || SOKUON.contains(&character);
        let read_apart = found.token.is(pos::INTERJECTION | pos::PREFIX)
            || (symbols_stray && found.token.is(pos::SUPPLEMENTARY_SYMBOL));
        read_apart
            && found.token.surface.chars().all(spoken)
    }

    fn goes_on_as_moan_at(&self, text: &str, end: usize) -> bool {
        let rest = text[end..].trim_start_matches(SOKUON);
        rest.starts_with(MORAIC_NASALS)
    }

    fn closing_end(&self, text: &str) -> usize {
        let after = &text[self.end..];
        let rest = after.trim_start_matches(SOKUON);
        let closes = !rest.chars().next().is_some_and(is_kana_or_kanji);
        if closes { text.len() - rest.len() } else { self.end }
    }

    fn lengthens_word(&self, text: &str, document: &NormalizedDocument, anchor: usize) -> bool {
        let phrase = text[..self.start].chars().rev().take_while(|&c| is_kana_or_kanji(c));
        let morae = phrase
            .filter(|&c| !is_small_vowel(c) && !is_small_youon(c) && !SOKUON.contains(&c))
            .count();
        let mut before = document.tokens.iter().rev().filter(|found| found.source_range.start < anchor);
        let is_word = |found: &NormalizedToken| {
            !found.token.kana.is_empty()
                && !found.token.is(pos::INTERJECTION)
                && !found.token.is(pos::NOUN_PROPER)
        };
        let Some(base) = before.next().filter(|found| is_word(found)) else {
            return false;
        };
        let after_interjection = before.next().is_some_and(|found| {
            found.token.is(pos::INTERJECTION) && found.source_range.end == base.source_range.start
        });
        morae >= MIN_LENGTHENED_MORAE && !after_interjection
    }

    fn cut(&self, text: &str, document: &NormalizedDocument) -> Option<usize> {
        let straddler = document.tokens.iter().find(|found| {
            found.source_range.start < self.start && found.source_range.end > self.start
        });
        let (cut, anchor) = match straddler {
            None => (self.start, self.start),
            Some(word) if !word.token.is(pos::INTERJECTION | pos::FINAL_PARTICLE) => {
                (word.source_range.end, word.source_range.end)
            }
            Some(word) if word.token.is(pos::FINAL_PARTICLE) => (self.start, self.start),
            Some(word) => {
                let before = text[..word.source_range.start].chars().next_back();
                let own = &text[word.source_range.start..self.start];
                let vowels_only = own.chars().all(|c| vowel_letter(c).is_some());
                let lengthens = !vowels_only && before.is_some_and(is_kana_or_kanji);
                lengthens.then_some((self.start, word.source_range.start))?
            }
        };
        if !self.lengthens_word(text, document, anchor) {
            return None;
        }
        let mut split_off = document
            .tokens
            .iter()
            .filter(|found| (self.start..self.end).contains(&found.source_range.start))
            .peekable();
        let symbols_stray = self.is_drawn_on_without_wave(text);
        let is_split_off = split_off.peek().is_some()
            && split_off.all(|found| self.is_stray(found, symbols_stray));
        (is_split_off && cut < self.end).then_some(cut)
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum TailBase {
    Lengthened,
    OwnVowelLetter,
}

impl TailBase {
    fn before(view: &CharView, index: usize, vowel: char) -> Option<Self> {
        let base = view.expect_char_at(index - 1);
        if vowel_letter(base) != Some(vowel) {
            return (base_vowel(base) == Some(vowel)).then_some(Self::Lengthened);
        }
        let earlier = view.expect_char_at(index.checked_sub(2)?);
        let ends_a_word = !is_small_vowel(base)
            && vowel_letter(earlier).is_none()
            && base_vowel(earlier) != Some(vowel);
        ends_a_word.then_some(Self::OwnVowelLetter)
    }
}

fn vowel_tails(text: &str) -> Vec<VowelTail> {
    if !repeats_vowel_letter(text) {
        return Vec::new();
    }
    let view = CharView::new(text);
    let mut tails = Vec::new();
    for index in 1..view.len() {
        let Some(vowel) = vowel_letter(view.expect_char_at(index)) else {
            continue;
        };
        let Some(base) = TailBase::before(&view, index, vowel) else {
            continue;
        };
        let tail = VowelTail { vowel, start: view.byte_at(index), end: view.len() };
        let end = view.run_end(index, |character| tail.holds(character));
        let letters: Vec<char> =
            view.chars_in(index..end).filter(|&letter| vowel_letter(letter).is_some()).collect();
        let small = letters.iter().copied().any(is_small_vowel);
        let full = !letters.iter().copied().all(is_small_vowel);
        let cut_short = view.char_at(end).is_some_and(|after| SOKUON.contains(&after));
        let needed = match vowel {
            _ if base == TailBase::OwnVowelLetter => MIN_WORD_LIKE_TAIL_VOWELS,
            I_VOWEL => MIN_WORD_LIKE_TAIL_VOWELS,
            E_VOWEL if !small && !cut_short => MIN_WORD_LIKE_TAIL_VOWELS,
            _ => MIN_TAIL_VOWELS,
        };
        let drawn = if full { letters.len() >= needed } else { cut_short };
        if drawn && !tail.goes_on_as_moan_at(text, view.byte_at(end)) {
            tails.push(VowelTail { end: view.byte_at(end), ..tail });
        }
    }
    tails
}

pub fn drop_vowel_tails<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let tails = vowel_tails(&text);
    if tails.is_empty() {
        return Ok((text, known));
    }
    let current = analysis_or_known(analyzer, &text, known)?;
    let mut cuts: Vec<(usize, usize)> = tails
        .iter()
        .filter_map(|tail| {
            tail.cut(&text, &current.document).map(|cut| {
                let closing = &text[cut..tail.closing_end(&text)];
                (cut, cut + closing.trim_end_matches(WAVE_MARKS).len())
            })
        })
        .filter(|&(cut, _)| !log.pinned_ranges().any(|range| range.contains(&cut)))
        .collect();
    cuts.dedup_by(|later, earlier| later.0 < earlier.1);
    if cuts.is_empty() {
        return Ok((text, Some(current)));
    }
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (cut, end) in cuts {
        result.push_str(&text[last..cut]);
        let kept = text[..cut].chars().next_back().map_or(0, char::len_utf8);
        let start = result.len() - kept;
        log.record(ELONGATION_KIND, start, start + kept + (end - cut), kept);
        last = end;
    }
    result.push_str(&text[last..]);
    Ok((Cow::Owned(result), None))
}
