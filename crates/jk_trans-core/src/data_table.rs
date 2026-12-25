use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::fast_hash::HashMap;
use crate::table_schema::QUOTE_HEAD;

pub use crate::table_schema::{Row, TableSchema};

pub struct DataTable<T> {
    load: fn() -> Result<T, String>,
    cell: OnceLock<Result<T, String>>,
}

impl<T> DataTable<T> {
    pub const fn new(load: fn() -> Result<T, String>) -> Self {
        Self { load, cell: OnceLock::new() }
    }

    pub fn get(&self) -> &T {
        self.loaded().as_ref().unwrap_or_else(|error| panic!("{error}"))
    }

    pub fn check(&self) -> Result<(), String> {
        self.loaded().as_ref().map(|_| ()).map_err(Clone::clone)
    }

    fn loaded(&self) -> &Result<T, String> {
        self.cell.get_or_init(self.load)
    }
}

pub trait CheckTable: Sync {
    fn check(&self) -> Result<(), String>;
}

impl<T: Send + Sync> CheckTable for DataTable<T> {
    fn check(&self) -> Result<(), String> {
        self.check()
    }
}

const TABLE_CHECK_THREADS: usize = 4;

static ALL_TABLES: &[&dyn CheckTable] = &[
    &crate::ja_form::TABLE,
    &crate::kana::loan_gloss::TABLE,
    &crate::kana::learned::TABLE,
    &crate::kana::LITERAL_TABLE,
    &crate::rank_fork::TABLE,
    &crate::verb_government::TABLE,
    &crate::verb_government::OBJECT_DEMAND_BY_STEM,
    &crate::verb_government::NI_ARGUMENT_VERBS,
    &crate::noun_class::TABLE,
    &crate::noun_facet::RANGES_TABLE,
    &crate::noun_facet::TABLE,
    &crate::hada_verb::TABLE,
    &crate::korean_verb::TABLE,
    &crate::unidic_verb::TABLE,
    &crate::rule_lemma_reading::TABLE,
    &crate::analysis::korean_place::TABLE,
    &crate::katakana_fragments::TABLE,
    &crate::kana_names::TABLE,
    &crate::kanji_names::TABLE,
    &crate::kanji_names::UNIT_TABLE,
    &crate::analysis::katakana_headword::TABLE,
    &crate::katakana_spellings::TABLE,
    &crate::katakana_words::TABLE,
    &crate::korean_names::TABLE,
    &crate::time_e_rate::TABLE,
    &crate::time_e_rate::JA_TABLE,
    &crate::transfer::particle_omission::RULES,
    &crate::transfer::particle_omission::WEIGHTS,
    &crate::teiru_aspect::TABLE,
    &crate::teiru_aspect::WEIGHTS,
    &crate::teiru_aspect::MODEL,
    &crate::teiru_aspect::PAST_WEIGHTS,
    &crate::teiru_aspect::PAST_MODEL,
    &crate::te_link::WEIGHTS,
    &crate::comma_modifier::WEIGHTS,
    &crate::comma_modifier::MODEL,
    &crate::te_link::TE_MODEL,
    &crate::te_link::STEM_MODEL,
    &crate::de_role::WEIGHTS,
    &crate::de_role::MODEL,
    &crate::tatte_reading::WEIGHTS,
    &crate::tatte_reading::MODEL,
    &crate::rareru_ability::WEIGHTS,
    &crate::rareru_ability::MODEL,
    &crate::to_role::WEIGHTS,
    &crate::to_role::MODEL,
    &crate::to_role::QUOTED_CLAUSE_VERBS,
    &crate::transfer::grammar::predicate_chain::tame::CAUSE_VERBS,
    &crate::genitive_particle::WEIGHTS,
    &crate::genitive_particle::MODEL,
    &crate::kara_intent::WEIGHTS,
    &crate::kara_intent::MODEL,
    &crate::tame_intent::WEIGHTS,
    &crate::tame_intent::MODEL,
    &crate::active_passive_verbs::TABLE,
    &crate::passive_use::IN_USE,
    &crate::passive_use::UNDERGO,
    &crate::adnominal_state::TABLE,
    &crate::verb_transitivity::TABLE,
    &crate::suru_noun::TABLE,
    &crate::adnominal_noun::TABLE,
    &crate::sahen_causing_noun::TABLE,
    &crate::head_noun_tense::TABLE,
    &crate::lasting_state_stems::TABLE,
    &crate::plain_you_na_nouns::TABLE,
    &crate::native_passive::TABLE,
    &crate::sahen_active::TABLE,
    &crate::sahen_passive::TABLE,
    &crate::transfer::lexical_passive::TABLE,
    &crate::transfer::grammar::nominal_chain::affix_tight::TABLE,
    &crate::transfer::grammar::nominal_chain::na_adnominal::TABLE,
    &crate::transfer::grammar::nominal_chain::nominal_predicate::HONORIFIC_HOST_ROWS,
    &crate::transfer::grammar::nominal_chain::content::person_host::PERSON_HONORIFIC_HOSTS,
    &crate::transfer::grammar::nominal_chain::content::person_host::PERSON_HOST_SUFFIXES,
    &crate::transfer::grammar::nominal_chain::reading::READING_VALUES,
    &crate::transfer::grammar::nominal_chain::reading::HANJA_VARIANT_READINGS,
    &crate::transfer::grammar::nominal_chain::reading::APPROXIMATE_PAIRS,
    &crate::transfer::grammar::nominal_chain::PLACE_PRONOUNS,
    &crate::analysis::punct::PUNCT_SHIFT_TAILS,
    &crate::analysis::tilde::INNER_TILDE_WORDS,
    &crate::analysis::tilde::TSU_TILDE_WORDS,
    &crate::analysis::censor::CENSOR_PATTERNS,
    &crate::analysis::bracket_mimetic::BRACKET_MIMETICS,
    &crate::transfer::inflection::HAZU_TEO_CONTRACTIONS,
    &QUOTE_HEADS,
    &crate::hou_person::MARKS,
    &crate::hou_person::WEIGHTS,
    &crate::hou_person::PERSON_MODEL,
    &crate::sense_choice::MODELS,
    &crate::transfer::polite_ending::TABLE,
];

