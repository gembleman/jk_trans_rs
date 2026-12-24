use jk_trans_rules_ir::chain_ir::StageFn;
use super::*;
use super::quote_after_skip::quote_tail_after_skip;

#[derive(Clone, Copy)]
struct QuoteHeadProbe<'a, 'i> {
    state: &'a ChainState,
    input: &'a ChainInput<'i>,
    sfp_skip: usize,
}

#[derive(Clone, Copy)]
pub struct QuoteTailProbe<'a, 'i> {
    pub state: &'a ChainState,
    pub input: &'a ChainInput<'i>,
    pub tail: &'a QuoteTail,
    pub sfp_skip: usize,
    pub after_nominalizer_no: bool,
}

pub type QuoteTailStage = fn(&QuoteTailProbe<'_, '_>) -> Option<Proposal>;

const NOMINALIZED_KA_STAGES: &[QuoteTailStage] = &[
    wonder_tte_nominalized,
    quote_adnominal_ka,
];

pub fn quote_tail_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    match function {
        StageFn::QuoteTailPermission => Some(permission_quote(state)),
        StageFn::QuoteTailObligationTte => Some(obligation_to_tte(state, input)),
        StageFn::QuoteTailDaTo => Some(quote_da_to(state)),
        StageFn::QuoteTailWonderToTopic => Some(wonder_to_topic(state, input)),
        StageFn::QuoteTailScan => {
            let head = QuoteHeadProbe { state, input, sfp_skip: sfp_tte_skip(state, input) };
            Some(quote_tail_scan(&head))
        }
        _ => None,
    }
}

fn quote_tail_scan(head: &QuoteHeadProbe<'_, '_>) -> Proposal {
    let QuoteHeadProbe { state, input, .. } = *head;
    let sfp_skip = head.sfp_skip;
    let Some(mut tail) = quote_tail_for_cursor(state, input, sfp_skip) else {
        return Proposal::NoMatch;
    };
    tail.consumed += sfp_skip;
    if state.cursor + tail.consumed != input.tokens.len() {
        return Proposal::fail();
    }
    let after_nominalizer_no = state.cursor > 0 && is_nominalizer_no(&input.tokens[state.cursor - 1]);
    let probe = QuoteTailProbe { state, input, tail: &tail, sfp_skip, after_nominalizer_no };
    for stage in NOMINALIZED_KA_STAGES {
        if let Some(proposal) = stage(&probe) {
            return proposal;
        }
    }
    let proposal = quote_tail_after_skip(&probe);
    let leaves_embedded_question_to_tail_table =
        tail.has_ka && !tail.is_tte && !tail.followed_by_iu && sfp_skip == 0;
    if sfp_skip == 1 {
        proposal.with_lead(Note::new(state.cursor, state.cursor + 1, "QuoteSfpSkip"))
    } else if leaves_embedded_question_to_tail_table && matches!(proposal, Proposal::Fail(_)) {
        Proposal::NoMatch
    } else {
        proposal
    }
}

fn sfp_tte_skip(state: &ChainState, input: &ChainInput<'_>) -> usize {
    match &input.tokens[state.cursor..] {
        [sfp, tte]
            if sfp.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(sfp.surface.sym(), SemClass::QuoteTailParticleSurface)
                && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
                && !input.ctx.next.head_is_nominal
                && (input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
                    || input.ctx.next.is_comma()) =>
        {
            1
        }
        _ => 0,
    }
}

fn quote_tail_for_cursor(state: &ChainState, input: &ChainInput<'_>, sfp_skip: usize) -> Option<QuoteTail> {
    quote_tail_from(input.tokens, state.cursor + sfp_skip).filter(|tail| {
        if !tail.is_tte {
            return true;
        }
        let is_valid_quote_form = |form: CForm| form.function.closes_quote();
        if state.cursor == 0 {
            input.head_cform().is_some_and(is_valid_quote_form)
                || input.content.last().is_some_and(|t| t.surface.as_ref() == "めでとう")
        } else if state.last == ChainTag::ObligationCasual || state.you_ni_quote.is_some() {
            true
        } else if is_nominalizer_no(&input.tokens[state.cursor - 1]) {
            if state.cursor == 1 {
                input.head_cform().is_some_and(is_valid_quote_form)
            } else {
                is_valid_quote_form(input.tokens[state.cursor - 2].form)
            }
        } else {
            is_valid_quote_form(input.tokens[state.cursor - 1].form)
                || input.tokens[state.cursor - 1].is_appearance_sou()
        }
    })
}

fn permission_quote(state: &ChainState) -> Proposal {
    Proposal::done_note(
        state,
        ir::quotative(QuoteMood::Declarative),
        "chain.permission_quote",
        1,
        "PermissionQuote",
    )
}

fn obligation_to_tte(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let stem = obligation_stem(state, input);
    Proposal::Done(
        stem,
        state
            .inflection(ir::quotative(QuoteMood::Declarative), "chain.obligation_to_tte")
            .with_polarity(Polarity::Affirmative),
        vec![Note::new(state.cursor, state.cursor + 2, "ObligationToTte")],
    )
}

fn quote_da_to(state: &ChainState) -> Proposal {
    Proposal::done_note(
        state,
        ir::quotative(QuoteMood::Declarative),
        "chain.quote_da_to",
        2,
        "QuoteDaTo",
    )
}

fn wonder_to_topic(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let rest = &input.tokens[state.cursor..];
    let conn = if rest[rest.len() - 1].is_surface(pos::BINDING_PARTICLE, "も") {
        ir::WONDER_VOLITIONAL_ALSO
    } else {
        ir::WONDER_VOLITIONAL_TOPIC
    };
    Proposal::done_note(state, conn, "chain.wonder_to_topic", rest.len(), "WonderToTopic")
}

fn wonder_tte_nominalized(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, sfp_skip, after_nominalizer_no } = *probe;
    if after_nominalizer_no
        && tail.is_tte
        && tail.has_ka
        && !tail.followed_by_iu
        && sfp_skip == 0
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && wonder_to_context(input, true)
    {
        return Some(Proposal::done_note(
            state,
            ir::WONDER_NOMINALIZED,
            "chain.wonder_tte",
            tail.consumed,
            "WonderTte",
        ));
    }
    None
}

fn quote_adnominal_ka(probe: &QuoteTailProbe<'_, '_>) -> Option<Proposal> {
    let QuoteTailProbe { state, input, tail, after_nominalizer_no, .. } = *probe;
    if after_nominalizer_no
        && tail.is_tte
        && tail.has_ka
        && !tail.followed_by_iu
        && input.ctx.next.head_is_nominal
        && !input.ctx.next.is_comma()
    {
        return Some(Proposal::done_note(
            state,
            ir::quote_adnominal(QuoteMood::Question),
            "chain.quote_adnominal_ka",
            tail.consumed,
            "QuoteAdnominalKa",
        ));
    }
    None
}
