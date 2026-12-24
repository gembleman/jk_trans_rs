use super::*;
use crate::transfer::context::next::states_condition_with_to;
use crate::transfer::grammar::QuoteCue;
use super::quote_after_skip::concessive_volitional_context;
use super::quote_tail::{QuoteTailProbe, QuoteTailStage};

const UNLICENSED_STAGES: &[QuoteTailStage] = &[
    quotative_comma,
    tte_before_verb_quote,
    to_simultaneous,
    quote_n_to,
    reported_clause,
    quote_condition,
];

pub fn unlicensed_quote_tail(probe: &QuoteTailProbe<'_, '_>) -> Proposal {
    for stage in UNLICENSED_STAGES {
        if let Some(proposal) = stage(probe) {
            return proposal;
        }
    }
    Proposal::fail()
}

fn quotative_comma(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    if tail.is_tte
        && (input.ctx.next.is_comma() || input.ctx.next.kind() == Some(BunsetsuKind::Symbol))
        && !input.ctx.next.head_is_nominal
    {
        let qmood = quote_mood_or_default(state, input, tail.has_ka);
        return Some(Proposal::done_note(
            state,
            ir::quotative(qmood),
            "chain.quotative_comma",
            tail.consumed,
            "QuotativeComma",
        ));
    }
    None
}

fn tte_before_verb_quote(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, .. } = *probe;
    if tail.is_tte
        && !tail.has_ka
        && sfp_skip == 0
        && let Some(proposal) = tte_before_verb(state, input, tail.consumed)
    {
        return Some(proposal);
    }
    None
}

fn to_simultaneous(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    if !tail.is_tte && !tail.has_ka && next_nominal_starts_with(input, "同時") {
        return Some(Proposal::done_note(
            state,
            FrameEnding::ADNOMINAL,
            "chain.to_simultaneous",
            tail.consumed,
            "ToSimultaneous",
        ));
    }
    None
}

fn quote_n_to(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    let n_quote_end = !tail.is_tte
        && !tail.has_ka
        && state.cursor > 0
        && state.cursor + tail.consumed == input.tokens.len()
        && input.ctx.next.is_final_or_symbol()
        && {
            let previous = &input.tokens[state.cursor - 1];
            (previous.is_lemma(pos::AUX_VERB, "ない")
                && previous.surface.as_ref() == "ん"
                && previous.conjugation_type.is(ctype::AUX_NU))
                || (previous.is_lemma(pos::AUX_VERB, "ない")
                    && previous.form.is_plain(JaForm::Terminal)
                    && input.ctx.next.is_question_punct()
                    && is_stative_negation_host(input, state.cursor))
        };
    if n_quote_end {
        return Some(Proposal::done_note(
            state,
            ir::quotative(QuoteMood::Declarative),
            "chain.quote_n_to",
            tail.consumed,
            "QuotativeNTo",
        ));
    }
    None
}

fn reported_clause(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    if tail.is_tte || tail.has_ka || !input.ctx.next.reports_clause_across_adjuncts(clause_host(input, state.cursor)) {
        return None;
    }
    let mood = quote_mood_or_default(state, input, false);
    Some(Proposal::done_note(
        state,
        ir::quotative(mood),
        "chain.reported_clause",
        tail.consumed,
        "QuotativeReportedClause",
    ))
}

fn quote_condition(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, .. } = *probe;
    let prev_is_negation = quote_follows_negation(probe);
    if !tail.is_tte
        && !tail.has_ka
        && !next_nominal_starts_with(input, "共")
        && (!prev_is_negation || next_is_continuing_predicate(probe, prev_is_negation))
    {
        let nucleus = state.nucleus_form(input);
        let concessive_volitional = nucleus == JaForm::Volitional && concessive_volitional_context(input);
        let completed_host_quotes = state.tense.completed_by_source_aspect()
            && !concessive_volitional
            && next_governs_state_clause(input);
        let (ending, op, tense) = if nucleus == JaForm::Imperative {
            (ir::quotative(QuoteMood::Imperative), "QuotativeImperativeTo", ConnectiveTense::Reading)
        } else if state.tense.source() == Tense::Past || completed_host_quotes || next_next_is_reporting_quote(probe) {
            (ir::quotative(QuoteMood::Declarative), "QuotativePastTo", ConnectiveTense::Reading)
        } else if concessive_volitional {
            (ir::relation(Rel::Either), "ConcessiveVolitionalTo", ConnectiveTense::Reading)
        } else if quote_follows_negative_conjecture(probe) || closes_on_adjective(probe) {
            (ir::quotative(QuoteMood::Declarative), "QuotativeMaiTo", ConnectiveTense::Reading)
        } else {
            (
                ir::relation(Rel::Condition),
                "ConditionTo",
                ConnectiveTense::of_condition_particle(&input.tokens[state.cursor + sfp_skip]),
            )
        };
        let finish = match tense {
            ConnectiveTense::Reading => Proposal::done_note,
            ConnectiveTense::Source => Proposal::done_note_source_tense,
        };
        return Some(finish(state, ending, "chain.quote_condition", tail.consumed, op));
    }

    None
}

fn closes_on_adjective(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, .. } = *probe;
    input.ctx.next.is_final_or_symbol()
        && !input.ctx.next.is_comma()
        && last_token_before(input, state.cursor)
            .is_some_and(|t| {
                t.is(pos::ADJECTIVE)
                    && !t.is_nai_adjective()
                    && (t.is_lemma(pos::ADJECTIVE, "欲しい")
                        || !input.ctx.next.closes_degree_condition() && !input.ctx.next.resumes_after_ellipsis())
            })
}

fn next_governs_state_clause(input: &ChainInput<'_>) -> bool {
    input.ctx.next.quote.licenses_tte_quote() || input.ctx.next.quote_cue(QuoteCue::PerceiveVerb)
}

