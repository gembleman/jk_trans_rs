use std::ops::Range;

use super::is_punctuation;
use super::line::Line;
use crate::kana;
use crate::kana::sound_word::{
    CryShape, drawls_on, drawn_cry, is_exclaiming, spell_sound_phrase,
};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, joined_surface, pos};

const LONG_SOUND_MARKS: [char; 2] = ['ー', '〜'];
const MAX_PLAIN_INTERJECTION_KINDS: usize = 3;
const MAX_KATAKANA_CORE_CHARS: usize = 2;
const PROLONGED_SOUND_MARK: char = 'ー';

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunPart {
    Sound { shaped: bool },
    Delimiter,
    Foreign,
}

fn is_sound_kana(character: char) -> bool {
    kana::is_kana_char(character) || LONG_SOUND_MARKS.contains(&character)
}

fn is_katakana_char(character: char) -> bool {
    matches!(character, 'ァ'..='ヶ')
}

fn has_sound_shape(surface: &str) -> bool {
    let (Some(first), Some(last)) = (surface.chars().next(), surface.chars().next_back()) else {
        return false;
    };
    surface.chars().all(|character| character == first)
        || LONG_SOUND_MARKS.contains(&last)
        || kana::is_small_kana_char(last)
}

fn distinct_characters(surface: &str) -> usize {
    surface.char_indices().filter(|&(at, character)| !surface[..at].contains(character)).count()
}

fn core_characters(surface: &str) -> usize {
    let is_core = |character: &char| {
        !kana::is_small_kana_char(*character) && !LONG_SOUND_MARKS.contains(character)
    };
    surface.chars().filter(is_core).count()
}

fn is_katakana_surface(surface: &str) -> bool {
    let is_katakana_or_mark =
        |character: char| is_katakana_char(character) || LONG_SOUND_MARKS.contains(&character);
    surface.chars().any(is_katakana_char) && surface.chars().all(is_katakana_or_mark)
}

fn is_katakana_word(token: &Token, surface: &str) -> bool {
    is_katakana_surface(surface)
        && (token.is(pos::NOUN_PROPER) || core_characters(surface) > MAX_KATAKANA_CORE_CHARS)
}

fn carries_sound(token: &Token) -> bool {
    token.is(pos::INTERJECTION)
        || token.is(pos::NOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::SUPPLEMENTARY_SYMBOL)
}

fn is_clipped_adverb(token: &Token) -> bool {
    let lemma = token.lemma_base_untagged();
    token.is(pos::ADVERB) && lemma != token.surface.as_ref() && !lemma.ends_with(['っ', 'ッ'])
}

fn is_sound_shaped(token: &Token, surface: &str) -> bool {
    let katakana_word = !token.is(pos::INTERJECTION) && is_katakana_word(token, surface);
    carries_sound(token) && !is_clipped_adverb(token) && !katakana_word && has_sound_shape(surface)
}

fn is_plain_interjection_sound(token: &Token, surface: &str) -> bool {
    token.is(pos::INTERJECTION) && distinct_characters(surface) <= MAX_PLAIN_INTERJECTION_KINDS
}

fn is_word_interjection(token: &Token, surface: &str) -> bool {
    token.is(pos::INTERJECTION)
        && (semantic_class::has(surface, SemClass::WordInterjection)
            || semantic_class::has(token.lemma_base_untagged(), SemClass::WordInterjection))
}

fn run_part(token: &Token) -> RunPart {
    let surface = token.surface.as_ref();
    if surface.is_empty() || !surface.chars().all(is_sound_kana) {
        return if is_punctuation(token) { RunPart::Delimiter } else { RunPart::Foreign };
    }
    if is_word_interjection(token, surface) {
        return RunPart::Delimiter;
    }
    let shaped =
        is_sound_shaped(token, surface) || semantic_class::has(surface, SemClass::SoundFragment);
    if shaped || is_plain_interjection_sound(token, surface) {
        RunPart::Sound { shaped }
    } else {
        RunPart::Foreign
    }
}

fn is_unbroken_before(line: Line, index: usize) -> bool {
    0 < index
        && index < line.tokens().len()
        && !line.gap_before(index)
        && !line.origins().barrier_before(index)
}

fn joins_sound_phrase(line: Line, index: usize) -> bool {
    let token = &line.tokens()[index];
    token.surface.chars().all(is_phrase_kana) && !token.is_stutter_start() && !token.mark.stutter_filler
}

fn is_phrase_kana(character: char) -> bool {
    kana::is_kana_char(character) || character == PROLONGED_SOUND_MARK
}

