use crate::data_table::DataTable;
use crate::feature_dump::{
    FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::noun_class::{class_tag, token_noun_classes};
use crate::rewrite::Rewrite;
use crate::table_schema::DE_ROLE_WEIGHTS;
use crate::teiru_aspect::lexical_key;
use crate::token::{DeRole, Token, pos};
use crate::transfer::normalize::NormalizedToken;
use jk_trans_rules_ir::generate_schema::DeMid;
use jk_trans_text::kana_char::is_katakana_spelling;

const PARTICLE_SURFACE: &str = "で";
const SURU_LEMMA: &str = "為る";
const MODEL_NAME: &str = "de_role";
const REPORT_TAG: &str = "#derole";
pub const TRACE_PREFIX: &str = "#derule\t";
const WINDOW_BEFORE: usize = 8;
const WINDOW_AFTER: usize = 64;
const DISTANCE_CAP: usize = 5;

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&DE_ROLE_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

pub(crate) struct RuleAnswer<'a> {
    pub mid: DeMid,
    pub kind_row: &'a str,
    pub default_row: &'a str,
    pub noun: &'a str,
    pub verb: &'a str,
}

fn is_de_site(token: &Token) -> bool {
    token.surface.as_ref() == PARTICLE_SURFACE
        && (token.is(pos::CASE_PARTICLE) || token.is_da_aux())
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (1..tokens.len()).filter(|&index| is_de_site(&tokens[index].token)).collect()
}

fn is_predicate_at(view: &[&Token], at: usize, end: usize) -> bool {
    let token = view[at];
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || (token.is(pos::NOUN) && at + 1 < end && view[at + 1].lemma_base() == SURU_LEMMA)
}

fn is_content(token: &Token) -> bool {
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::NOUN)
        || token.is(pos::ADVERB)
}

fn script_of(surface: &str) -> &'static str {
    if surface.chars().all(|c| c.is_ascii_alphabetic() || ('Ａ'..='ｚ').contains(&c)) {
        "latin"
    } else if is_katakana_spelling(surface) {
        "katakana"
    } else {
        "other"
    }
}

fn insert_sentence_features(keys: &mut impl FeatureSink, view: &[&Token], index: usize) {
    let noun = view[index - 1];
    let name = lexical_key(noun);
    keys.insert("de_n", &[name]);
    keys.insert("de_np", &[noun.pos.as_str()]);
    keys.insert("de_script", &[script_of(noun.surface.as_ref())]);
    for &class in token_noun_classes(noun) {
        keys.insert("de_class", &[class_tag(class)]);
    }
    if index > 1 {
        let before = lexical_key(view[index - 2]);
        keys.insert("de_b", &[before]);
        keys.insert("de_bn", &[before, name]);
    }
    let window_end = view.len().min(index + 1 + WINDOW_AFTER);
    let end = view[index + 1..window_end]
        .iter()
        .position(|token| token.is(pos::PERIOD))
        .map_or(window_end, |at| index + 1 + at);
    for token in &view[index.saturating_sub(WINDOW_BEFORE)..index - 1] {
        if is_content(token) {
            keys.insert("de_pw", &[lexical_key(token)]);
        } else if token.is(pos::PARTICLE) {
            keys.insert("de_pp", &[lexical_key(token)]);
        }
    }
    if let Some(next) = view.get(index + 1) {
        let next = lexical_key(next);
        keys.insert("de_x1", &[next]);
        keys.insert("de_nx1", &[name, next]);
    }
    let mut predicates = (index + 1..end).filter(|&at| is_predicate_at(view, at, end));
    if let Some(first) = predicates.next() {
        let verb = lexical_key(view[first]);
        keys.insert("de_v", &[verb]);
        keys.insert("de_nv", &[name, verb]);
        keys.insert("de_npv", &[noun.pos.as_str(), verb]);
        keys.insert("de_dist", &[&(first - index).min(DISTANCE_CAP).to_string()]);
        keys.insert("de_last", &[lexical_key(view[predicates.last().unwrap_or(first)])]);
        for &class in token_noun_classes(noun) {
            keys.insert("de_cv", &[class_tag(class), verb]);
        }
    }
    for token in &view[index + 1..end] {
        if token.is(pos::CASE_PARTICLE) {
            keys.insert("de_a", &[lexical_key(token)]);
        } else if is_content(token) {
            keys.insert("de_w", &[lexical_key(token)]);
        }
    }
}

fn mid_name(mid: DeMid) -> &'static str {
    match mid {
        DeMid::Locative => "Locative",
        DeMid::Instrumental => "Instrumental",
        DeMid::Together => "Together",
        DeMid::Each => "Each",
    }
}

fn insert_rule_features(keys: &mut impl FeatureSink, rule: &RuleAnswer) {
    let mid = mid_name(rule.mid);
    keys.insert("rule", &[mid]);
    keys.insert("rule_kind", &[mid, rule.kind_row]);
    keys.insert("rule_default", &[mid, rule.default_row]);
    keys.insert("rule_noun", &[mid, rule.noun]);
    keys.insert("rule_verb", &[mid, rule.verb]);
}

pub(crate) fn score_sites(view: &[&Token], sites: &[usize]) -> Vec<(usize, DeRole)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let model = MODEL.get();
    sites
        .iter()
        .map(|&index| {
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_sentence_features(ids, view, index);
            });
            let partial = model.score_ids(ids).logit as f32;
            (index, DeRole { partial_bits: partial.to_bits(), site: index as u32 })
        })
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], roles: Vec<(usize, DeRole)>) {
    for (index, role) in roles {
        tokens[index].token.mark.de_role = Some(role);
    }
}

pub(crate) fn choose(role: DeRole, rule: &RuleAnswer) -> DeMid {
    let model = MODEL.get();
    let ids = collect_ids(model.feature_index(), |ids| insert_rule_features(ids, rule));
    let rule_weight = model.score_ids(ids).logit - model.score_ids([]).logit;
    if f64::from(f32::from_bits(role.partial_bits)) + rule_weight > 0.0 {
        DeMid::Locative
    } else {
        DeMid::Instrumental
    }
}

pub(crate) fn rule_keys(rule: &RuleAnswer) -> String {
    let mut keys = KeySet::default();
    insert_rule_features(&mut keys, rule);
    keys.into_keys().join(" ")
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
    trace: &[String],
) -> String {
    let found = sites(normalized);
    if found.is_empty() {
        return String::new();
    }
    let view: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for index in found {
        let marker = format!("{TRACE_PREFIX}{index}\t");
        let Some(rule) = trace.iter().rev().find_map(|row| row.strip_prefix(&marker)) else {
            continue;
        };
        let mut keys = KeySet::default();
        insert_sentence_features(&mut keys, &view, index);
        let mut joined = keys.into_keys().join(" ");
        joined.push(' ');
        joined.push_str(rule);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [offset_column(spans[index].start), joined],
        );
    }
    report
}
