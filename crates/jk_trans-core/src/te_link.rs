use crate::control;
use crate::data_table::DataTable;
use crate::feature_dump::{
    FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::TE_LINK_WEIGHTS;
use crate::teiru_aspect::{lexical_key, site_key};
use crate::token::{TeLink, Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_sense::Sentence;
use std::borrow::Cow;

const TE_LEMMA: &str = "て";
const VOICED_TE_SURFACE: &str = "で";
const TE_MODEL_NAME: &str = "te_link";
const STEM_MODEL_NAME: &str = "stem_link";
const REPORT_TAG: &str = "#telink";
const SITE_KEY_FEATURE: &str = "self";
const SITE_AUXILIARY_FEATURE: &str = "self_aux";
const SITE_NEXT_FEATURE: &str = "self_next";
const NEXT_PREDICATE_FEATURE: &str = "next_predicate";
const SITE_PARTICLE_FEATURE: &str = "self_particle";
const NEXT_SUBJECT_FEATURE: &str = "next_subject";
const SUBJECT_PAIR_FEATURE: &str = "subject_pair";
const SUBJECT_PARTICLES: [&str; 3] = ["は", "が", "も"];
const NO_SUBJECT: &str = "-";
const STEM_SITE_FEATURE: &str = "stem_site";
const STEM_SITE_KEY_FEATURE: &str = "stem_self";

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TE_LINK_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_te_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, TE_MODEL_NAME)
}

pub static TE_MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_te_model);

fn load_stem_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, STEM_MODEL_NAME)
}

pub static STEM_MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_stem_model);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LinkForm {
    Te,
    Stem,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LinkSite {
    index: usize,
    host: usize,
    form: LinkForm,
}

impl LinkSite {
    fn auxiliaries_end(self) -> usize {
        match self.form {
            LinkForm::Te => self.index,
            LinkForm::Stem => self.index + 1,
        }
    }
}

pub(crate) fn is_sentence_stop(token: &Token) -> bool {
    token.is(pos::PERIOD) || token.is(pos::BRACKET_CLOSE) || token.is_sentence_break_mark()
}

pub(crate) fn is_predicate(token: &Token) -> bool {
    token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::ADJECTIVAL_NOUN)
}

fn is_te_helper(token: &Token) -> bool {
    token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        || (token.is(pos::VERB) && semantic_class::has_base(&token.lemma, SemClass::TeAuxVerb))
        || semantic_class::has_base(&token.lemma, SemClass::TeVerdictHead)
}

fn is_pause(token: &Token) -> bool {
    token.is(pos::COMMA) || token.is(pos::WHITESPACE)
}

fn ends_clause(token: &Token) -> bool {
    token.is_sentence_end_mark() || token.is(pos::BRACKET_CLOSE) || token.surface.as_ref() == "\n"
}

fn breaks_utterance(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        && !token.is(pos::BRACKET_OPEN)
        && control::scan_controls(&token.surface).is_empty()
}

fn is_nominal(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::PRONOUN) || token.is(pos::SUFFIX)
}

fn closes_expression(after: Option<&&Token>) -> bool {
    after.is_none_or(|token| {
        token.is(pos::PARTICLE)
            || token.is(pos::AUX_VERB)
            || token.is(pos::VERB_NON_INDEPENDENT)
    })
}

fn is_helper_here(next: &Token, after: Option<&&Token>, paused: bool) -> bool {
    let adnominal = paused
        && next.is(pos::ADJECTIVE_NON_INDEPENDENT)
        && after.is_some_and(|token| is_nominal(token));
    is_te_helper(next) && !adnominal
}

fn links_onward<'a>(following: impl Iterator<Item = &'a Token>) -> bool {
    let mut following = following.peekable();
    let mut paused = false;
    while following.next_if(|token| is_pause(token)).is_some() {
        paused = true;
    }
    let mut clause = following.take_while(|token| !ends_clause(token)).peekable();
    let Some(next) = clause.next() else { return paused };
    let after = clause.peek();
    if next.is(pos::INTERJECTION) {
        return closes_expression(after);
    }
    !(next.is(pos::AUX_VERB)
        || next.is(pos::PARTICLE)
        || breaks_utterance(next)
        || is_helper_here(next, after, paused))
}

fn te_site<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, index: usize) -> Option<LinkSite> {
    let te = token_at(index)?;
    let is_link_te = te.is_te_de() && te.lemma_base() == TE_LEMMA;
    if !is_link_te || !links_onward((index + 1..).map_while(&token_at)) {
        return None;
    }
    let mut host = index.checked_sub(1)?;
    if te.surface.as_ref() == VOICED_TE_SURFACE && token_at(host)?.is_nai() {
        return None;
    }
    while host > 0 && token_at(host)?.is(pos::AUX_VERB) {
        host -= 1;
    }
    let token = token_at(host)?;
    (token.is(pos::VERB) || token.is(pos::ADJECTIVE)).then_some(LinkSite {
        index,
        host,
        form: LinkForm::Te,
    })
}

