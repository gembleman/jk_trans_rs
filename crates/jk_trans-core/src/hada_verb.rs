use jk_trans_rules_ir::char_class::is_kanji;

use crate::data_table::DataTable;
use crate::fast_hash::HashMap;
use crate::nfkc::normalize_input_key;
use crate::table_schema::HADA_PREDICATES;

const NOUN_COLUMN: usize = 0;
const POS_COLUMN: usize = 1;
const SOURCE_COLUMN: usize = 2;
const HANJA_COLUMN: usize = 3;
const VERB_POS: &str = "동사";
const ADJECTIVE_POS: &str = "형용사";
const BASIC_SOURCE: &str = "basic";
const SOURCE_JOINER: char = '|';
const HANJA_JOINER: char = '|';
const ITERATION_MARK: char = '々';
const REPEATED_NOUN: &str = "the same noun and part of speech appear twice";
const MIN_BASIC_ADJECTIVE_SYLLABLES: usize = 2;

pub(crate) struct HadaNouns {
    verb_hanja: HashMap<&'static str, &'static str>,
    adjectives: HashMap<&'static str, HadaAdjective>,
    basic_adjective_of_origin: HashMap<&'static str, Option<&'static str>>,
}

struct HadaAdjective {
    hanja: &'static str,
    basic: bool,
}

impl HadaNouns {
    fn is_adjective_only(&self, noun: &str) -> bool {
        self.adjectives.contains_key(noun) && !self.verb_hanja.contains_key(noun)
    }
}

fn hanja_forms(hanja: &str) -> impl Iterator<Item = &str> {
    hanja.split(HANJA_JOINER).filter(|form| !form.is_empty())
}

fn comes_from_basic_dictionary(sources: &str) -> bool {
    sources.split(SOURCE_JOINER).any(|source| source == BASIC_SOURCE)
}

fn load_table() -> Result<HadaNouns, String> {
    let mut verb_hanja = HashMap::default();
    let mut adjectives = HashMap::default();
    for row in HADA_PREDICATES.read_rows(HADA_PREDICATES.text())? {
        let row = row?;
        let noun = row.cell(NOUN_COLUMN);
        let hanja = row.cell(HANJA_COLUMN);
        let repeated = match row.cell(POS_COLUMN) {
            VERB_POS => verb_hanja.insert(noun, hanja).is_some(),
            ADJECTIVE_POS => {
                let basic = comes_from_basic_dictionary(row.cell(SOURCE_COLUMN));
                adjectives.insert(noun, HadaAdjective { hanja, basic }).is_some()
            }
            _ => false,
        };
        if repeated {
            return Err(row.cell_error(NOUN_COLUMN, REPEATED_NOUN));
        }
    }
    let basic_adjective_of_origin = origin_index(&adjectives);
    Ok(HadaNouns { verb_hanja, adjectives, basic_adjective_of_origin })
}

fn origin_index(
    adjectives: &HashMap<&'static str, HadaAdjective>,
) -> HashMap<&'static str, Option<&'static str>> {
    let mut noun_of_origin: HashMap<&'static str, Option<&'static str>> = HashMap::default();
    for (&noun, adjective) in adjectives.iter().filter(|(_, adjective)| adjective.basic) {
        for origin in hanja_forms(adjective.hanja) {
            noun_of_origin
                .entry(origin)
                .and_modify(|found| {
                    if *found != Some(noun) {
                        *found = None;
                    }
                })
                .or_insert(Some(noun));
        }
    }
    noun_of_origin
}

pub(crate) static TABLE: DataTable<HadaNouns> = DataTable::new(load_table);

pub fn is_hada_verb(noun: &str) -> bool {
    TABLE.get().verb_hanja.contains_key(noun)
}

pub fn is_hada_adjective_only(noun: &str) -> bool {
    TABLE.get().is_adjective_only(noun)
}

pub fn is_hada_adjective_for(noun: &str, source_kanji: &str) -> bool {
    let table = TABLE.get();
    let source = normalize_input_key(source_kanji);
    let names_source = |hanja: &str| hanja_forms(hanja).any(|form| form == source.as_ref());
    if table.verb_hanja.get(noun).is_some_and(|hanja| names_source(hanja)) {
        false
    } else if table.adjectives.get(noun).is_some_and(|adjective| names_source(adjective.hanja)) {
        true
    } else {
        table.is_adjective_only(noun)
    }
}

fn head_kanji(surface: &str) -> String {
    let mut kanji = String::new();
    for character in surface.chars() {
        if character == ITERATION_MARK {
            if let Some(repeated) = kanji.chars().last() {
                kanji.push(repeated);
            }
        } else if is_kanji(character) {
            kanji.push(character);
        }
    }
    kanji
}

fn shares_kanji(form: &str, kanji: &str) -> bool {
    if form.chars().count() == kanji.chars().count() {
        form.chars().zip(kanji.chars()).any(|(origin, head)| origin == head)
    } else {
        form.chars().any(|origin| kanji.contains(origin))
    }
}

fn names_head_kanji(hanja: &str, head_surface: &str) -> bool {
    let kanji = head_kanji(head_surface);
    hanja.is_empty()
        || kanji.is_empty()
        || hanja.split(HANJA_JOINER).any(|form| shares_kanji(form, &kanji))
}

pub fn is_basic_hada_adjective(noun: &str, head_surface: &str) -> bool {
    noun.chars().count() >= MIN_BASIC_ADJECTIVE_SYLLABLES
        && TABLE
            .get()
            .adjectives
            .get(noun)
            .filter(|adjective| adjective.basic)
            .is_some_and(|adjective| names_head_kanji(adjective.hanja, head_surface))
}

pub fn is_attributive_hada_adjective(noun: &str, head_surface: &str, attributive: bool) -> bool {
    let takes_mimetic = attributive && crate::dictionary::is_reduplicated(noun);
    noun.chars().count() >= MIN_BASIC_ADJECTIVE_SYLLABLES
        && TABLE
            .get()
            .adjectives
            .get(noun)
            .filter(|adjective| adjective.basic || takes_mimetic)
            .is_some_and(|adjective| names_head_kanji(adjective.hanja, head_surface))
}

pub fn basic_adjective_named_by(head_surface: &str) -> Option<&'static str> {
    if !head_surface.chars().all(is_kanji) {
        return None;
    }
    let origin = head_kanji(head_surface);
    if origin.chars().count() < MIN_BASIC_ADJECTIVE_SYLLABLES {
        return None;
    }
    TABLE.get().basic_adjective_of_origin.get(origin.as_str()).copied().flatten()
}
