use std::ops::Range;

use jk_trans_text::kana_char::is_katakana_spelling;

use crate::dictionary::Dictionary;
use crate::token::{Token, joined_surface, pos};
use crate::transfer::normalize::NormalizedToken;

const JOINED_WORD_POS: &str = "名詞-普通名詞-一般";

fn is_word_separator(token: &NormalizedToken) -> bool {
    matches!(token.token.surface.as_ref(), "・" | "-" | "‐" | "=")
}

fn katakana_run_end(tokens: &[NormalizedToken], start: usize) -> usize {
    let mut end = start;
    while tokens.get(end).is_some_and(|item| is_katakana_spelling(&item.token.surface))
        && (end == start || tokens[end - 1].touches(&tokens[end]))
    {
        end += 1;
    }
    end
}

fn touching_separator(tokens: &[NormalizedToken], before: usize, at: usize) -> bool {
    tokens.get(at).is_some_and(is_word_separator)
        && tokens.get(before).is_some_and(|item| item.touches(&tokens[at]))
}

fn continues_word(tokens: &[NormalizedToken], at: usize) -> bool {
    at.checked_sub(1).is_some_and(|before| {
        let previous = &tokens[before];
        previous.touches(&tokens[at])
            && (is_word_separator(previous) || is_katakana_spelling(&previous.token.surface))
    })
}

fn are_two_person_names(left: &[Token], right: &[Token]) -> bool {
    let is_name = |part: &[Token]| {
        matches!(part, [only] if only.is(pos::NOUN_PROPER_PERSON_GENERAL))
    };
    is_name(left) && is_name(right)
}

struct SeparatedWord {
    replaced: Range<usize>,
    with: NormalizedToken,
}

fn separated_word_at(
    tokens: &[NormalizedToken],
    start: usize,
    dictionary: &Dictionary,
) -> Option<SeparatedWord> {
    let separator = katakana_run_end(tokens, start);
    if separator == start
        || continues_word(tokens, start)
        || !touching_separator(tokens, separator - 1, separator)
    {
        return None;
    }
    let right = separator + 1;
    let end = katakana_run_end(tokens, right);
    let joins_right = end > right && tokens[separator].touches(&tokens[right]);
    if !joins_right || touching_separator(tokens, end - 1, end) {
        return None;
    }
    let spelled: Vec<Token> = tokens[start..end].iter().map(|item| item.token.clone()).collect();
    let (left, after) = (&spelled[..separator - start], &spelled[right - start..]);
    let joined: String = [left, after]
        .iter()
        .map(|part| joined_surface(part))
        .collect();
    let written = joined_surface(&spelled);
    if !dictionary.has_compound_key(&joined) || dictionary.has_compound_key(&written) {
        return None;
    }
    let keeps_boundary = || {
        dictionary.lookup(&joined, JOINED_WORD_POS).is_some_and(|row| row.korean.contains(' '))
    };
    if are_two_person_names(left, after) && !keeps_boundary() {
        return None;
    }
    let mut token = Token::new(&joined, JOINED_WORD_POS, &joined);
    token.kana = joined.as_str().into();
    token.lemma_kana = joined.as_str().into();
    token.orth_base = joined.as_str().into();
    let source_range = tokens[start].source_range.start..tokens[end - 1].source_range.end;
    Some(SeparatedWord { replaced: start..end, with: NormalizedToken { token, source_range } })
}

pub fn join_separated_loanwords(
    mut tokens: Vec<NormalizedToken>,
    dictionary: &Dictionary,
) -> Vec<NormalizedToken> {
    let mut at = 0;
    while at < tokens.len() {
        if let Some(word) = separated_word_at(&tokens, at, dictionary) {
            tokens.splice(word.replaced, [word.with]);
        }
        at += 1;
    }
    tokens
}