fn opens_sound_phrase(line: Line, start: usize) -> bool {
    start == 0
        || line.gap_before(start)
        || line.tokens()[start - 1].surface.chars().all(|character| !is_phrase_kana(character))
            && is_punctuation(&line.tokens()[start - 1])
}

fn closes_sound_phrase(line: Line, end: usize) -> bool {
    line.tokens().get(end).is_none_or(|token| {
        line.gap_before(end)
            || is_punctuation(token) && token.surface.chars().all(|character| !is_phrase_kana(character))
    })
}

pub(super) fn sound_phrase_at(line: Line, start: usize) -> Option<(usize, String)> {
    let tokens = line.tokens();
    if !opens_sound_phrase(line, start) {
        return None;
    }
    let mut end = start;
    while end < tokens.len() && (end == start || is_unbroken_before(line, end)) && joins_sound_phrase(line, end) {
        end += 1;
    }
    if end == start || !closes_sound_phrase(line, end) {
        return None;
    }
    let phrase = joined_surface(&tokens[start..end]);
    spell_sound_phrase(&phrase)
        .or_else(|| spell_cry(line, start..end))
        .map(|korean| (end, korean))
}

fn is_lexical(token: &Token) -> bool {
    let predicate = token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::ADVERB);
    let formal = semantic_class::has(token.lemma_base_untagged(), SemClass::FormalNounLemma);
    let noun = token.is(pos::NOUN) && !formal;
    let pronoun = token.is(pos::PRONOUN) && !token.surface.contains('ゃ');
    predicate || noun || pronoun
}

fn is_exclaimed_after(line: Line, end: usize) -> bool {
    line.tokens()[end..]
        .iter()
        .take_while(|token| is_punctuation(token))
        .any(|token| is_exclaiming(&token.surface))
}

fn is_answering_word(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    let lemma = token.lemma_base_untagged();
    let spelled_out = core_characters(surface) > 1;
    let names_a_word = !lemma.chars().all(is_sound_kana)
        || semantic_class::has(lemma, SemClass::WordInterjection);
    token.is(pos::INTERJECTION)
        && (semantic_class::has(surface, SemClass::WordInterjection)
            || spelled_out && names_a_word)
}

fn spell_cry(line: Line, span: Range<usize>) -> Option<String> {
    let phrase = line.origins().written_text(span.clone())?;
    let cry = drawn_cry(phrase)?;
    let tokens = &line.tokens()[span.clone()];
    let answers = |token| cry.shape != CryShape::Ei && is_answering_word(token);
    if tokens.iter().any(|token| is_lexical(token) || answers(token))
        || semantic_class::has(&cry.head, SemClass::WordInterjection)
    {
        return None;
    }
    let shaped = match cry.shape {
        CryShape::Ya | CryShape::Ei => {
            cry.strong || !tokens.iter().any(|token| token.is(pos::PRONOUN))
        }
        CryShape::Drawn => {
            tokens.iter().all(|token| token.is(pos::INTERJECTION) || is_punctuation(token))
                && tokens.iter().any(|token| run_part(token) == RunPart::Foreign)
        }
    };
    let closed = phrase.ends_with(['っ', 'ッ']) || is_exclaimed_after(line, span.end);
    (shaped && closed).then_some(cry.korean)
}

pub(super) fn is_drawl_of_word_interjection(line: Line, index: usize) -> bool {
    if !is_unbroken_before(line, index) {
        return false;
    }
    let (host, tail) = (&line.tokens()[index - 1], &line.tokens()[index]);
    host.is(pos::INTERJECTION)
        && tail.is(pos::INTERJECTION)
        && is_word_interjection(host, &host.surface)
        && drawls_on(&host.surface, &tail.surface)
}

pub(super) fn continues_sound_chunk(line: Line, span: Range<usize>) -> bool {
    let tokens = line.tokens();
    let Some(inside) = tokens.get(span.clone()).filter(|inside| !inside.is_empty()) else {
        return false;
    };
    let mut shaped = false;
    for token in inside {
        let RunPart::Sound { shaped: part_shape } = run_part(token) else {
            return false;
        };
        shaped |= part_shape;
    }
    let mut start = span.start;
    while is_unbroken_before(line, start) {
        match run_part(&tokens[start - 1]) {
            RunPart::Sound { shaped: part_shape } => {
                shaped |= part_shape;
                start -= 1;
            }
            RunPart::Delimiter => break,
            RunPart::Foreign => return false,
        }
    }
    if start == span.start {
        return false;
    }
    let mut end = span.end;
    while is_unbroken_before(line, end) {
        match run_part(&tokens[end]) {
            RunPart::Sound { shaped: part_shape } => {
                shaped |= part_shape;
                end += 1;
            }
            RunPart::Delimiter => break,
            RunPart::Foreign => return false,
        }
    }
    shaped
}
