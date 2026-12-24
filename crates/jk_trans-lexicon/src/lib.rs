pub(crate) use jk_trans_text::{fast_hash, hangul, nfkc, table_schema};

pub mod adverb_verb;
pub mod class_cost_rows;
pub mod compound_rows;
pub mod conjugate;
pub mod dictionary;
pub mod dictionary_baked;
pub mod document_names;
pub mod gloss_shape;
pub mod hada_contraction;
pub mod japanese_reading;
pub mod ko_gloss;
pub mod korean_predicate_pos;
pub mod layer;
pub mod lex_record;
pub mod lexicon_data;
pub mod negation_potential;
pub mod negative_ability;
pub mod negation_site;
pub mod proper_noun;
pub mod sino_headwords;
pub mod word_tsv;

pub fn check_tables() -> Result<(), String> {
    adverb_verb::check()?;
    hada_contraction::check()?;
    korean_predicate_pos::check()?;
    negation_potential::check()?;
    negative_ability::check()?;
    negation_site::check()?;
    table_schema::check_wlsp_and_facet_tables()
}
