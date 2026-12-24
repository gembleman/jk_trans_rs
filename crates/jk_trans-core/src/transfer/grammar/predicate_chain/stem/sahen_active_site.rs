use super::*;
use crate::noun_class::{NounClass, token_noun_classes};
use crate::sahen_active::{ActiveFrame, ActiveNoun, SubjectClass, active_noun};
use crate::transfer::grammar::NeighborContext;
use crate::transfer::grammar::nominal_chain::head::{has_person_tail_evidence, is_personal};
use crate::transfer::grammar::predicate_chain::voice::{clause_writes_object, governed_object, governed_subject};

const HADA_ENDING: &str = "하다";
const DOEDA_ENDING: &str = "되다";
const OBJECT_PARTICLES: [char; 2] = ['을', '를'];

#[derive(Clone, Copy)]
pub struct PredicateClause<'a> {
    pub ctx: &'a NeighborContext<'a>,
    pub function: &'a [Token],
}

fn subject_class(head: &Token) -> SubjectClass {
    if is_personal(head) || (head.is(pos::SUFFIX) && has_person_tail_evidence(head)) {
        return SubjectClass::Person;
    }
    let classes = token_noun_classes(head);
    let is_person = classes
        .iter()
        .any(|class| matches!(class, NounClass::Person | NounClass::Group | NounClass::Org));
    match (is_person, classes.is_empty()) {
        (true, _) => SubjectClass::Person,
        (false, false) => SubjectClass::Thing,
        (false, true) => SubjectClass::Unclassed,
    }
}

fn modifies_noun(verb: &Token, function: &[Token]) -> bool {
    match function {
        [] => verb.form.is(JaForm::Adnominal),
        [past] => past.is_lemma(pos::AUX_VERB, "た") && past.form.is(JaForm::Adnominal),
        _ => false,
    }
}

fn asks_or_favors(token: &Token) -> bool {
    let commands = !token.has_da_or_desu_lemma()
        && (token.form.is(JaForm::Volitional) || token.form.is(JaForm::Imperative));
    commands
        || token.is_benefactive_or_preparatory_aux()
        || token.is_lemma(pos::AUX_VERB, "たい")
        || token.is_lemma(pos::AUX_VERB, "まい")
        || token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
}

fn prohibits(verb: &Token, function: &[Token]) -> bool {
    let forbidding = |next: &Token| next.is_lemma(pos::FINAL_PARTICLE, "な");
    verb.form.is(JaForm::Terminal) && function.first().is_some_and(forbidding)
}

fn frame_predicate(
    site: PredicateClause<'_>,
    verb: &Token,
    noun: &ActiveNoun,
) -> Option<&'static str> {
    if !noun.has_framed_predicates()
        || std::iter::once(verb).chain(site.function).any(asks_or_favors)
        || prohibits(verb, site.function)
        || governed_object(site.ctx).is_some()
        || clause_writes_object(site.ctx)
    {
        return None;
    }
    let bare = if modifies_noun(verb, site.function) { ActiveFrame::BareAdnominal } else { ActiveFrame::Bare };
    let frame = governed_subject(site.ctx).map_or(bare, |(mark, head)| {
        ActiveFrame::Subject(mark, subject_class(head))
    });
    noun.framed_predicate(frame)
}

fn brings_object(predicate: &str) -> bool {
    predicate.split_once(' ').is_some_and(|(noun, _)| noun.ends_with(OBJECT_PARTICLES))
}

fn predicate_stem_of(host: &Token, predicate: &str) -> Option<Stem> {
    if predicate.contains(' ') {
        return Stem::from_dictionary_form(predicate, PredKind::Action);
    }
    if let Some(part) = predicate.strip_suffix(HADA_ENDING) {
        let kind = if is_hada_adjective_gloss(host, part) {
            PredKind::Descriptive
        } else {
            PredKind::Action
        };
        return Some(sahen_constructed_stem(host, part, ACTIVE_SURU_SUFFIX, kind));
    }
    if let Some(part) = predicate.strip_suffix(DOEDA_ENDING) {
        return Some(sahen_constructed_stem(host, part, BECOMING_SURU_SUFFIX, PredKind::Action));
    }
    Stem::from_dictionary_form(predicate, PredKind::Action)
}

pub(super) fn listed_active_stem(
    site: PredicateClause<'_>,
    noun_tokens: &[Token],
    verb: &Token,
    noun_text: &str,
) -> Option<Stem> {
    let key: String = noun_tokens.iter().map(Token::lemma_base).collect();
    let noun = active_noun(&key, noun_text)?;
    let lexical = || {
        noun.predicate_anywhere().filter(|&predicate| {
            noun_tokens.len() == 1
                && !(brings_object(predicate) && governed_object(site.ctx).is_some())
        })
    };
    let predicate = frame_predicate(site, verb, noun).or_else(lexical)?;
    predicate_stem_of(noun_tokens.last()?, predicate)
}
