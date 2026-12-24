use crate::data_table::DataTable;
use crate::feature_dump::{
    FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::table_schema::RARERU_WEIGHTS;
use crate::teiru_aspect::lexical_key;
use crate::token::{RareruReading, Token, ctype, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::{Sentence, noun_class_labels};

const RARERU_LEMMA: &str = "られる";
const MODEL_NAME: &str = "rareru_ability";
const REPORT_TAG: &str = "#rareru";
const TAIL_SEQUENCE_LIMIT: usize = 3;
const SEQUENCE_SEPARATOR: char = '+';

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&RARERU_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

fn takes_rareru(verb: &Token) -> bool {
    verb.is(pos::VERB)
        && (verb.conjugation_type.is(ctype::MODERN_ICHIDAN)
            || verb.conjugation_type.is(ctype::KA_IRREGULAR))
}

fn is_site<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, index: usize) -> bool {
    token_at(index)
        .is_some_and(|token| token.is(pos::AUX_VERB) && token.lemma_base() == RARERU_LEMMA)
        && index.checked_sub(1).and_then(&token_at).is_some_and(takes_rareru)
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<usize> {
    (0..tokens.len())
        .filter(|&index| is_site(|at| tokens.get(at).map(|item| &item.token), index))
        .collect()
}

fn is_clause_stop(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is_sentence_break_mark()
}

fn is_function_word(token: &Token) -> bool {
    token.is(pos::PARTICLE) || token.is(pos::AUX_VERB) || token.is(pos::VERB_NON_INDEPENDENT)
}

fn insert_clause_before(keys: &mut impl FeatureSink, view: &[&Token], host: usize, verb: &str) {
    let start = view[..host].iter().rposition(|token| is_clause_stop(token)).map_or(0, |at| at + 1);
    for at in start..host {
        let token = view[at];
        let word = lexical_key(token);
        if token.is(pos::PARTICLE) {
            keys.insert("cp", &[word]);
            keys.insert("self_cp", &[verb, word]);
            if let Some(noun) = at.checked_sub(1).map(|before| view[before])
                && noun.is_noun_or_pronoun()
            {
                for class in noun_class_labels(noun) {
                    keys.insert("case_class", &[word, class]);
                }
            }
        } else if token.is(pos::ADVERB) {
            keys.insert("adv", &[word]);
            keys.insert("self_adv", &[verb, word]);
        } else if token.is(pos::PRONOUN) {
            keys.insert("pron", &[word]);
        } else {
            keys.insert("before", &[word]);
        }
    }
    if let Some(particle) = host.checked_sub(1).map(|at| view[at])
        && particle.is(pos::PARTICLE)
    {
        let word = lexical_key(particle);
        keys.insert("self_particle", &[verb, word]);
        if let Some(noun) = host.checked_sub(2).map(|at| view[at]) {
            keys.insert("self_argument", &[verb, lexical_key(noun), word]);
        }
    }
}

fn insert_tail(keys: &mut impl FeatureSink, view: &[&Token], index: usize, verb: &str) {
    let after = &view[index + 1..];
    let tail_length = after.iter().take_while(|token| is_function_word(token)).count();
    let tail: Vec<&str> = after[..tail_length].iter().map(|token| lexical_key(token)).collect();
    for word in &tail {
        keys.insert("tail", &[word]);
        keys.insert("self_tail", &[verb, word]);
    }
    if after[..tail_length].iter().any(|token| token.is_nai_negation() || token.is_nai()) {
        keys.insert_flag("negated");
        keys.insert("self_negated", &[verb]);
    }
    let sequence = &tail[..tail.len().min(TAIL_SEQUENCE_LIMIT)];
    keys.insert_joined("tail_sequence", SEQUENCE_SEPARATOR, sequence);
}

fn insert_features(
    keys: &mut impl FeatureSink,
    sentence: &Sentence,
    view: &[&Token],
    index: usize,
) {
    let host = index - 1;
    sentence.insert_features(keys, host);
    let verb = lexical_key(view[host]);
    let surface: &str = view[index].surface.as_ref();
    keys.insert("self", &[verb]);
    keys.insert("form", &[surface]);
    let next = view.get(index + 1).map(|token| lexical_key(token));
    if let Some(next) = next {
        keys.insert("self_next", &[verb, next]);
        keys.insert("form_next", &[surface, next]);
    }
    insert_clause_before(keys, view, host, verb);
    insert_tail(keys, view, index, verb);
}

pub(crate) fn score_sites(
    sentence: &Sentence,
    view: &[&Token],
    sites: &[usize],
) -> Vec<(usize, RareruReading)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let model = MODEL.get();
    sites
        .iter()
        .map(|&index| {
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_features(ids, sentence, view, index);
            });
            let able = model.score_ids(ids).positive;
            (index, if able { RareruReading::Ability } else { RareruReading::Other })
        })
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], readings: Vec<(usize, RareruReading)>) {
    for (index, reading) in readings {
        tokens[index].token.mark.rareru = Some(reading);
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
    for index in found {
        let mut keys = KeySet::default();
        insert_features(&mut keys, &sentence, &view, index);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [offset_column(spans[index].start), keys.into_keys().join(" ")],
        );
    }
    report
}