fn quote_follows_negative_conjecture(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, .. } = *probe;
    input.tokens.get(..state.cursor).is_some_and(ends_with_negative_conjecture)
}

fn quote_follows_negation(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    !tail.is_tte
        && !tail.has_ka
        && state.cursor > 0
        && {
            let previous = &input.tokens[state.cursor - 1];
            previous.is(pos::AUX_VERB)
                && semantic_class::has_sym(
                    previous.lemma.untagged_sym(),
                    SemClass::NonexistenceAdjective,
                )
                && !semantic_class::has_sym(previous.surface.sym(), SemClass::NuNAuxSurface)
        }
}

fn next_is_continuing_predicate(probe: &QuoteTailProbe<'_, '_>, prev_is_negation: bool) -> bool {
    let QuoteTailProbe { state, input, .. } = *probe;
    input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        || (input.ctx.next.next_is_nominal()
            && input.ctx.next.next_next_kind == Some(BunsetsuKind::Predicate))
        || (input.ctx.next.genitive_chain_predicate().is_some()
            && (input.ctx.next.genitive_chain_starts_renyou_noun()
                || input.ctx.next.genitive_chain_predicate().is_some_and(|token| {
                    semantic_class::has_sym(token.lemma.sym(), SemClass::OmouIuContinuation)
                        && !token.form.is(JaForm::Adnominal)
                })))
        || (input.ctx.next.kind() == Some(BunsetsuKind::Nominal)
            && input.next_function_first().is_some_and(|t| t.is_da_or_desu_aux()))
        || (prev_is_negation
            && !input.ctx.next.say_verb_ahead()
            && !input.next_first().is_some_and(|t| {
                t.surface.chars().count() == 1 && t.surface.chars().all(|c| matches!(c, 'ァ'..='ヺ'))
            })
            && !state
                .cursor
                .checked_sub(2)
                .map_or_else(|| input.content.last(), |before| input.tokens.get(before))
                .is_some_and(|stem| stem.surface.as_ref() == "すま")
            && matches!(input.ctx.next.kind(), Some(BunsetsuKind::Nominal | BunsetsuKind::Adverbial)))
}

fn next_next_is_reporting_quote(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, .. } = *probe;
    if clause_host(input, state.cursor).is_some_and(states_condition_with_to) {
        return false;
    }
    input.ctx.next.next_is_nominal()
        && input.ctx.next.next_next_kind == Some(BunsetsuKind::Predicate)
        && input
            .ctx
            .next
            .next_next_content_first_token
            .is_some_and(|token| {
                quote_verb_licenses_tte(std::slice::from_ref(token))
                    && !(token.is_say_verb() && next_noun_is_what_is_said(input))
            })
        || input
            .ctx
            .next
            .genitive_chain_predicate()
            .is_some_and(|token| {
                semantic_class::has_sym(token.lemma.sym(), SemClass::OmouIuContinuation)
                    && !token.form.is(JaForm::Adnominal)
                    && !(token.is_say_verb() && next_noun_is_what_is_said(input))
            })
}

fn next_noun_is_what_is_said(input: &ChainInput<'_>) -> bool {
    input.next_function_first().is_some_and(Token::is_quote_particle)
}

fn next_nominal_starts_with(input: &ChainInput<'_>, lemma: &str) -> bool {
    input.ctx.next.next_is_nominal()
        && input.next_first().is_some_and(|token| token.lemma.as_ref() == lemma)
}

pub fn tte_before_verb(
    state: &ChainState,
    input: &ChainInput<'_>,
    consumed: usize,
) -> Option<Proposal> {
    let next_is_rentaishi = input.ctx.next.kind() == Some(BunsetsuKind::Independent)
        && (input.next_first().is_some_and(|t| t.is(pos::ADNOMINAL))
            || (input.next_first().is_some_and(|t| t.is(pos::ADVERB))
                && input.ctx.next.content_last_token.is_some_and(|t| t.is_say_verb())));
    if input.ctx.next.head_is_nominal
        || !(matches!(input.ctx.next.kind(), Some(BunsetsuKind::Predicate | BunsetsuKind::Adverbial))
            || next_is_rentaishi)
    {
        return None;
    }
    let qmood = quote_mood_or_default(state, input, false);
    if qmood == QuoteMood::Propositive
        && state.cursor == 0
        && !input.content.last().is_some_and(|t| t.is(pos::VERB))
    {
        return None;
    }
    if input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.next_first().is_some_and(|t| t.is(pos::NOUN) && !t.is(pos::NOUN_COMMON_SURU_CAPABLE))
    {
        return Some(Proposal::done_note(
            state,
            state.quote_adnominal(qmood),
            "chain.quote_adnominal_noun_pred",
            consumed,
            "QuoteAdnominalNounPred",
        ));
    }
    let topic_adverb = input.ctx.next.kind() == Some(BunsetsuKind::Adverbial)
        && input.next_first().is_some_and(|t| {
            semantic_class::has_sym(t.lemma.sym(), SemClass::PcTteBeforeVerb) || semantic_class::has_sym(t.surface.sym(), SemClass::PcTteBeforeVerb2)
        });
    let topic = next_is_rentaishi
        || topic_adverb
        || input.next_first().is_some_and(|t| t.is(pos::ADJECTIVE));
    let label = if topic { "QuoteTopicGeot" } else { "QuotativeBeforeVerb" };
    let (ending, chain_key) = if topic && qmood == QuoteMood::Declarative {
        (ir::quote_no(Particle::Topic), "chain.quote_topic_geot")
    } else {
        (ir::quotative(qmood), "chain.quotative_before_verb")
    };
    Some(Proposal::done_note(state, ending, chain_key, consumed, label))
}