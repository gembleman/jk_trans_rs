use super::*;
use super::quote_tail::{QuoteTailProbe, QuoteTailStage};
use super::quote_unlicensed::unlicensed_quote_tail;
use crate::transfer::grammar::FactiveToReading;

const AFTER_SKIP_STAGES: &[QuoteTailStage] = &[
    wonder_ta_to,
    wonder_tte_ka,
    quote_invite,
    wonder_to,
    quote_toiu,
    intention_quote,
];

pub fn quote_tail_after_skip(probe: &QuoteTailProbe<'_, '_>) -> Proposal {
    for stage in AFTER_SKIP_STAGES {
        if let Some(proposal) = stage(probe) {
            return proposal;
        }
    }
    let factive = factive_reading(probe);
    if !quote_is_licensed(probe)
        || (!probe.tail.has_ka && factive == Some(FactiveToReading::Condition))
    {
        return unlicensed_quote_tail(probe);
    }
    licensed_quote_tail(probe, factive == Some(FactiveToReading::Factive))
}

fn factive_reading(probe: &QuoteTailProbe<'_, '_>) -> Option<FactiveToReading> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    if tail.is_tte {
        return None;
    }
    input.ctx.next.factive_to_reading(last_token_before(input, state.cursor))
}

pub fn nucleus_is_intention(state: &ChainState, input: &ChainInput<'_>) -> bool {
    state.nucleus_form(input) == JaForm::Volitional
        && !input.tokens[..state.cursor].last().is_some_and(|nucleus| {
            semantic_class::has_sym(nucleus.lemma.sym(), SemClass::ConcessiveVolitionalStem)
        })
}

fn next_follows_intention(input: &ChainInput<'_>) -> bool {
    let skip = NextVerbSkip { adverb: true, comma: true, elongation: false };
    input
        .ctx
        .next
        .next_verb_token(skip)
        .is_some_and(|next| semantic_class::has_sym(next.lemma.sym(), SemClass::IntentionFollow))
}

pub fn concessive_volitional_context(input: &ChainInput<'_>) -> bool {
    input.ctx.next.sentence.concessive_cue
        && input.ctx.next.clause_continues()
        && !next_follows_intention(input)
}

fn wonder_ta_to(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, after_nominalizer_no } = *probe;
    if !tail.has_ka
        && !tail.is_tte
        && !tail.followed_by_iu
        && sfp_skip == 0
        && !after_nominalizer_no
        && state.tense.source() == Tense::Past
        && state.cursor > 0
        && input.tokens[state.cursor - 1].is_ta_aux()
        && input.ctx.next.omou_discovery()
    {
        return Some(Proposal::done_note(
            state,
            ir::WONDER_NA,
            "chain.wonder_ta_to",
            tail.consumed,
            "WonderTaTo",
        ));
    }
    None
}

fn wonder_tte_ka(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, after_nominalizer_no } = *probe;
    if tail.has_ka
        && tail.is_tte
        && !tail.followed_by_iu
        && sfp_skip == 0
        && !after_nominalizer_no
    {
        let koto_de = next_is_koto_de(input);
        let break_next =
            input.ctx.next.kind() == Some(BunsetsuKind::Symbol) && input.ctx.next.punct.ellipsis_only_next;
        let thought_next = input
            .ctx
            .next
            .next_verb_token(NextVerbSkip::NONE)
            .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::ThinkFollow));
        let adverb_next = state.polarity == Polarity::Negative && wonder_to_adverb_verb(input);
        if koto_de || break_next || thought_next || adverb_next {
            let conn = if koto_de { ir::WONDER_VOLITIONAL_BARE } else { wonder_conn(state, input) };
            return Some(Proposal::done_note(
                state,
                conn,
                "chain.wonder_tte_ka",
                tail.consumed,
                "WonderTteKa",
            ));
        }
    }
    None
}

fn quote_invite(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, .. } = *probe;
    if tail.has_ka
        && !tail.is_tte
        && !tail.followed_by_iu
        && sfp_skip == 0
        && state.polarity == Polarity::Negative
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.next_first().is_some_and(|t| {
            semantic_class::has_sym(t.lemma.sym(), SemClass::PcQuoteInvite)
        })
    {
        return Some(Proposal::done_note(
            state,
            ir::QUOTE_INVITE,
            "chain.quote_invite",
            tail.consumed,
            "QuoteInvite",
        ));
    }
    None
}

