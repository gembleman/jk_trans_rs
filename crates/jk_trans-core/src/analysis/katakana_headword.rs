use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::table_schema::KATAKANA_OWN_HEADWORD;
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::transfer::token_repair::retag::set_word;

const SPELLING_COLUMN: usize = 0;
const LEMMA_COLUMN: usize = 1;

fn load_table() -> Result<HashSet<(&'static str, &'static str)>, String> {
    Ok(data_table::load_rows(&KATAKANA_OWN_HEADWORD)?
        .iter()
        .map(|row| (row.cell(SPELLING_COLUMN), row.cell(LEMMA_COLUMN)))
        .collect())
}

pub static TABLE: DataTable<HashSet<(&'static str, &'static str)>> = DataTable::new(load_table);

fn is_nominalized_verb(lemma: &str) -> bool {
    lemma.chars().any(|character| matches!(character, '\u{4e00}'..='\u{9fff}'))
        && lemma.ends_with(|character| matches!(character, 'ぁ'..='ゖ'))
}

fn marks_noun(next: &Token) -> bool {
    next.is(pos::CASE_PARTICLE)
        || next.is_lemma(pos::BINDING_PARTICLE, "は")
        || next.is_surface(pos::BINDING_PARTICLE, "も")
        || next.is_surface(pos::NOMINALIZING_PARTICLE, "の")
}

fn takes_own_headword(token: &Token, next: Option<&Token>) -> bool {
    if !token.is(pos::NOUN) || token.is(pos::NOUN_PROPER) {
        return false;
    }
    let lemma = token.lemma_base();
    TABLE.get().contains(&(token.surface.as_ref(), lemma))
        && (!is_nominalized_verb(lemma) || next.is_some_and(marks_noun))
}

fn is_attributive_na(next: &Token) -> bool {
    next.is_surface(pos::AUX_VERB, "な")
}

fn read_as_plain_noun(noun: &mut Token, next: Option<&mut Token>) {
    if !noun.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) || next.as_deref().is_some_and(is_attributive_na) {
        return;
    }
    noun.pos = pos!("名詞-普通名詞-一般");
    if let Some(particle) = next.filter(|next| next.is_surface(pos::AUX_VERB, "に")) {
        set_word(particle, "に", "助詞-格助詞");
    }
}

pub fn restore_own_headwords(tokens: &mut [NormalizedToken]) {
    for at in 0..tokens.len() {
        let (through_noun, after) = tokens.split_at_mut(at + 1);
        let noun = &mut through_noun[at].token;
        let next = after.first_mut().map(|next| &mut next.token);
        if takes_own_headword(noun, next.as_deref()) {
            noun.lemma = noun.surface.clone().into();
            read_as_plain_noun(noun, next);
        }
    }
}
