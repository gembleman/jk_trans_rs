use crate::dictionary::Dictionary;
use crate::token::Token;
use crate::transfer::grammar::nominal_chain::ShapedAdjective;

pub fn hada_adjective_listed(token: &Token, dictionary: &Dictionary) -> bool {
    ShapedAdjective::of_tari_head(dictionary, token).is_some()
}
