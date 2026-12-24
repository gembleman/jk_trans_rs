use crate::dictionary::Dictionary;
use crate::token::Token;

pub fn sugi_compound_noun_listed(token: &Token, dictionary: &Dictionary) -> bool {
    ["過ぎ", "すぎ"]
        .iter()
        .any(|sugi_form| dictionary.lookup(&format!("{}{sugi_form}", token.surface), "名詞").is_some())
}
