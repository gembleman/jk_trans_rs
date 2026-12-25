#[macro_export]
macro_rules! pos {
    ($text:expr) => {{
        static CELL: std::sync::OnceLock<$crate::token::Pos> = std::sync::OnceLock::new();
        *CELL.get_or_init(|| $crate::token::Pos::of($text))
    }};
}

#[macro_export]
macro_rules! ctype {
    ($text:expr) => {{
        static CELL: std::sync::OnceLock<$crate::token::CType> = std::sync::OnceLock::new();
        *CELL.get_or_init(|| $crate::token::CType::of($text))
    }};
}

pub use jk_trans_lexicon::{
    conjugate, dictionary, document_names, gloss_shape, ko_gloss, layer, proper_noun,
};
pub use jk_trans_rules_ir::rewrite_ir;
pub use jk_trans_text::{fast_hash, nfkc, quote_mark, rewrite, symbol_table, table_schema};
pub use dictionary::{Dictionary, DictionaryError, EntryRef};
pub use mecab::MecabError;
pub use token::{CType, Pos, Token, TokenText};
pub use effects::report_memo_fault;
pub use transfer::{Options, PoliteStyle};

pub mod active_passive_verbs;
pub mod adnominal_state;
pub mod adopt_policy;
pub mod analysis;
pub mod baked_cache;
pub mod case_frame;
pub mod control;
pub(crate) mod effects;
pub mod data_table;
pub mod feature_dump;
pub mod genitive_particle;
pub mod gloss_choice;
pub mod gloss_predicate;
pub mod own_error;
pub mod hada_verb;
pub mod hangul;
pub mod hou_person;
pub mod ja_form;
pub mod ja_head;
pub mod kana;
pub mod kana_names;
pub mod kanji_names;
pub mod kara_intent;
pub mod tame_intent;
pub mod markup;
pub mod last_resort;
pub mod lasting_state_stems;
pub mod plain_you_na_nouns;
pub mod katakana_fragments;
pub mod katakana_spellings;
pub mod katakana_words;
pub mod korean_names;
pub mod korean_verb;
pub mod lemma;
pub mod linear_model;
pub mod mecab;
pub mod ops;
pub mod native_passive;
pub mod noun_class;
pub mod noun_facet;
pub mod rank_fork;
pub mod rules_data;
pub mod runtime_env;
pub mod sense_choice;
pub mod sense_keys;
pub mod semantic_class;
pub mod symbol_map;
pub mod symbols;
pub mod de_role;
pub mod tatte_reading;
pub mod rareru_ability;
pub mod to_role;
pub mod te_link;
pub mod comma_modifier;
mod bracket_clause;
mod space_clause_end;
pub mod teiru_aspect;
pub mod time_e_rate;
pub mod token;
pub mod token_memo;
pub mod token_text;
pub mod transfer;
pub mod adnominal_noun;
pub mod head_noun_tense;
pub mod passive_use;
pub mod sahen_active;
pub mod sahen_causing_noun;
pub mod sahen_passive;
pub mod suru_noun;
pub mod rule_lemma_reading;
pub mod unidic_verb;
pub mod verb_government;
pub mod verb_sense;
pub mod verb_transitivity;

pub use adopt_policy::{remaining_japanese, shown_japanese};
pub use ops::{CORE_OPS, ops_count};
