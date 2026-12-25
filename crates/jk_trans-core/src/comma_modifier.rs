use crate::data_table::DataTable;
use crate::feature_dump::{
    Around, FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::ja_form::JaForm;
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::COMMA_MODIFIER_WEIGHTS;
use crate::te_link::{is_predicate, is_sentence_stop};
use crate::teiru_aspect::lexical_key;
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::Sentence;

const MODEL_NAME: &str = "comma_modifier";
const REPORT_TAG: &str = "#commamod";
const ALWAYS_FINAL_AUXILIARIES: [&str; 5] = ["だ", "です", "ます", "う", "よう"];
const POLITE_AUXILIARIES: [&str; 2] = ["です", "ます"];
const COUNT_LABELS: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];
const LENGTH_STEP: usize = 3;
const PARTICLE_REACH: usize = 5;
const TOPIC: &str = "は";
const SUBJECT: &str = "が";

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&COMMA_MODIFIER_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CommaSite {
    ending: usize,
    host: usize,
}

fn can_modify(token: &Token) -> bool {
    let finite = token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal);
    let auxiliary = token.is(pos::AUX_VERB) && !ALWAYS_FINAL_AUXILIARIES.contains(&token.lemma_base());
    finite && (auxiliary || token.is(pos::VERB) || token.is(pos::ADJECTIVE))
}

fn opens_noun_phrase(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::PREFIX)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::ADNOMINAL)
}

fn performs_speech(tokens: &[NormalizedToken], ending: usize, host: usize) -> bool {
    if ending != host {
        return false;
    }
    let before = host.checked_sub(1).map(|at| &tokens[at].token);
    let verb = tokens[host].token.lemma_base();
    if verb == "為る" {
        return before.is_some_and(|noun| semantic_class::has_any(noun.lemma_base(), &[SemClass::PerformativeNoun]));
    }
    semantic_class::has_any(verb, &[SemClass::PerformativeVerb])
        && !before.is_some_and(|particle| particle.is(pos::PARTICLE))
}

fn opens_example_tail(token: &Token, next: Option<&Token>) -> bool {
    token.is_surface(pos::PARTICLE, "など")
        || (token.is_surface(pos::CASE_PARTICLE, "と")
            && next.is_some_and(|verb| verb.is_lemma(pos::VERB, "言う") && verb.surface.as_ref() == "いっ"))
}

fn lists_clauses(tokens: &[NormalizedToken], host: usize, comma: usize) -> bool {
    let kind = [pos::ADJECTIVE, pos::VERB].into_iter().find(|&kind| tokens[host].token.is(kind));
    let subject_before = tokens[..host]
        .iter()
        .rev()
        .map(|normalized| &normalized.token)
        .take_while(|token| !token.is(pos::COMMA) && !is_sentence_stop(token))
        .any(|token| token.is_surface(pos::CASE_PARTICLE, SUBJECT));
    let rest = &tokens[comma + 1..];
    let subject_after = rest
        .iter()
        .map(|normalized| &normalized.token)
        .take_while(|token| !is_predicate(token) && !token.is(pos::COMMA))
        .any(|token| token.is_surface(pos::CASE_PARTICLE, SUBJECT));
    subject_before
        && subject_after
        && (1..rest.len())
            .take_while(|&at| !is_sentence_stop(&rest[at].token))
            .any(|at| {
                let before = &rest[at - 1].token;
                kind.is_some_and(|kind| before.is(kind))
                    && (before.form.is(JaForm::Terminal) || before.form.is(JaForm::Adnominal))
                    && opens_example_tail(&rest[at].token, rest.get(at + 1).map(|next| &next.token))
            })
}

fn comma_site(tokens: &[NormalizedToken], ending: usize) -> Option<CommaSite> {
    let token_at = |at: usize| tokens.get(at).map(|normalized| &normalized.token);
    let modifies = can_modify(token_at(ending)?)
        && token_at(ending + 1)?.is(pos::COMMA)
        && opens_noun_phrase(token_at(ending + 2)?)
        && !semantic_class::has_any(token_at(ending + 2)?.lemma_base(), &[SemClass::DemonstrativePronounLemma]);
    if !modifies {
        return None;
    }
    let host = (0..=ending).rev().find(|&at| !tokens[at].token.is(pos::AUX_VERB))?;
    let head = &tokens[host].token;
    let one_word_clause = head.is(pos::ADJECTIVE)
        && ending == host
        && host.checked_sub(1).is_none_or(|at| is_sentence_stop(&tokens[at].token));
    let modifies = (head.is(pos::VERB) || head.is(pos::ADJECTIVE))
        && !one_word_clause
        && !lists_clauses(tokens, host, ending + 1)
        && !performs_speech(tokens, ending, host);
    modifies.then_some(CommaSite { ending, host })
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<CommaSite> {
    (0..tokens.len()).filter_map(|index| comma_site(tokens, index)).collect()
}

fn count_label(count: usize) -> &'static str {
    COUNT_LABELS[count.min(COUNT_LABELS.len() - 1)]
}

