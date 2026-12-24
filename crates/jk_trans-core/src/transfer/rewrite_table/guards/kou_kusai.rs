use crate::dictionary::Dictionary;
use crate::token::Token;

pub fn kou_overlay_present(_token: &Token, dictionary: &Dictionary) -> bool {
    dictionary.lookup("幸", "名詞").is_some_and(|entry| entry.korean == "코우")
}

pub fn kusai_adjective_listed(token: &Token, dictionary: &Dictionary) -> bool {
    dictionary.lookup(&format!("{}臭い", token.lemma), "形容詞").is_some()
}