fn wonder_to(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, after_nominalizer_no } = *probe;
    if tail.has_ka
        && !tail.is_tte
        && !tail.followed_by_iu
        && sfp_skip == 0
        && (wonder_to_context(input, true)
            || (after_nominalizer_no && wonder_to_after_adverb(input))
            || wonder_to_object_verb(input)
            || wonder_to_adverb_verb(input)
            || host_is_volitional(state, input)
            || (input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && !input.ctx.next.quote.licenses_tte_quote()))
    {
        let conn = wonder_idiom_conn(state, input).unwrap_or_else(|| wonder_conn(state, input));
        return Some(Proposal::done_note(state, conn, "chain.wonder_to", tail.consumed, "WonderTo"));
    }
    None
}

fn quote_toiu(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    if tail.followed_by_iu {
        let qmood = quote_mood_or_default(state, input, tail.has_ka);
        return Some(Proposal::done_note(
            state,
            state.quote_adnominal(qmood),
            "chain.quote_toiu",
            tail.consumed,
            "QuoteAdnominalToiu",
        ));
    }
    None
}

fn intention_quote(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    let last_before = input.token_before_or_none(state.cursor);
    let concessive_intention = last_before.is_some_and(|last| {
        last.form.is(JaForm::Volitional)
            && semantic_class::has_sym(last.lemma.sym(), SemClass::ConcessiveVolitionalStem)
    }) && !matches!(state.stem.aux(), Some(AuxLayer::Potential { .. }))
        && next_follows_intention(input);
    if !tail.has_ka
        && !tail.is_tte
        && (nucleus_is_intention(state, input) || concessive_intention)
    {
        let goes_to_licensed_quote = input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && input.ctx.next.quote.licenses_tte_quote()
            && input
                .ctx
                .next
                .content_last_token
                .is_some_and(|token| !semantic_class::has_sym(token.lemma.sym(), SemClass::PcIntentionQuote));
        if !goes_to_licensed_quote {
            let (relation, trace_name) = if concessive_volitional_context(input) {
                (Rel::Either, "ConcessiveVolitional")
            } else {
                (Rel::Intention, "Intention")
            };
            return Some(Proposal::done_note(
                state,
                ir::relation(relation),
                "chain.intention",
                tail.consumed,
                trace_name,
            ));
        }
    }
    None
}

fn echoes_a_state(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    let states = |last: &Token| {
        (last.is(pos::ADJECTIVE) && last.lemma_base() != "無い")
            || last.is_lemma(pos::AUX_VERB, "たい")
            || last.is_lemma(pos::VERB, "居る")
            || last.is_lemma(pos::VERB, "有る")
    };
    !tail.is_tte
        && !tail.has_ka
        && input.ctx.next.is_question_punct()
        && last_token_before(input, state.cursor).is_some_and(states)
}

fn quote_is_licensed(probe: &QuoteTailProbe<'_, '_>) -> bool {
    let QuoteTailProbe { state, input, tail, sfp_skip, .. } = *probe;
    let next_is_bare_suru = !tail.is_tte
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.next_first().is_some_and(|token| token.lemma.as_ref() == "為る")
        && input.ctx.next.content_last_token.is_some_and(|token| token.lemma.as_ref() == "為る");

    input.ctx.next.quote.licenses_tte_quote()
        || (tail.is_tte && (input.ctx.next.head_is_nominal || input.ctx.next.is_final()))
        || next_is_bare_suru
        || (!tail.is_tte
            && !tail.has_ka
            && input.ctx.next.quote.quote_after_break()
            && last_token_before(input, state.cursor)
                .is_some_and(|previous| {
                    previous.is(pos::ADJECTIVE)
                        || (previous.is(pos::AUX_VERB)
                            && semantic_class::has_sym(previous.lemma.sym(), SemClass::PcQuoteIsLicensed))
                }))
        || echoes_a_state(probe)
        || (tail.is_tte
            && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && input.next_first().is_some_and(tte_only_quote_verb))
        || (sfp_skip == 1 && input.ctx.next.kind() == Some(BunsetsuKind::Predicate))
        || (tail.is_tte && tail.has_ka && input.ctx.next.kind() == Some(BunsetsuKind::Predicate))
}

