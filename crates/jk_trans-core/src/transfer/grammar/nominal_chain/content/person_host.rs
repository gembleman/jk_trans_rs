use super::word_stages::WordScan;
use crate::data_table::{self, DataTable};
use crate::fast_hash::{HashMap, HashSet};
use crate::noun_facet;
use crate::table_schema::{PERSON_HONORIFIC, PERSON_HOST_SUFFIX};
use crate::token::{Token, pos};
use crate::transfer::grammar::nominal_chain::NominalWord;

const HOST_COLUMN: usize = 0;
const FORM_COLUMN: usize = 1;
const SUFFIX_COLUMN: usize = 0;
const MIN_SUFFIXED_CHAIN: usize = 2;
const NAME_ENDING_CHARS: usize = 1;
const PERSON_FACET: &str = "person";
const PERSON_NAME_FACET: &str = "person_name";
const NIM_SUFFIX: &str = "님";
const BUN_SUFFIX: &str = "분";
const HONORED_TITLE_LEMMA: &str = "様";
const COMPOUND_RULE: &str = "lex.compound";
const SUFFIX_RULE: &str = "nom.person_host_honorific";
const NAME_WORD_RULES: [&str; 7] = [
    "lex.person_name_reading",
    "lex.person_name_context",
    "lex.suffix_name",
    "lex.unlisted_suffix_name",
    "lex.listed_split_name",
    "lex.sino_name_chunk",
    "lex.wago_name",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum HostForm {
    Bare,
    Nim,
    Bun,
    Ssi,
}

pub static PERSON_HONORIFIC_HOSTS: DataTable<HashMap<&'static str, HostForm>> =
    DataTable::new(load_person_honorific_hosts);

fn load_person_honorific_hosts() -> Result<HashMap<&'static str, HostForm>, String> {
    let mut hosts = HashMap::default();
    for row in data_table::load_rows(&PERSON_HONORIFIC)? {
        let form = row
            .cell(FORM_COLUMN)
            .parse::<HostForm>()
            .map_err(|_| row.cell_error(FORM_COLUMN, "form is one of bare·nim·bun·ssi"))?;
        if hosts.insert(row.cell(HOST_COLUMN), form).is_some() {
            return Err(row.cell_error(HOST_COLUMN, "an earlier row has the same person word"));
        }
    }
    Ok(hosts)
}

pub static PERSON_HOST_SUFFIXES: DataTable<HashSet<&'static str>> =
    DataTable::new(load_person_host_suffixes);

fn load_person_host_suffixes() -> Result<HashSet<&'static str>, String> {
    let mut suffixes = HashSet::default();
    for row in data_table::load_rows(&PERSON_HOST_SUFFIX)? {
        if !suffixes.insert(row.cell(SUFFIX_COLUMN)) {
            return Err(row.cell_error(SUFFIX_COLUMN, "an earlier row has the same suffix"));
        }
    }
    Ok(suffixes)
}

fn has_non_name_person_sense(tokens: &[Token], host_at: usize) -> bool {
    let person = noun_facet::facet_ids([PERSON_FACET].into_iter());
    let name = noun_facet::facet_ids([PERSON_NAME_FACET].into_iter());
    noun_facet::whole_chain_has_facet_outside(tokens, host_at, &person, &name)
}

fn ends_in_person_suffix(host: &Token, chain_len: usize) -> bool {
    chain_len >= MIN_SUFFIXED_CHAIN
        && host.is(pos::SUFFIX_NOMINAL)
        && PERSON_HOST_SUFFIXES.get().contains(host.lemma_base())
}

fn ends_a_name(scan: &WordScan<'_>, host: &NominalWord, head: &Token, heading: &str) -> bool {
    host.rule_id == COMPOUND_RULE
        && heading.chars().count() == NAME_ENDING_CHARS
        && scan
            .dictionary
            .lookup(head.lemma_base(), &head.pos)
            .is_some_and(|entry| !host.korean.ends_with(entry.korean))
}

fn host_form(scan: &WordScan<'_>, host_at: usize, host: &NominalWord) -> HostForm {
    let tokens = scan.tokens;
    let head = &tokens[host_at];
    let hosts = PERSON_HONORIFIC_HOSTS.get();
    let headings = noun_facet::heading_chain_headings(tokens, host_at);
    let listed = headings
        .iter()
        .find_map(|heading| hosts.get(heading.as_str()).map(|&form| (heading.as_str(), form)));
    match listed {
        Some((_, HostForm::Bare)) => HostForm::Bare,
        Some((heading, _)) if ends_a_name(scan, host, head, heading) => HostForm::Ssi,
        Some((_, form)) => form,
        None => {
            let common_person = has_non_name_person_sense(tokens, host_at)
                || ends_in_person_suffix(head, headings.len());
            if common_person { HostForm::Bare } else { HostForm::Ssi }
        }
    }
}

fn tight_suffix_word(suffix: &'static str) -> NominalWord {
    NominalWord { tight_start: true, ..NominalWord::plain(suffix, SUFFIX_RULE) }
}

pub fn person_host_honorific(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    if !scan.tokens[scan.offset].is_person_host_honorific() {
        return None;
    }
    let host_at = scan.offset.checked_sub(1)?;
    let host = words.iter_mut().rev().find(|word| !word.korean.is_empty())?;
    if NAME_WORD_RULES.contains(&host.rule_id) {
        return None;
    }
    let honored = scan.tokens[scan.offset].lemma_base() == HONORED_TITLE_LEMMA;
    let suffix = match host_form(scan, host_at, host) {
        HostForm::Ssi => return None,
        _ if honored => Some(NIM_SUFFIX),
        HostForm::Bare => None,
        HostForm::Nim => Some(NIM_SUFFIX),
        HostForm::Bun => Some(BUN_SUFFIX),
    };
    if let Some(attached) = suffix.filter(|_| !host.korean.ends_with(NIM_SUFFIX)) {
        host.tight_end = true;
        words.push(tight_suffix_word(attached));
    }
    Some(1)
}
