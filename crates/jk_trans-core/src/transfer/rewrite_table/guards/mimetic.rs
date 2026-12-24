use crate::conjugate::PredKind;
use crate::dictionary::Dictionary;
use crate::gloss_shape::GlossShape;
use crate::kana::is_reduplicated_kana;
use crate::token::Token;
use crate::transfer::lexicon::rows_over_keys;

const SHAPED_ROW_POS: &str = "形状詞-一般";

fn has_predicate_shaped_row(dictionary: &Dictionary, token: &Token) -> bool {
    let keys = [token.lemma.as_ref(), token.lemma_base(), token.surface.as_ref()];
    rows_over_keys(dictionary, token, keys, SHAPED_ROW_POS)
        .next()
        .is_some_and(|entry| entry.shape.has(GlossShape::PREDICATE))
}

pub fn mimetic_shaped_adverb(token: &Token, dictionary: &Dictionary) -> bool {
    is_reduplicated_kana(&token.surface) && has_predicate_shaped_row(dictionary, token)
}

pub fn descriptive_suru_verb(token: &Token, dictionary: &Dictionary) -> bool {
    dictionary
        .lookup(token.lemma.as_str(), "動詞")
        .is_some_and(|entry| entry.kind == Some(PredKind::Descriptive))
}
