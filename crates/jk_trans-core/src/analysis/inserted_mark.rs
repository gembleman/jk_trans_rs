use std::borrow::Cow;

use jk_trans_text::kana_char::{
    KanaScript, hiragana_to_katakana, is_long_mark, is_small_vowel, katakana_to_hiragana,
};

use super::char_view::CharView;
use super::elongation::{MAX_REJOINED_SITES, SOKUON, is_kana_or_kanji};
use super::line_analyzer::{LineAnalyzer, Trial};
use super::{analysis_or_known, is_kanji};
use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};
use crate::token::{PosClass, Token, pos};
use crate::transfer::normalize::NormalizedDocument;

const INSERTED_MARK_KIND: &str = "elongation";
const GEMINATE_FOLLOWERS: [char; 10] = ['た', 'て', 'ち', 'と', 'か', 'タ', 'テ', 'チ', 'ト', 'カ'];
const DRAWL_BASES: [char; 2] = ['ぇ', 'ェ'];
const ADJECTIVE_ENDINGS: [char; 2] = ['い', 'イ'];
const DICTIONARY_ADJECTIVE_ENDING: char = 'イ';
const DESCRIBING_WORDS: PosClass = pos::ADJECTIVE
    .union(pos::ADJECTIVAL_NOUN)
    .union(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
    .union(pos::NOUN_COMMON_ADVERBIAL_CAPABLE);
const CALLED_WORDS: PosClass = DESCRIBING_WORDS.union(pos::PRONOUN);
const SPOKEN_PARTS: PosClass = pos::PARTICLE.union(pos::AUX_VERB).union(pos::SUFFIX);
const INFLECTING: PosClass = pos::VERB.union(pos::AUX_VERB).union(pos::ADJECTIVE);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MarkKind {
    Sokuon,
    EchoedSokuon,
    KatakanaVowel,
    Drawl,
}

#[derive(Clone, Copy)]
struct InsertedMark {
    kind: MarkKind,
    base_start: usize,
    start: usize,
    end: usize,
}

fn is_katakana_small_vowel(character: char) -> bool {
    KanaScript::of(character) == Some(KanaScript::Katakana)
        && is_small_vowel(katakana_to_hiragana(character))
}

fn is_kana(character: char) -> bool {
    KanaScript::of(character).is_some()
}

impl InsertedMark {
    fn at(view: &CharView, index: usize) -> Option<Self> {
        let before = index.checked_sub(1)?;
        let base = view.expect_char_at(before);
        let mark = view.expect_char_at(index);
        let next = view.char_at(index + 1);
        let echoes_base = |next: char| katakana_to_hiragana(next) == katakana_to_hiragana(base);
        let (kind, end) = if SOKUON.contains(&mark) {
            let inside = is_kana_or_kanji(base)
                && !SOKUON.contains(&base)
                && next.is_some_and(|c| is_kana(c) && !SOKUON.contains(&c) && !echoes_base(c));
            (inside.then_some(MarkKind::Sokuon)?, index + 1)
        } else if is_katakana_small_vowel(mark) {
            let after = KanaScript::of(base) == Some(KanaScript::Katakana) || is_kanji(base);
            let draws = |c: char| is_katakana_small_vowel(c) || is_long_mark(c);
            let end = view.run_end(index + 1, draws);
            let stuttered = view.char_at(end).is_some_and(echoes_base);
            ((after && !stuttered).then_some(MarkKind::KatakanaVowel)?, end)
        } else if is_long_mark(mark) && DRAWL_BASES.contains(&base) {
            (MarkKind::Drawl, view.run_end(index + 1, is_long_mark))
        } else {
            return None;
        };
        Some(Self {
            kind,
            base_start: view.byte_at(before),
            start: view.byte_at(index),
            end: view.byte_at(end),
        })
    }

    fn moved_back(&self, removed: usize) -> Self {
        Self {
            kind: self.kind,
            base_start: self.base_start - removed,
            start: self.start - removed,
            end: self.end - removed,
        }
    }

    fn goes_on(&self, text: &str) -> bool {
        text[self.end..].starts_with(is_kana_or_kanji)
    }

    fn reads_as_written(&self, text: &str, document: &NormalizedDocument) -> bool {
        document.tokens.iter().any(|found| {
            let token = &found.token;
            let range = &found.source_range;
            match self.kind {
                MarkKind::Sokuon | MarkKind::EchoedSokuon => {
                    let spans = range.start < self.start && range.end > self.end;
                    let spoken = range.start == self.start && token.is(SPOKEN_PARTS);
                    let conjugated = range.end == self.end
                        && token.is(INFLECTING)
                        && text[self.end..].starts_with(GEMINATE_FOLLOWERS);
                    let marked = range.start == self.end
                        && token.is(pos::PARTICLE)
                        && !token.is(pos::FINAL_PARTICLE);
                    spans || spoken || conjugated || marked
                }
                MarkKind::KatakanaVowel => {
                    let holds = range.start < self.start && range.end > self.start;
                    holds
                        && (range.end > self.end
                            || !self.goes_on(text)
                            || token.is(pos::INTERJECTION))
                }
                MarkKind::Drawl => {
                    let holds = range.start < self.base_start && range.end > self.start;
                    let described = token.is(pos::ADJECTIVE)
                        && range.start <= self.base_start
                        && range.end >= self.start;
                    holds || described
                }
            }
        })
    }

    fn echoing(&self, text: &str) -> Option<Self> {
        if self.kind != MarkKind::Sokuon || !text[..self.start].ends_with(is_kanji) {
            return None;
        }
        let mut after = text[self.end..].chars();
        let echo = after.next()?;
        after.next().filter(|tail| ADJECTIVE_ENDINGS.contains(tail))?;
        Some(Self { kind: MarkKind::EchoedSokuon, end: self.end + echo.len_utf8(), ..*self })
    }

    fn is_echo_of(&self, text: &str, word: &Token) -> bool {
        let Some(echo) = text[self.start..self.end].chars().next_back() else {
            return false;
        };
        let mut reading = word.kana.chars().rev();
        reading.next() == Some(DICTIONARY_ADJECTIVE_ENDING)
            && reading.next() == Some(hiragana_to_katakana(echo))
    }

    fn makes_word(
        &self,
        text: &str,
        before: &NormalizedDocument,
        after: &NormalizedDocument,
    ) -> bool {
        let Some(word) = after
            .tokens
            .iter()
            .find(|found| found.source_range.start < self.start && found.source_range.end >= self.start)
        else {
            return false;
        };
        let range = &word.source_range;
        let across = range.end > self.start;
        let whole = !word.token.kana.is_empty()
            && match self.kind {
                MarkKind::Drawl => word.token.is(pos::ADJECTIVE) && !across,
                MarkKind::EchoedSokuon => {
                    word.token.is(pos::ADJECTIVE) && self.is_echo_of(text, &word.token)
                }
                MarkKind::Sokuon => word.token.is(DESCRIBING_WORDS),
                MarkKind::KatakanaVowel => word.token.is(CALLED_WORDS),
            };
        let removed = self.end - self.start;
        let opens = before.tokens.iter().any(|found| found.source_range.start == range.start);
        let closes = !across
            || before.tokens.iter().any(|found| found.source_range.end == range.end + removed);
        whole && opens && closes && (across || !self.goes_on(text))
    }
}

fn inserted_marks(text: &str) -> Vec<InsertedMark> {
    let marked = |c: char| SOKUON.contains(&c) || is_katakana_small_vowel(c) || is_long_mark(c);
    if !text.chars().any(marked) {
        return Vec::new();
    }
    let view = CharView::new(text);
    (0..view.len()).filter_map(|index| InsertedMark::at(&view, index)).collect()
}

struct Respelled {
    start: usize,
    end: usize,
    with: String,
    trial: Trial,
}

fn respelled(
    analyzer: &MecabAnalyzer,
    text: &str,
    mark: &InsertedMark,
    before: &NormalizedDocument,
) -> Result<Option<Respelled>, MecabError> {
    let attempt = |mark: &InsertedMark, start: usize, with: String| {
        let splice = Splice { start, end: mark.end, with: &with };
        let trial = LineAnalyzer::new(analyzer).candidate(text, &[splice])?;
        let made = mark.makes_word(text, before, &trial.costed.document);
        Ok::<_, MecabError>(made.then_some(Respelled { start, end: mark.end, with, trial }))
    };
    if let Some(found) = attempt(mark, mark.start, String::new())? {
        return Ok(Some(found));
    }
    if let Some(echoed) = mark.echoing(text) {
        return attempt(&echoed, echoed.start, String::new());
    }
    let mixed = mark.kind == MarkKind::KatakanaVowel
        && text[mark.end..].starts_with(|c| KanaScript::of(c) == Some(KanaScript::Hiragana));
    if !mixed {
        return Ok(None);
    }
    let head = &text[..mark.start];
    let lead = head.trim_end_matches(|c| KanaScript::of(c) == Some(KanaScript::Katakana));
    let folded = head[lead.len()..].chars().map(katakana_to_hiragana).collect();
    attempt(mark, lead.len(), folded)
}

pub(super) fn restore_inserted_marks<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let marks = inserted_marks(&text);
    if marks.is_empty() {
        return Ok((text, known));
    }
    let mut text = text;
    let mut current = analysis_or_known(analyzer, &text, known)?;
    let mut removed = 0;
    let mut taken = 0;
    let mut tried = 0;
    for found in &marks {
        if found.start < taken {
            continue;
        }
        let mark = found.moved_back(removed);
        let censored = log.pinned_ranges().any(|range| range.contains(&mark.start));
        if censored || mark.reads_as_written(&text, &current.document) {
            continue;
        }
        if tried == MAX_REJOINED_SITES {
            break;
        }
        tried += 1;
        let Some(found) = respelled(analyzer, &text, &mark, &current.document)? else {
            continue;
        };
        let written = if found.with.is_empty() { mark.base_start } else { found.start };
        let base_len = mark.start - written;
        log.record(INSERTED_MARK_KIND, written, found.end, base_len);
        taken = found.end + removed;
        removed += found.end - mark.start;
        text = Cow::Owned(found.trial.text);
        current = found.trial.costed;
    }
    Ok((text, Some(current)))
}
