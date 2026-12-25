use super::adnominal::{TailStep, tail_stage};
use super::dake_tail::{
    NegatedCopula, host_verb_reads_tame_as_cause, is_dake, is_de_form,
    is_ja_form, is_no_or_n_particle_surface, is_plain_copula, negated_copula,
};
use super::pattern::is_ka_any;
use super::te_aux::{is_change_or_passive_before_tame, is_negation_morpheme};
use super::*;
use crate::data_table::DataTable;
use crate::fast_hash::HashSet;
use crate::noun_class::{self, NounClass};
use crate::noun_facet;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::TAME_CAUSE_VERB;
use crate::tame_intent;
use crate::teiru_aspect::lexical_key;
use crate::token::ctype;
use crate::transfer::grammar::nominal_chain::{HeadSem, head_sem, is_dearu_pair};
use crate::transfer::tame_sites;
pub use jk_trans_rules_ir::generate_schema::TameReading;

const PERSON_FACET: &str = "person";
const BECOME_LEMMA: &str = "成る";
const DOING_LEMMAS: [&str; 2] = ["為る", "出来る"];
const CAUSE_VERB_COLUMN: usize = 0;

fn load_cause_verbs() -> Result<HashSet<&'static str>, String> {
    TAME_CAUSE_VERB
        .read_rows(TAME_CAUSE_VERB.text())?
        .map(|row| Ok(row?.cell(CAUSE_VERB_COLUMN)))
        .collect()
}

pub static CAUSE_VERBS: DataTable<HashSet<&'static str>> = DataTable::new(load_cause_verbs);

#[derive(Clone, Copy)]
enum TameTail {
    Genitive,
    Focus(Particle),
    OnlyByMeansTopic,
    Quote,
    Question,
    Negated(NegatedCopula),
    BareCopula,
    DeAru,
}

fn outer_op_keeps_purpose(state: &ChainState) -> bool {
    let stem = &state.stem;
    stem.outer_op().is_none()
        || stem.outer_is_causative()
        || stem.outer_is_benefactive()
        || stem.outer_is_benefactive_honorific()
        || stem.outer_passive_form().is_some()
}

fn non_past_action(state: &ChainState) -> bool {
    state.tense.reading() != Tense::Past && state.stem.kind == PredKind::Action
}

fn completive_host(state: &ChainState) -> bool {
    state
        .stem
        .outer_layer()
        .is_some_and(|layer| matches!(layer.op, LayerOp::TeAux(TeAuxKind::Completive)))
}

fn agentive_host(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let completive_cause = completive_host(state) && !host_is_negated(state, input);
    non_past_action(state) && !completive_cause
}

fn is_agent_class(class: &NounClass) -> bool {
    class.is_animate() || matches!(class, NounClass::Group | NounClass::Org)
}

fn is_possible_agent(noun: &Token) -> bool {
    let agent_sem = HeadSem::PERSON | HeadSem::ORG;
    let person_facet = noun_facet::facet_ids(std::iter::once(PERSON_FACET));
    head_sem(noun, agent_sem).has(agent_sem)
        || noun_class::token_noun_classes(noun).iter().any(is_agent_class)
        || noun_facet::token_has_noun_facet(noun, 0, &person_facet)
}

fn is_inanimate_subject(noun: &Token) -> bool {
    noun.is(pos::NOUN)
        && !noun.is(pos::NOUN_PROPER)
        && !noun.is(pos::ADVERBIAL_CAPABLE)
        && !is_possible_agent(noun)
}

fn inanimate_subject(input: &ChainInput<'_>) -> bool {
    input.ctx.prev.previous_explicit_ga_content_last_token.is_some_and(is_inanimate_subject)
}

fn becomes_an_agent(state: &ChainState, input: &ChainInput<'_>) -> bool {
    last_token_before(input, state.cursor).is_some_and(|host| host.lemma_base() == BECOME_LEMMA)
        && input.ctx.prev.previous_explicit_ni_content_last_token.is_some_and(is_possible_agent)
}

fn purpose_capable(state: &ChainState, input: &ChainInput<'_>) -> bool {
    agentive_host(state, input)
        && (!host_verb_reads_tame_as_cause(state, input) || becomes_an_agent(state, input))
        && !inanimate_subject(input)
}

pub fn host_reads_purpose(state: &ChainState, input: &ChainInput<'_>) -> bool {
    purpose_capable(state, input) && outer_op_keeps_purpose(state)
}

fn has_dative_ni_clue(tail: &[Token]) -> bool {
    tail.iter().take(2).any(Token::is_ni_case_particle)
}

fn host_is_negated(state: &ChainState, input: &ChainInput<'_>) -> bool {
    last_token_before(input, state.cursor).is_some_and(is_negation_morpheme)
}