fn licensed_quote_tail(probe: &QuoteTailProbe<'_, '_>, factive: bool) -> Proposal {
    if let Some(proposal) = quote_adnominal_head(probe) {
        return proposal;
    }
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    let qmood_from_head = state.nucleus_quote_mood(input, tail.has_ka);
    let obligation_trailing =
        state.last == ChainTag::ObligationCasual && tail.is_tte && !tail.has_ka;
    if qmood_from_head.is_none()
        && tail.is_tte
        && !obligation_trailing
        && input.ctx.next.kind() != Some(BunsetsuKind::Predicate)
        && !input.ctx.next.head_is_nominal
        && input.ctx.next.is_final()
    {
        return hearsay_or_ka_tail(probe);
    }
    let qmood = qmood_from_head.unwrap_or(default_quote_mood(tail.has_ka));
    if qmood == QuoteMood::Declarative && factive {
        return Proposal::done_note(
            state,
            ir::quote_factive(),
            "chain.quote_factive",
            tail.consumed,
            "QuoteFactive",
        );
    }
    Proposal::done_note(state, ir::quotative(qmood), "chain.quotative", tail.consumed, "Quotative")
}

fn quote_adnominal_head(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, .. } = *probe;
    let next = &input.ctx.next;
    if tail.is_tte && next.evaluates_quote_nominally() && !tail.has_ka {
        let qmood = quote_mood_or_default(state, input, false);
        if qmood == QuoteMood::Declarative {
            return Some(Proposal::done_note(
                state,
                ir::quote_no(Particle::Topic),
                "chain.quote_topic_geot",
                tail.consumed,
                "QuoteTopicGeot",
            ));
        }
    }
    let before_nominal = tail.is_tte
        && next.head_is_nominal
        && !next.attends_quote_verb()
        && !next.is_verbal_noun_predicate();
    let before_say_passive = state.you_ni_quote.is_some() && next.is_say_passive();
    if before_nominal || before_say_passive {
        let qmood = quote_mood_or_default(state, input, tail.has_ka);
        return Some(Proposal::done_note(
            state,
            state.quote_adnominal(qmood),
            "chain.quote_adnominal",
            tail.consumed,
            "QuoteAdnominal",
        ));
    }
    None
}

fn hearsay_or_ka_tail(probe: &QuoteTailProbe<'_, '_>) -> Proposal {
    let QuoteTailProbe { state, input, tail, after_nominalizer_no, .. } = *probe;
    if tail.has_ka && !after_nominalizer_no {
        let prev_form = input.cform_before_or_head(state.cursor);
        if prev_form.is_some_and(|form| form.is(JaForm::Volitional)) {
            return Proposal::done_note(
                state,
                wonder_conn(state, input),
                "chain.wonder_tte_ka",
                tail.consumed,
                "WonderTteKa",
            );
        }
        if state.cursor >= 2
            && input.tokens[state.cursor - 1].is_ta_aux()
            && input.tokens[state.cursor - 2].surface.as_ref() == "て"
            && (state.cursor >= 3 || input.content.last().is_some_and(|t| t.surface.as_ref() == "よっ"))
            && (state.cursor < 3 || input.tokens[state.cursor - 3].surface.as_ref() == "よっ")
        {
            return Proposal::fail();
        }
    }
    if tail.has_ka {
        return Proposal::done_note(
            state,
            ir::quotative(QuoteMood::Question),
            "chain.quotative_ka",
            tail.consumed,
            "QuotativeKa",
        );
    }
    let said = if state.polite { FrameEnding::HEARSAY } else {
        ir::quotative(QuoteMood::Declarative)
    };
    let ending = if tail.is_tte {
        input.ctx.next.sentence.final_tte_ending(said)
    } else {
        FrameEnding::HEARSAY
    };
    Proposal::done_note(state, ending, "chain.hearsay", tail.consumed, "Hearsay")
}
