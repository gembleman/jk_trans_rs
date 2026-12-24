use jk_trans_rules_ir::chain_ir::StageFn;
use super::*;

pub fn quote_extended_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    match function {
        StageFn::QuoteExtendedKaToka => Some(quote_ka_toka(state, input)),
        StageFn::QuoteExtendedTokaVolitional => Some(quote_toka_volitional(state)),
        StageFn::QuoteExtendedToka => Some(quote_toka(state, input)),
        StageFn::QuoteExtendedTokaEven => Some(quote_toka_even(state)),
        StageFn::QuoteExtendedFocus => Some(quote_extended_focus(state, input)),
        _ => None,
    }
}

fn quote_ka_toka(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let rest = &input.tokens[state.cursor..];
    let consumed = if rest[1].is_surface(pos::CASE_PARTICLE, "と") { 3 } else { 2 };
    let (ending, extra) = match rest.get(consumed) {
        None => (ir::QUOTE_KA_TOKA, 0),
        Some(focus) if focus.is_lemma(pos::BINDING_PARTICLE, "は") => (ir::QUOTE_KA_TOKA_TOPIC, 1),
        Some(_) => (ir::QUOTE_KA_TOKA_ALSO, 1),
    };
    Proposal::done_note(state, ending, "chain.quote_ka_toka", consumed + extra, "QuoteKaToka")
}

fn quote_toka_volitional(state: &ChainState) -> Proposal {
    Proposal::done_note(
        state,
        ir::TOKA_PROPOSITIVE,
        "chain.quote_toka_volitional",
        3,
        "QuoteTokaVolitional",
    )
}

fn quote_toka(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let consumed = input.tokens.len() - state.cursor;
    let ending = ir::quote_toka_of(state.imperative_quote_mood(input));
    Proposal::done_note(state, ending, "chain.quote_toka", consumed, "QuoteToka")
}

fn quote_toka_even(state: &ChainState) -> Proposal {
    Proposal::done_note(state, ir::TOKA_EVEN, "chain.quote_toka_even", 4, "QuoteTokaEven")
}

fn quote_extended_focus(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let tail = &input.tokens[state.cursor + 1..];
    let Some((ending, consumed)) = extended_focus_ending(state, input, tail) else {
        return Proposal::NoMatch;
    };
    if state.cursor + consumed != input.tokens.len() {
        return Proposal::fail();
    }
    Proposal::done_note(state, ending, "chain.quote_extended_tail", consumed, "QuoteExtendedTail")
}

fn extended_focus_ending(
    state: &ChainState,
    input: &ChainInput<'_>,
    tail: &[Token],
) -> Option<(FrameEnding, usize)> {
    let bakari_qmood = quote_mood_from_conjugation(Some(
        input.cform_before_or_head(state.cursor).unwrap_or(CForm::EMPTY),
    ))
    .unwrap_or(QuoteMood::Declarative);
    let focus_mood = state.imperative_quote_mood(input);
    Some(match tail {
        [bakari, ni]
            if bakari.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり")
                && ni.is_surface(pos::CASE_PARTICLE, "に")
                && prev_is_quote_form(state, input) =>
        {
            (ir::quote_tte_suffix(bakari_qmood, " 듯이"), 3)
        }
        [bakari]
            if bakari.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり")
                && prev_is_quote_form(state, input)
                && bakari_text(&input.ctx.next.site, input.ctx.next.quote.bakari_thinking()).is_some() =>
        {
            let text = bakari_text(&input.ctx.next.site, input.ctx.next.quote.bakari_thinking())
                .unwrap_or(" 듯");
            (ir::quote_tte_suffix(bakari_qmood, text), 2)
        }
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => {
            let next = &input.ctx.next;
            if focus_mood == QuoteMood::Declarative && next.asks_or_defines_meaning() {
                (ir::quote_no(Particle::Topic), 2)
            } else if focus_mood == QuoteMood::Imperative && next.is_final() {
                (ir::appalled_by_quote(focus_mood), 2)
            } else if focus_mood != QuoteMood::Imperative
                && (next.is_final() || next.is_comma() && !next.denies_thought_ahead())
            {
                (FrameEnding::NANTE, 2)
            } else {
                (ir::quote_focus_of(focus_mood, Particle::Topic), 2)
            }
        }
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            (ir::quote_focus_of(focus_mood, Particle::Also), 2)
        }
        [made] if made.is_lemma(pos::ADVERBIAL_PARTICLE, "まで") => {
            (ir::quote_focus_of(focus_mood, Particle::Until), 2)
        }
        [shika] if shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか") => {
            (ir::quote_focus_of(focus_mood, Particle::Bakke), 2)
        }
        [sura]
            if sura.is(pos::ADVERBIAL_PARTICLE)
                && semantic_class::has_exact_lemma(sura, SemClass::PquoteSuraSaeLemma) => {
            (ir::quote_focus_of(focus_mood, Particle::EvenJocha), 2)
        }
        [made, ha]
            if made.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
                && ha.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            (ir::QUOTE_UNTIL_TOPIC, 3)
        }
        _ => return None,
    })
}
