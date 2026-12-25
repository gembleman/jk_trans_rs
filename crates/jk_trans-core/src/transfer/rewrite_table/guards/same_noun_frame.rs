use crate::token::{Token, pos};
use crate::transfer::rewrite_table::guards::Neighbor;

const FIRST_AFTER: isize = 2;
const LAST_BEFORE: isize = -2;

fn is_noun_part(token: &Token) -> bool {
    token.is(pos::PREFIX) || (token.is(pos::NOUN) && !token.is(pos::NOUN_NUMERAL))
}

fn joins_next_noun(token: &Token) -> bool {
    token.is(pos::PREFIX)
        || token.is(pos::NOUN_PROPER)
        || token.is(pos::NOUN_COMMON_GENERAL)
        || token.is(pos::NOUN_COMMON_SURU_CAPABLE)
}

pub fn framed_by_same_noun(near: Neighbor) -> bool {
    let width = (0..)
        .map_while(|ahead| near(FIRST_AFTER + ahead).filter(|token| is_noun_part(token)))
        .count() as isize;
    let first_before = LAST_BEFORE + 1 - width;
    let joined = near(first_before - 1).is_some_and(joins_next_noun);
    let repeats = |at: isize| {
        let pair = near(first_before + at).zip(near(FIRST_AFTER + at));
        pair.is_some_and(|(before, after)| before.lemma == after.lemma)
    };
    width > 0 && !joined && (0..width).all(repeats)
}
