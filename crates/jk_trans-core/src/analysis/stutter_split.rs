use std::ops::Range;

use jk_trans_rules_ir::char_class::{is_kana, is_kanji};
use jk_trans_text::kana_char::{KanaScript, hiragana_vowel, katakana_to_hiragana};

use super::char_view::CharView;
use crate::kana::is_small_kana_char;
use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::pos;
use crate::transfer::normalize::NormalizedToken;

const MIN_REPEATED_RUN: usize = 3;
const MIN_INTERJECTION_WORD_CHARS: usize = 3;

struct RepeatedKana {
    echo: char,
    boundaries: Vec<usize>,
    word_start: usize,
    run_end: usize,
}

impl RepeatedKana {
    fn is_echoed_by(&self, word: &NormalizedToken) -> bool {
        let reading = if word.token.kana.is_empty() {
            word.token.surface.as_ref()
        } else {
            word.token.kana.as_ref()
        };
        let cries = word.token.is(pos::INTERJECTION)
            && word.token.surface.chars().count() < MIN_INTERJECTION_WORD_CHARS;
        !cries
            && !word.token.is(pos::PARTICLE)
            && word.source_range.start == self.word_start
            && word.source_range.end > self.run_end
            && reading.chars().next().map(katakana_to_hiragana) == Some(self.echo)
    }
}

fn can_open_word(character: char) -> bool {
    KanaScript::of(character).is_some()
        && !is_small_kana_char(character)
        && !matches!(character, 'っ' | 'ッ' | 'ん' | 'ン')
}

fn is_vowel_letter(character: char) -> bool {
    let hiragana = katakana_to_hiragana(character);
    hiragana_vowel(hiragana) == Some(hiragana)
}

fn repeated_at(view: &CharView, run: Range<usize>) -> Option<RepeatedKana> {
    let echo = view.expect_char_at(run.start);
    let opens_phrase = run.start.checked_sub(1).is_none_or(|previous| {
        let before = view.expect_char_at(previous);
        !is_kana(before) && !is_kanji(before)
    });
    if !opens_phrase || run.len() < MIN_REPEATED_RUN || !can_open_word(echo) {
        return None;
    }
    let next = view.char_at(run.end)?;
    let respelled = katakana_to_hiragana(next) == katakana_to_hiragana(echo);
    let word = if is_kanji(next) || respelled {
        run.end
    } else if can_open_word(next) || (next == 'ん' && !is_vowel_letter(echo)) {
        run.end.checked_sub(1).filter(|_| !is_vowel_letter(echo))?
    } else {
        return None;
    };
    Some(RepeatedKana {
        echo: katakana_to_hiragana(echo),
        boundaries: (run.start + 1..=word).map(|index| view.byte_at(index)).collect(),
        word_start: view.byte_at(word),
        run_end: view.byte_at(run.end),
    })
}

fn repeated_kana(text: &str) -> Vec<RepeatedKana> {
    let view = CharView::new(text);
    let mut found = Vec::new();
    let mut index = 0;
    while index < view.len() {
        let first = view.expect_char_at(index);
        let end = view.run_end(index, |character| character == first);
        found.extend(repeated_at(&view, index..end));
        index = end;
    }
    found
}

pub(super) fn stutter_split_boundaries(
    analyzer: &MecabAnalyzer,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    let mut adopted: Vec<LatticeConstraint> = Vec::new();
    let mut latest = known;
    for repeated in repeated_kana(text) {
        let boundaries: Vec<LatticeConstraint> = repeated
            .boundaries
            .iter()
            .map(|&position| LatticeConstraint::Boundary(position, BoundaryKind::Token))
            .collect();
        let constraints: Vec<LatticeConstraint> =
            base.iter().chain(&adopted).chain(&boundaries).cloned().collect();
        let trial = analyzer.analyze_costed_with_constraints(text, &constraints)?;
        let Some(echoed) = trial.document.tokens.iter().find(|word| repeated.is_echoed_by(word))
        else {
            continue;
        };
        if reads_the_same_alone(analyzer, &text[repeated.word_start..], echoed)? {
            adopted.extend(boundaries);
            latest = Some(trial);
        }
    }
    Ok((adopted, latest))
}

fn reads_the_same_alone(
    analyzer: &MecabAnalyzer,
    word_on: &str,
    echoed: &NormalizedToken,
) -> Result<bool, MecabError> {
    let alone = analyzer.analyze_costed_with_constraints(word_on, &[])?;
    Ok(alone.document.tokens.first().is_some_and(|first| {
        first.token.surface == echoed.token.surface && first.token.lemma == echoed.token.lemma
    }))
}
