use crate::dictionary::Dictionary;
use crate::token::Token;

pub fn classical_ri_phrase_absent(token: &Token, dictionary: &Dictionary) -> bool {
    dictionary.phrase(&format!("{}る", token.surface)).is_none()
}