fn holds_particle(clause: &[&Token], surface: &str) -> bool {
    clause.iter().any(|token| token.is(pos::PARTICLE) && token.surface.as_ref() == surface)
}

fn comma_count(clause: &[&Token]) -> &'static str {
    count_label(clause.iter().filter(|token| token.is(pos::COMMA)).count())
}

fn insert_clause(keys: &mut impl FeatureSink, side: &str, clause: &[&Token]) {
    keys.insert("commas", &[side, comma_count(clause)]);
    keys.insert("length", &[side, count_label(clause.len() / LENGTH_STEP)]);
    for particle in [TOPIC, SUBJECT] {
        if holds_particle(clause, particle) {
            keys.insert("holds", &[side, particle]);
        }
    }
}

fn insert_features(
    keys: &mut impl FeatureSink,
    sentence: &Sentence,
    view: &[&Token],
    site: CommaSite,
) {
    let CommaSite { ending, host } = site;
    sentence.insert_features(keys, host);
    let start = view[..host].iter().rposition(|token| is_sentence_stop(token)).map_or(0, |at| at + 1);
    let noun = ending + 2;
    let stop = view[noun..].iter().position(|token| is_sentence_stop(token)).map_or(view.len(), |at| noun + at);
    let (before, after) = (&view[start..host], &view[noun..stop]);
    let around = Around::new(view, noun);
    let ending_key = lexical_key(view[ending]);
    let host_key = lexical_key(view[host]);
    let particle = after
        .iter()
        .take(PARTICLE_REACH)
        .find(|token| token.is(pos::PARTICLE) || token.is(pos::AUX_VERB) || token.is(pos::COMMA))
        .map_or("", |token| lexical_key(token));
    keys.insert("ending", &[ending_key]);
    keys.insert("ending_host", &[host_key, ending_key]);
    keys.insert("noun", &[around.lemma(0)]);
    keys.insert("noun_pos", &[around.pos_two_levels(0)]);
    keys.insert("noun_next", &[around.lemma(1), around.pos_two_levels(1)]);
    keys.insert("noun_second", &[around.lemma(2)]);
    keys.insert("noun_particle", &[particle]);
    keys.insert("ending_particle", &[ending_key, around.pos_two_levels(0), particle]);
    keys.insert("host_noun", &[host_key, around.lemma(0)]);
    insert_clause(keys, "before", before);
    insert_clause(keys, "after", after);
    let first = before.first().map_or("", |token| lexical_key(token));
    keys.insert("first", &[first]);
    let last = after.last().map_or("", |token| lexical_key(token));
    let last_two = after.len().checked_sub(2).map_or("", |at| lexical_key(after[at]));
    keys.insert("last", &[last]);
    keys.insert("last_two", &[last_two, last]);
    keys.insert("ending_last", &[ending_key, last]);
    if !after.iter().any(|token| is_predicate(token)) {
        keys.insert("after_without_predicate", &[ending_key]);
    }
    if view.iter().any(|token| POLITE_AUXILIARIES.contains(&token.lemma_base())) {
        keys.insert("polite", &[ending_key]);
    }
}

pub(crate) fn score_sites(sentence: &Sentence, view: &[&Token], sites: &[CommaSite]) -> Vec<usize> {
    if sites.is_empty() {
        return Vec::new();
    }
    let model = MODEL.get();
    sites
        .iter()
        .filter(|&&site| {
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_features(ids, sentence, view, site);
            });
            model.score_ids(ids).positive
        })
        .map(|site| site.ending)
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], modifiers: Vec<usize>) {
    for index in modifiers {
        tokens[index].token.mark.modifies_past_comma = true;
    }
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
) -> String {
    let found = sites(normalized);
    if found.is_empty() {
        return String::new();
    }
    let view: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let sentence = Sentence::new(&view);
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for site in found {
        let mut keys = KeySet::default();
        insert_features(&mut keys, &sentence, &view, site);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            site.ending,
            [offset_column(spans[site.ending].start), keys.into_keys().join(" ")],
        );
    }
    report
}
