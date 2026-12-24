use std::sync::OnceLock;

use crate::conjugate::is_existence_stem;
use crate::fast_hash::HashMap;
use crate::table_schema::KOREAN_PREDICATE_POS;

const LEMMA_COLUMN: usize = 0;
const POS_COLUMN: usize = 1;
const SOURCE_COLUMN: usize = 2;
const ADJECTIVE_POS: &str = "adjective";
const SOURCE_JOINER: char = '|';
const BASIC_SOURCE: &str = "basic";
const EOJEOL_SEPARATOR: char = ' ';
const DICTIONARY_ENDING: char = '다';

pub fn reads_as_adjective(phrase: &str) -> bool {
    let head = phrase.rsplit(EOJEOL_SEPARATOR).next().unwrap_or(phrase);
    let is_existence = head.strip_suffix(DICTIONARY_ENDING).is_some_and(is_existence_stem);
    !is_existence && adjectives().contains_key(head)
}

pub fn is_basic_adjective(word: &str) -> bool {
    adjectives().get(word).copied().unwrap_or(false)
}

pub fn check() -> Result<(), String> {
    adjectives_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn adjectives() -> &'static HashMap<&'static str, bool> {
    adjectives_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn adjectives_result() -> &'static Result<HashMap<&'static str, bool>, String> {
    static ADJECTIVES: OnceLock<Result<HashMap<&'static str, bool>, String>> = OnceLock::new();
    ADJECTIVES.get_or_init(load_adjectives)
}

fn load_adjectives() -> Result<HashMap<&'static str, bool>, String> {
    let rows = KOREAN_PREDICATE_POS.rows(KOREAN_PREDICATE_POS.text())?;
    Ok(rows
        .iter()
        .filter(|row| row.cell(POS_COLUMN) == ADJECTIVE_POS)
        .map(|row| {
            let basic = row.cell(SOURCE_COLUMN).split(SOURCE_JOINER).any(|at| at == BASIC_SOURCE);
            (row.cell(LEMMA_COLUMN), basic)
        })
        .collect())
}
