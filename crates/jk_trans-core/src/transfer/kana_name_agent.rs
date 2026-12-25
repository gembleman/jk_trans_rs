use jk_trans_text::kana_char::is_kana_spelling;

use super::context::facts::FactData;
use super::grammar::nominal_chain::reading::listed_name_ends_before;
use super::grammar::nominal_chain::{
    NominalChainMatch, NominalTail, NominalWord, ParticleKind, RULE_KANA_TRANSLITERATE,
};
use super::plan::{PlanNode, PlanNodeKind, PlanOrigin};
use crate::noun_class::{self, NounClass};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};

const HANDS_OVER_CLASSES: [SemClass; 3] = [
    SemClass::ReceiveBenefactiveVerb,
    SemClass::GiveBenefactiveVerb,
    SemClass::MorauReceive,
];
const PASSIVE_PLACE_CLASSES: [SemClass; 4] = [
    SemClass::NiNondativeVerb,
    SemClass::NiGoalMotionVerb,
    SemClass::NiBecomeVerb,
    SemClass::NiPlacePassiveVerb,
];

pub fn mark_name_agents(nodes: &mut [PlanNode], env: &FactData) {
    for index in 0..nodes.len() {
        if !names_an_agent(nodes, index, env.tokens) {
            continue;
        }
        if let PlanNodeKind::Nominal(chain) = nodes[index].kind_mut() {
            personalize_dative(&mut chain.particles);
        }
    }
}

fn names_an_agent(nodes: &[PlanNode], index: usize, tokens: &[Token]) -> bool {
    let PlanNodeKind::Nominal(chain) = nodes[index].kind() else { return false };
    let Some((ni, word)) = dative_word(&nodes[index], chain, tokens) else { return false };
    let Some(predicate) = clause_predicate(&nodes[index + 1..]) else { return false };
    let PlanOrigin::Tokens(span) = &predicate.origin else { return false };
    let predicate_words = &tokens[span.start..span.end];
    let takes_a_person = is_agent_passive(predicate_words) || has_verb_in(predicate_words, &HANDS_OVER_CLASSES);
    let head = &tokens[ni - 1];
    if takes_a_person && is_name_reading(head, word) && !names_another_kind(head) {
        return true;
    }
    (takes_a_person || addresses_someone(predicate_words))
        && listed_name_ends_before(tokens, ni, &word.korean)
}

fn dative_word<'a>(
    node: &PlanNode,
    chain: &'a NominalChainMatch,
    tokens: &[Token],
) -> Option<(usize, &'a NominalWord)> {
    let [word] = chain.words.as_slice() else { return None };
    let plain = chain.tail == NominalTail::None && word.realized_particles.is_none();
    let PlanOrigin::Tokens(span) = &node.origin else { return None };
    let ni = (span.start..span.end).find(|&at| tokens[at].is_surface(pos::CASE_PARTICLE, "に"))?;
    (plain && ni > span.start).then_some((ni, word))
}

fn is_name_reading(head: &Token, word: &NominalWord) -> bool {
    let surface = head.surface.as_ref();
    if !head.is(pos::NOUN) || !is_kana_spelling(surface) {
        return false;
    }
    head.is(pos::NOUN_PROPER_PERSON)
        || word.rule_id == RULE_KANA_TRANSLITERATE
        || crate::kana::transliterate_kana(surface).as_deref() == Some(word.korean.as_str())
        || crate::kana::transliterate_name(surface, &head.pron).as_deref() == Some(word.korean.as_str())
}

fn names_another_kind(head: &Token) -> bool {
    let classes = noun_class::token_noun_classes(head);
    !classes.is_empty() && !classes.contains(&NounClass::Person)
}

fn clause_predicate(rest: &[PlanNode]) -> Option<&PlanNode> {
    rest.iter()
        .take_while(|node| !matches!(node.kind(), PlanNodeKind::Punctuation { .. }))
        .find(|node| match node.kind() {
            PlanNodeKind::Predicate(_) => true,
            PlanNodeKind::Nominal(chain) => matches!(chain.tail, NominalTail::Predicate(..)),
            _ => false,
        })
}

fn is_agent_passive(words: &[Token]) -> bool {
    let Some(passive) = words.iter().position(Token::is_passive_aux) else { return false };
    let marked_verb = words[..passive]
        .rsplit(|token| token.is(pos::CONJUNCTIVE_PARTICLE))
        .next()
        .unwrap_or_default();
    !marked_verb.iter().any(|token| {
        PASSIVE_PLACE_CLASSES
            .into_iter()
            .any(|class| semantic_class::has_sym(token.lemma.sym(), class))
    })
}

fn has_verb_in(words: &[Token], classes: &[SemClass]) -> bool {
    words.iter().any(|token| {
        token.is(pos::VERB)
            && classes.iter().any(|&class| semantic_class::has_sym(token.lemma.sym(), class))
    })
}

fn addresses_someone(words: &[Token]) -> bool {
    words
        .iter()
        .any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::NiNameAddresseeVerb))
}

fn personalize_dative(particles: &mut [ParticleKind]) {
    for particle in particles {
        match particle {
            ParticleKind::Dative { personal } => *personal = true,
            ParticleKind::TopicIn => *particle = ParticleKind::TopicInPerson,
            ParticleKind::AlsoIn => *particle = ParticleKind::AlsoInPerson,
            _ => {}
        }
    }
}