fn stem_site<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, index: usize) -> Option<LinkSite> {
    let stem = token_at(index)?;
    if !stem.form.is_stem_continuative() || !token_at(index + 1)?.is(pos::COMMA) {
        return None;
    }
    let mut following =
        (index + 1..).map_while(&token_at).skip_while(|token| is_pause(token));
    if following.next().is_none_or(ends_clause) {
        return None;
    }
    let mut host = index;
    while host > 0 && token_at(host)?.is(pos::AUX_VERB) && token_at(host)?.has_voice_lemma() {
        host -= 1;
    }
    let is_honorific_noun =
        host.checked_sub(1).and_then(&token_at).is_some_and(|token| token.is(pos::PREFIX));
    (token_at(host)?.is(pos::VERB) && !is_honorific_noun).then_some(LinkSite {
        index,
        host,
        form: LinkForm::Stem,
    })
}

pub(crate) fn sites(tokens: &[NormalizedToken]) -> Vec<LinkSite> {
    (0..tokens.len())
        .filter_map(|index| {
            let token_at = |at: usize| tokens.get(at).map(|normalized| &normalized.token);
            te_site(token_at, index).or_else(|| stem_site(token_at, index))
        })
        .collect()
}

fn subject_particle<'a>(tokens: &[&'a Token]) -> &'a str {
    tokens
        .iter()
        .rev()
        .filter(|token| token.is(pos::PARTICLE))
        .map(|token| token.lemma.as_str())
        .find(|lemma| SUBJECT_PARTICLES.contains(lemma))
        .unwrap_or(NO_SUBJECT)
}

fn insert_subject_features(
    keys: &mut impl FeatureSink,
    view: &[&Token],
    site: LinkSite,
    next: usize,
) {
    let sentence_start = view[..site.host]
        .iter()
        .rposition(|token| is_sentence_stop(token))
        .map_or(0, |stop| stop + 1);
    let before = subject_particle(&view[sentence_start..site.host]);
    let after = subject_particle(&view[site.index + 1..next]);
    keys.insert(NEXT_SUBJECT_FEATURE, &[after]);
    keys.insert(SUBJECT_PAIR_FEATURE, &[before, after]);
}

fn insert_features(
    keys: &mut impl FeatureSink,
    sentence: &Sentence,
    view: &[&Token],
    site: LinkSite,
) {
    let LinkSite { index, host, form } = site;
    sentence.insert_features(keys, host);
    let key = site_key(|at| view.get(at).copied(), host)
        .unwrap_or_else(|| Cow::Borrowed(lexical_key(view[host])));
    keys.insert(SITE_KEY_FEATURE, &[&key]);
    let mut with_auxiliaries: Vec<&str> = vec![&key];
    with_auxiliaries.extend(view[host + 1..site.auxiliaries_end()].iter().map(|token| lexical_key(token)));
    keys.insert(SITE_AUXILIARY_FEATURE, &with_auxiliaries);
    if form == LinkForm::Stem {
        keys.insert_flag(STEM_SITE_FEATURE);
        keys.insert(STEM_SITE_KEY_FEATURE, &[&key]);
    }
    let next = (index + 1..view.len())
        .take_while(|&at| !is_sentence_stop(view[at]))
        .find(|&at| is_predicate(view[at]));
    if let Some(next) = next {
        insert_subject_features(keys, view, site, next);
        let predicate = lexical_key(view[next]);
        keys.insert(SITE_NEXT_FEATURE, &[&key, predicate]);
        keys.insert(NEXT_PREDICATE_FEATURE, &[predicate]);
    }
    let particle = host.checked_sub(1).map(|at| view[at]).filter(|token| token.is(pos::PARTICLE));
    if let Some(particle) = particle {
        keys.insert(SITE_PARTICLE_FEATURE, &[&key, lexical_key(particle)]);
    }
}

pub(crate) fn score_sites(
    sentence: &Sentence,
    view: &[&Token],
    sites: &[LinkSite],
) -> Vec<(usize, TeLink)> {
    if sites.is_empty() {
        return Vec::new();
    }
    sites
        .iter()
        .map(|&site| {
            let model = match site.form {
                LinkForm::Te => TE_MODEL.get(),
                LinkForm::Stem => STEM_MODEL.get(),
            };
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_features(ids, sentence, view, site);
            });
            let link = if model.score_ids(ids).positive { TeLink::Cause } else { TeLink::Series };
            (site.index, link)
        })
        .collect()
}

pub(crate) fn mark_sites(tokens: &mut [NormalizedToken], links: Vec<(usize, TeLink)>) {
    for (index, link) in links {
        tokens[index].token.mark.te_link = Some(link);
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
            site.index,
            [offset_column(spans[site.index].start), keys.into_keys().join(" ")],
        );
    }
    report
}
