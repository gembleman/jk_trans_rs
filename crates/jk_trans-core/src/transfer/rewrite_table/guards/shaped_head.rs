use crate::dictionary::Dictionary;
use crate::token::Token;
use crate::transfer::grammar::nominal_chain::shaped_adjective;
use crate::transfer::lexicon::contains_punctuation;

pub fn shaped_predicate_head(token: &Token, dictionary: &Dictionary) -> bool {
    !contains_punctuation(&token.surface) && shaped_adjective(dictionary, token).is_some()
}
