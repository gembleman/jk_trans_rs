use jk_trans_text::kanji_char::is_unified_kanji;
use crate::hangul::Syllable;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use super::ResolveCx;
use crate::token::Token;
use crate::transfer::grammar::nominal_chain::{NominalWord, is_name_honorific, sino_name_context_reading};

struct Neighborhood {
    joins_previous: bool,
    joins_next: bool,
}

struct Region {
    start: usize,
    end: usize,
}

fn is_predicate_not_copula(token: &Token) -> bool {
    token.is_predicate_word()
        && !(token.is(pos::AUX_VERB) && semantic_class::has_base(&token.lemma, SemClass::DesuDaLemma))
}

fn is_nominal_part(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::PREFIX) || token.is(pos::SUFFIX_NOMINAL)
}

fn is_single_kanji_part(token: &Token) -> bool {
    (token.is(pos::NOUN) || token.is(pos::PREFIX))
        && token.surface.chars().count() == 1
        && token.surface.chars().all(is_unified_kanji)
}

fn is_single_kanji_suffix_or_part(token: &Token) -> bool {
    is_single_kanji_part(token)
        || (token.is(pos::SUFFIX_NOMINAL)
            && token.surface.chars().count() == 1
            && token.surface.chars().all(is_unified_kanji))
}

fn neighborhood(cx: &ResolveCx, region_start: usize, at: usize) -> Option<Neighborhood> {
    let token = &cx.line.tokens()[at];
    if !is_nominal_part(token) {
        return None;
    }
    let previous = (at > 0 && !cx.line.gap_before(at)).then(|| &cx.line.tokens()[at - 1]);
    let next = cx.line.tokens().get(at + 1).filter(|_| !cx.line.gap_before(at + 1));
    let verbal_before_in_region = at > region_start
        && previous.is_some_and(Token::is_predicate_word);
    if verbal_before_in_region || next.is_some_and(is_predicate_not_copula) {
        return None;
    }
    let after_noun = previous.is_some_and(|before| before.is(pos::NOUN) || before.is(pos::PREFIX));
    let before_suffix = next.is_some_and(|after| is_name_honorific(after) || after.is(pos::SUFFIX_NOMINAL));
    let before_name_part = next.is_some_and(|after| after.is(pos::NOUN_PROPER) || after.is(pos::PREFIX) || is_single_kanji_part(after));
    if !(after_noun || before_suffix || before_name_part) {
        return None;
    }
    Some(Neighborhood {
        joins_previous: after_noun,
        joins_next: !after_noun && next.is_some_and(is_single_kanji_suffix_or_part),
    })
}

fn split_kanji_head(text: &str) -> Option<(&str, &str)> {
    let head_len = text
        .trim_start()
        .find(|c: char| !is_unified_kanji(c))
        .unwrap_or(text.trim_start().len());
    let head = &text.trim_start()[..head_len];
    let rest = &text.trim_start()[head_len..];
    let korean_rest = rest.chars().all(|c| c == ' ' || Syllable::from_char(c).is_some());
    (!head.is_empty() && korean_rest).then_some((head, rest))
}

fn token_of_head(cx: &ResolveCx, region: &Region, head: &str) -> Option<usize> {
    (region.start..region.end).find(|&at| cx.line.tokens()[at].surface.as_ref() == head)
}

pub(super) fn read_word(cx: &ResolveCx, start: usize, end: usize, text: &str) -> Option<String> {
    let region = Region { start, end };
    let (head, _) = split_kanji_head(text)?;
    let at = token_of_head(cx, &region, head)?;
    let around = neighborhood(cx, start, at)?;
    let reading = sino_name_context_reading(head, !around.joins_previous)?;
    Some(text.replacen(head, &reading, 1))
}

pub(super) fn read_chain_word(cx: &ResolveCx, start: usize, end: usize, words: &mut [NominalWord], index: usize) -> bool {
    let region = Region { start, end };
    let text = words[index].korean.as_str();
    let Some((head, _)) = split_kanji_head(text) else {
        return false;
    };
    let Some(at) = token_of_head(cx, &region, head) else {
        return false;
    };
    let Some(around) = neighborhood(cx, start, at) else {
        return false;
    };
    let previous_ends_in_hangul = index > 0
        && words[index - 1].korean.chars().last().is_some_and(|c| Syllable::from_char(c).is_some());
    let joins_previous = around.joins_previous && previous_ends_in_hangul;
    let Some(reading) = sino_name_context_reading(head, !around.joins_previous) else {
        return false;
    };
    let rewritten = text.replacen(head, &reading, 1);
    words[index].set_text(rewritten);
    if joins_previous {
        words[index - 1].tight_end = true;
        words[index].tight_start = true;
    }
    let next_starts_in_hangul = words
        .get(index + 1)
        .and_then(|word| word.korean.chars().next())
        .is_some_and(|c| Syllable::from_char(c).is_some());
    if around.joins_next && next_starts_in_hangul {
        words[index].tight_end = true;
        words[index + 1].tight_start = true;
    }
    true
}

pub(super) fn syllable_of_single_kanji(cx: &ResolveCx, start: usize, end: usize, text: &str) -> Option<char> {
    let [token] = cx.line.tokens().get(start..end)? else {
        return None;
    };
    let mark_follows = cx.line.tokens().get(end).is_some_and(|next| next.surface.as_ref() == "々");
    let mut syllables = text.trim().chars();
    let syllable = syllables.next().filter(|c| Syllable::from_char(*c).is_some());
    (mark_follows && is_single_kanji_part(token) && syllables.next().is_none()).then_some(syllable).flatten()
}

pub(super) fn repeat_iteration_mark(cx: &ResolveCx, start: usize, end: usize, words: &mut [NominalWord], index: usize) -> bool {
    let mark_at = (start..end).find(|&at| cx.line.tokens()[at].surface.as_ref() == "々");
    let single_kanji_before = mark_at
        .filter(|&at| at > start && !cx.line.gap_before(at))
        .is_some_and(|at| is_single_kanji_part(&cx.line.tokens()[at - 1]));
    let syllable = (index > 0)
        .then(|| words[index - 1].korean.trim())
        .filter(|previous| previous.chars().count() == 1)
        .and_then(|previous| previous.chars().next())
        .filter(|c| Syllable::from_char(*c).is_some());
    let Some(syllable) = syllable.filter(|_| single_kanji_before) else {
        return false;
    };
    words[index].set_text(syllable.to_string());
    words[index - 1].tight_end = true;
    words[index].tight_start = true;
    true
}