pub fn load_rows(schema: &'static TableSchema) -> Result<Vec<Row<'static>>, String> {
    schema.rows(schema.text())
}

pub fn load_unique_rows<T>(
    schema: &'static TableSchema,
    row_of: impl Fn(&Row<'static>) -> Result<T, String>,
    same_key: impl Fn(&T, &T) -> bool,
    duplicate_cell: usize,
    duplicate_reason: &str,
) -> Result<Vec<T>, String> {
    let mut values: Vec<T> = Vec::new();
    for row in load_rows(schema)? {
        let value = row_of(&row)?;
        if values.iter().any(|earlier| same_key(earlier, &value)) {
            return Err(row.cell_error(duplicate_cell, duplicate_reason));
        }
        values.push(value);
    }
    Ok(values)
}

pub fn flag_cell(row: &Row<'static>, index: usize) -> Result<bool, String> {
    match row.cell(index) {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(row.cell_error(index, "0 or 1")),
    }
}

pub fn validated<T>(result: &'static Result<T, String>) -> &'static T {
    result.as_ref().unwrap_or_else(|error| panic!("{error}"))
}

pub fn check<T>(result: &Result<T, String>) -> Result<(), String> {
    result.as_ref().map(|_| ()).map_err(Clone::clone)
}

pub fn validate_lower_tables() -> Result<(), String> {
    jk_trans_text::kyujitai::check()?;
    jk_trans_lexicon::check_tables()?;
    crate::analysis::korean_name::check_tables()?;
    crate::ja_head::check_tables()?;
    check_all_tables()
}

fn check_all_tables() -> Result<(), String> {
    let next = AtomicUsize::new(0);
    let check_remaining = || {
        let mut failures = Vec::new();
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(table) = ALL_TABLES.get(index) else {
                return failures;
            };
            failures.extend(table.check().err().map(|error| (index, error)));
        }
    };
    let failures: Vec<(usize, String)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..TABLE_CHECK_THREADS).map(|_| scope.spawn(check_remaining)).collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    match failures.into_iter().min_by_key(|(index, _)| *index) {
        Some((_, error)) => Err(error),
        None => Ok(()),
    }
}

pub static QUOTE_HEADS: DataTable<HashMap<&'static str, &'static str>> = DataTable::new(load_quote_heads);

fn load_quote_heads() -> Result<HashMap<&'static str, &'static str>, String> {
    let mut heads = HashMap::default();
    for row in load_rows(&QUOTE_HEAD)? {
        if heads.insert(row.cell(0), row.cell(1)).is_some() {
            return Err(row.cell_error(0, "an earlier row has the same quote head form"));
        }
    }
    Ok(heads)
}