fn closing_host_reads_cause(state: &ChainState, input: &ChainInput<'_>) -> bool {
    host_is_negated(state, input)
        || (is_change_or_passive_before_tame(input, input.tokens, state.cursor)
            && !becomes_an_agent(state, input))
}

fn verb_gives_a_cause(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let mut before = input.tokens[..state.cursor].iter().rev().chain(input.content.iter().rev());
    let Some(verb) = before.next() else { return false };
    let named = if DOING_LEMMAS.contains(&verb.lemma_untagged()) {
        before.next().filter(|noun| noun.is(pos::NOUN))
    } else {
        Some(verb)
    };
    named.is_some_and(|word| CAUSE_VERBS.get().contains(lexical_key(word)))
        && !becomes_an_agent(state, input)
}

fn tokens_before_segment<'a>(input: &ChainInput<'a>) -> &'a [Token] {
    let Some((env, index)) = input.ctx.next.lazy.env_and_index() else { return &[] };
    env.segments.get(index).map_or(&[], |segment| &env.tokens[..segment.span.start])
}

fn host_names_a_state(state: &ChainState, input: &ChainInput<'_>) -> bool {
    if state.stem.outer_op().is_some() {
        return false;
    }
    let mut before = input.tokens[..state.cursor].iter().rev().chain(input.content.iter().rev());
    let Some(verb) = before.next() else { return false };
    let named = if verb.lemma_untagged() == "為る" {
        before
            .chain(tokens_before_segment(input).iter().rev())
            .find(|token| !token.is_surface(pos::CASE_PARTICLE, "と"))
    } else {
        Some(verb)
    };
    named.is_some_and(|word| {
        semantic_class::has_sym(word.lemma.untagged_sym(), SemClass::TameStateVerb)
    })
}

fn plain_verb_host<'a>(state: &ChainState, input: &ChainInput<'a>) -> Option<&'a Token> {
    last_token_before(input, state.cursor).filter(|host| {
        state.tense.reading() != Tense::Past
            && (host.is(pos::VERB) || host.is(pos::AUX_VERB))
            && host.conjugation_type.is(ctype::VERB_LIKE)
            && host.form.is_dictionary_form()
    })
}

fn tame_follows(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let head = input.tokens.get(state.cursor).or(input.ctx.next.content_first_token);
    head.is_some_and(Token::is_tame_noun)
}

fn acts_without_ability(state: &ChainState, input: &ChainInput<'_>) -> bool {
    agentive_host(state, input) && !state.stem.outer_is_existence_aux()
}

fn is_purpose_rule_particle(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "の")
        || (token.is_da_aux() && token.surface.as_ref() == "なら")
        || is_dake(token)
}

fn model_reading(host: &Token, input: &ChainInput<'_>, rule: TameReading) -> TameReading {
    let model = *tame_intent::MODEL.get();
    let recording = tame_sites::is_recording();
    if model.is_none() && !recording {
        return rule;
    }
    let Some((env, segment)) = input.ctx.next.lazy.env_and_index() else { return rule };
    let Some(tame) = tame_intent::site_token(&env, segment, host) else { return rule };
    let features = tame_intent::features(&env, tame);
    if recording {
        tame_sites::record(tame, rule, &features);
    }
    model.map_or(rule, |model| tame_intent::score(model, &features))
}

pub fn tame_reading(state: &ChainState, input: &ChainInput<'_>, tail: &[Token]) -> TameReading {
    let host = plain_verb_host(state, input).filter(|_| tame_follows(state, input));
    if host.is_some() && tail.first().is_some_and(is_purpose_rule_particle) {
        return TameReading::Purpose;
    }
    if tail.is_empty() && host_names_a_state(state, input) {
        return TameReading::Cause;
    }
    let reads_purpose = if let [ni, ha, ..] = tail
        && ni.is_ni_case_particle()
        && ha.is_ha_particle()
    {
        state.tense.reading() != Tense::Past
    } else if has_dative_ni_clue(tail) {
        agentive_host(state, input)
    } else {
        host_reads_purpose(state, input)
            && !(tail.is_empty()
                && (closing_host_reads_cause(state, input) || verb_gives_a_cause(state, input)))
    };
    let rule = if reads_purpose { TameReading::Purpose } else { TameReading::Cause };
    match host {
        Some(host)
            if tail.is_empty()
                && !host_is_negated(state, input)
                && acts_without_ability(state, input) =>
        {
            model_reading(host, input, rule)
        }
        _ => rule,
    }
}

fn is_only_particle(token: &Token) -> bool {
    is_dake(token) || token.is_surface(pos::ADVERBIAL_PARTICLE, "のみ")
}

