use jk_trans_rules_ir::char_class::is_kanji;

use crate::token::{RetagMark, Token, pos};
use crate::transfer::normalize::NormalizedToken;

fn is_kana_spelling_of_kanji_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_GENERAL)
        && token.surface.chars().all(|character| matches!(character, 'ぁ'..='ゖ'))
        && token.lemma_base().chars().any(is_kanji)
}

fn ends_in_kanji_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON) && token.surface.chars().next_back().is_some_and(is_kanji)
}

pub fn mark(tokens: &mut [NormalizedToken]) {
    for at in 1..tokens.len() {
        let joined = tokens[at - 1].touches(&tokens[at]);
        if joined
            && ends_in_kanji_noun(&tokens[at - 1].token)
            && is_kana_spelling_of_kanji_noun(&tokens[at].token)
        {
            tokens[at].token.mark.retag = Some(RetagMark::RenyouNoun);
        }
    }
}
