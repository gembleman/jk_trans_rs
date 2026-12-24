use crate::dictionary::Dictionary;
use crate::token::Token;
use crate::transfer::lexicon::is_moushiwake_noun;

const NAI_ADJECTIVE_ENDING: &str = "無い";
const ADJECTIVE_ROW_POS: &str = "形容詞";

pub fn nai_idiom_noun_listed(token: &Token, dictionary: &Dictionary) -> bool {
    let key = format!("{}{NAI_ADJECTIVE_ENDING}", token.lemma_base());
    !is_moushiwake_noun(token) && dictionary.has_exact_pos_entry(&key, ADJECTIVE_ROW_POS)
}