fn is_bare_copula(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && token.has_bare_copula_spelling()
}

fn parse_tame_tail(tail: &[Token], input: &ChainInput<'_>) -> Option<(TameTail, bool)> {
    let shape = match tail {
        [no] if no.is_surface(pos::CASE_PARTICLE, "の") => TameTail::Genitive,
        [ni, ha] if ni.is_ni_case_particle() && ha.is_ha_particle() => TameTail::Focus(Particle::Topic),
        [ni, mo] if ni.is_ni_case_particle() && mo.is_mo_particle() => TameTail::Focus(Particle::Also),
        [de, mo] if is_de_form(de) && mo.is_mo_particle() => TameTail::Focus(Particle::Also),
        [only] if is_only_particle(only) => TameTail::Focus(Particle::Only),
        [only, ni] if is_only_particle(only) && ni.is_ni_case_particle() => TameTail::Focus(Particle::Only),
        [only, ja] if is_dake(only) && is_ja_form(ja) => TameTail::OnlyByMeansTopic,
        [only, de, ha] if is_dake(only) && is_de_form(de) && ha.is_ha_particle() => {
            TameTail::OnlyByMeansTopic
        }
        [da, to]
            if is_plain_copula(da) && to.is_surface(pos::CASE_PARTICLE, "と") =>
        {
            TameTail::Quote
        }
        [na, no, ka]
            if na.is_na_surface_copula()
                && is_no_or_n_particle_surface(no)
                && is_ka_any(ka)
                && input.closes_or_terminal_punct() =>
        {
            TameTail::Question
        }
        [de, aru] if is_dearu_pair(de, aru) => TameTail::DeAru,
        [copula] if is_bare_copula(copula) => TameTail::BareCopula,
        _ => TameTail::Negated(negated_copula(tail, input)?),
    };
    let polite = matches!((shape, tail), (TameTail::BareCopula, [copula]) if copula.has_desu_lemma());
    Some((shape, polite))
}

fn tame_ending(reading: TameReading, tail: TameTail) -> Option<FrameEnding> {
    use TameReading::{Cause, Purpose};
    Some(match (reading, tail) {
        (_, TameTail::Genitive) => ir::PURPOSE_ADNOMINAL,
        (Purpose, TameTail::Focus(Particle::Topic)) => ir::PURPOSE_TOPICALIZED,
        (Purpose, TameTail::Focus(Particle::Also)) => ir::PURPOSE_ALSO,
        (Purpose, TameTail::Focus(Particle::Only)) => ir::PURPOSE_ONLY,
        (Cause, TameTail::Focus(Particle::Topic)) => ir::CAUSE_TOPIC,
        (Cause, TameTail::Focus(Particle::Also)) => ir::CAUSE_ALSO,
        (Cause, TameTail::Focus(Particle::Only)) => ir::CAUSE_ONLY,
        (Purpose, TameTail::OnlyByMeansTopic) => ir::PURPOSE_ONLY_MEANS_TOPIC,
        (Cause, TameTail::OnlyByMeansTopic) => ir::CAUSE_ONLY_MEANS_TOPIC,
        (Purpose, TameTail::Quote) => ir::PURPOSE_QUOTE,
        (Cause, TameTail::Quote) => ir::CAUSE_QUOTE,
        (Purpose, TameTail::Question) => ir::PURPOSE_QUESTION,
        (Cause, TameTail::Question) => ir::CAUSE_QUESTION,
        (Purpose, TameTail::Negated(NegatedCopula::Final)) => ir::PURPOSE_NEGATE,
        (Purpose, TameTail::Negated(NegatedCopula::Past)) => ir::PURPOSE_NEGATE_PAST,
        (Purpose, TameTail::Negated(NegatedCopula::Replace)) => ir::PURPOSE_NEGATE_REPLACE,
        (Cause, TameTail::Negated(NegatedCopula::Final)) => ir::CAUSE_NEGATE,
        (Cause, TameTail::Negated(NegatedCopula::Replace)) => ir::CAUSE_NEGATE_REPLACE,
        (_, TameTail::DeAru) | (Cause, TameTail::BareCopula) => ir::CAUSE_FINAL,
        _ => return None,
    })
}

tail_stage!(pub fn adnominal_tail_tame(input, state, rest) {
    let [tame, tail @ ..] = rest else { return TailStep::Pass };
    if !tame.is_tame_noun() {
        return TailStep::Pass;
    }
    let Some((shape, polite)) = parse_tame_tail(tail, input) else { return TailStep::Pass };
    let reading = tame_reading(state, input, tail);
    match tame_ending(reading, shape) {
        Some(ending) => TailStep::claim_polite(rest.len(), ending, polite),
        None => TailStep::Pass,
    }
});
