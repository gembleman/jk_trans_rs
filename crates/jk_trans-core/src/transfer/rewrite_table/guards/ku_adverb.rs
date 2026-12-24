use jk_trans_rules_ir::char_class::is_kanji;

use crate::dictionary::Dictionary;
use crate::token::Token;

const ADVERB_ENDING: &str = "く";
const ADJECTIVE_ENDING: &str = "い";
const ADJECTIVE_ROW_POS: &str = "形容詞";

pub fn ku_adverb_adjective_listed(token: &Token, dictionary: &Dictionary) -> bool {
    let Some(stem) = token.lemma_base().strip_suffix(ADVERB_ENDING) else { return false };
    stem.chars().any(is_kanji)
        && dictionary.has_exact_pos_entry(&format!("{stem}{ADJECTIVE_ENDING}"), ADJECTIVE_ROW_POS)
}
