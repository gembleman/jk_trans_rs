use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use crate::transfer::is_small_kana_tail;
pub use jk_trans_text::kana_char::katakana_to_hiragana;

struct ElongationSite<'a> {
    tokens: &'a [NormalizedToken],
    marks: &'a [bool],
    index: usize,
    last: char,
}

impl<'a> ElongationSite<'a> {
    fn token(&self) -> &'a Token {
        &self.tokens[self.index].token
    }

    fn previous(&self) -> &'a Token {
        &self.tokens[self.index - 1].token
    }

    fn previous_marked(&self) -> bool {
        self.marks[self.index - 1]
    }

    fn next(&self) -> Option<&'a Token> {
        self.tokens.get(self.index + 1).map(|next| &next.token)
    }

    fn last_vowel(&self) -> Option<char> {
        crate::analysis::hiragana_vowel(katakana_to_hiragana(self.last))
    }
}

fn is_small_vowel_kana(ch: char) -> bool {
    matches!(ch, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ')
}

fn is_elongation_u(ch: char) -> bool {
    matches!(ch, 'う' | 'ぅ' | 'ウ' | 'ゥ')
}

fn previous_allows_small_vowel(site: &ElongationSite) -> bool {
    let previous = site.previous();
    site.previous_marked()
        || previous.is_predicate_word()
        || previous.is(pos::INTERJECTION)
        || previous.is(pos::ADVERB)
        || is_small_kana_tail(previous)
}

fn adjective_before_particle_of_no_ya(site: &ElongationSite) -> bool {
    site.token().is(pos::ADJECTIVE)
        && site.next().is_some_and(|next| {
            (next.is(pos::FINAL_PARTICLE) || next.is(pos::NOMINALIZING_PARTICLE))
                && next.surface.starts_with(['の', 'や'])
        })
}

fn adverb_before_particle(site: &ElongationSite) -> bool {
    site.previous().is(pos::ADVERB) && site.next().is_some_and(|next| next.is(pos::PARTICLE))
}

fn small_vowels_match_previous(site: &ElongationSite) -> bool {
    is_small_vowel_kana(site.last)
        || site.last_vowel().is_some_and(|vowel| {
            site.token().surface.chars().all(|ch| crate::analysis::hiragana_vowel(ch) == Some(vowel))
        })
}

fn mark_small_vowel(site: &ElongationSite) -> bool {
    site.token().surface.chars().all(is_small_vowel_kana)
        && previous_allows_small_vowel(site)
        && !adjective_before_particle_of_no_ya(site)
        && !adverb_before_particle(site)
        && small_vowels_match_previous(site)
}

fn mark_vowel_echo(site: &ElongationSite) -> bool {
    let token = site.token();
    let Some(first) = token.surface.chars().next() else {
        return false;
    };
    site.previous_marked()
        && (token.is(pos::FINAL_PARTICLE) || token.is(pos::INTERJECTION))
        && matches!(first, 'あ' | 'い' | 'う' | 'え' | 'お')
        && token.surface.chars().all(|ch| ch == first)
        && site.last_vowel() == Some(first)
}

fn is_u_tail(token: &Token) -> bool {
    (token.is(pos::INTERJECTION) || token.is(pos::ADVERB))
        && token.surface.chars().all(|ch| is_elongation_u(ch) || matches!(ch, 'っ' | 'ッ' | 'ー'))
        && token.surface.chars().any(is_elongation_u)
}

fn mark_u_tail(site: &ElongationSite) -> bool {
    let previous = site.previous();
    is_u_tail(site.token())
        && is_elongation_u(site.last)
        && (site.previous_marked()
            || (previous.is_predicate_word()
                && (previous.form.is(JaForm::Terminal) || previous.form.is(JaForm::Adnominal))))
}

fn elongation_mark_at(tokens: &[NormalizedToken], marks: &[bool], index: usize) -> bool {
    let token = &tokens[index].token;
    let previous = &tokens[index - 1];
    if !previous.touches(&tokens[index]) || token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is_vacant() {
        return false;
    }
    let Some(last) = previous.token.surface.chars().next_back() else {
        return false;
    };
    let site = ElongationSite { tokens, marks, index, last };
    mark_small_vowel(&site) || mark_vowel_echo(&site) || mark_u_tail(&site)
}

pub fn elongation_marks(tokens: &[NormalizedToken]) -> Vec<bool> {
    let mut marks = vec![false; tokens.len()];
    for index in 1..tokens.len() {
        marks[index] = elongation_mark_at(tokens, &marks, index);
    }
    marks
}
