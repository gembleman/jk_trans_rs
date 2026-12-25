use std::ops::Range;

use crate::ja_form::JaForm;
use crate::mecab::{CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::pos;
use crate::transfer::normalize::NormalizedToken;
use jk_trans_text::kana_char::{is_small_vowel, katakana_to_hiragana};

use super::elongation::{PROLONGED_SOUND_MARK, SOKUON, is_kana_or_kanji};
use super::hiragana_vowel;

const COMMAND_VOWEL: char = 'え';
const CLOSING_MARK: char = '！';
const COMMAND_FEATURE: &str = "動詞,*,*,*,*,命令形";
const MIN_COMMAND_CHARS: usize = 2;

fn is_drawn_close(character: char) -> bool {
    SOKUON.contains(&character)
        || character == PROLONGED_SOUND_MARK
        || is_small_vowel(katakana_to_hiragana(character))
}

fn ends_in_command_vowel(character: char) -> bool {
    !is_drawn_close(character)
        && hiragana_vowel(katakana_to_hiragana(character)) == Some(COMMAND_VOWEL)
}

fn drawn_closes(text: &str) -> Vec<Range<usize>> {
    let mut closes: Vec<Range<usize>> = Vec::new();
    for (start, _) in text.match_indices(is_drawn_close) {
        if closes.last().is_some_and(|close| start < close.end) {
            continue;
        }
        let rest = text[start..].trim_start_matches(is_drawn_close);
        if text[..start].ends_with(ends_in_command_vowel) && !rest.starts_with(is_kana_or_kanji) {
            closes.push(start..text.len() - rest.len());
        }
    }
    closes
}

fn may_be_command(text: &str, found: &NormalizedToken, close: &Range<usize>) -> bool {
    let range = &found.source_range;
    if range.start >= close.start || range.end < close.start || range.end > close.end {
        return false;
    }
    let commands_already = range.end == close.start && found.token.form.is(JaForm::Imperative);
    text[close.start..range.end].chars().all(|character| SOKUON.contains(&character))
        && found.token.is(pos::VERB | pos::NOUN)
        && !found.token.is(pos::NOUN_PROPER)
        && !commands_already
        && text[range.start..close.start].chars().count() >= MIN_COMMAND_CHARS
}

fn exclaimed(text: &str, closes: &[Range<usize>]) -> String {
    let closing = |at: usize| closes.iter().any(|close| close.contains(&at));
    text.char_indices()
        .map(|(at, character)| if closing(at) { CLOSING_MARK } else { character })
        .collect()
}

pub(super) fn closing_command_readings(
    analyzer: &MecabAnalyzer,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    let closes = drawn_closes(text);
    if closes.is_empty() {
        return Ok((Vec::new(), known));
    }
    let costed = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let sites: Vec<(usize, usize)> = closes
        .iter()
        .filter_map(|close| {
            let mut tokens = costed.document.tokens.iter();
            let found = tokens.find(|found| may_be_command(text, found, close))?;
            Some((found.source_range.start, close.start))
        })
        .collect();
    if sites.is_empty() {
        return Ok((Vec::new(), Some(costed)));
    }
    let trial = analyzer.analyze_costed_with_constraints(&exclaimed(text, &closes), base)?;
    let constraints = sites
        .into_iter()
        .filter(|&(start, end)| {
            trial.document.tokens.iter().any(|found| {
                found.source_range == (start..end)
                    && found.token.is(pos::VERB)
                    && found.token.form.is(JaForm::Imperative)
            })
        })
        .map(|(start, end)| LatticeConstraint::Feature { start, end, feature: COMMAND_FEATURE })
        .collect();
    Ok((constraints, Some(costed)))
}
