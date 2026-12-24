use crate::dictionary::Dictionary;
use crate::gloss_choice::switched_claim;
use crate::own_error;
use crate::token::Token;
use crate::transfer::lexicon::{peek_content_word, unchosen_content_word};
use super::{sino_word_reading, sino_word_syllables};

pub fn has_context_gloss(token: &Token) -> bool {
    switched_claim(token).is_some() || own_error::is_switched(token)
}

pub fn sino_present_gloss(dictionary: &Dictionary, token: &Token) -> Option<String> {
    let present = unchosen_content_word(dictionary, token)?.korean;
    sino_word_reading(&token.surface).filter(|reading| reading == present)
}

pub fn context_gloss_holding_next<'dict>(
    dictionary: &'dict Dictionary,
    token: &Token,
    next: &Token,
) -> Option<&'dict str> {
    if !has_context_gloss(token) {
        return None;
    }
    let chosen = peek_content_word(dictionary, token)?.korean;
    let present = unchosen_content_word(dictionary, token)?.korean;
    let holds = |word: &str| {
        !word.is_empty() && chosen != word && chosen.ends_with(word) && !present.ends_with(word)
    };
    let next_gloss = peek_content_word(dictionary, next).map(|entry| entry.korean);
    let is_held = next_gloss.is_some_and(holds)
        || sino_word_syllables(&next.surface).is_some_and(|syllables| holds(&syllables));
    is_held.then_some(chosen)
}
