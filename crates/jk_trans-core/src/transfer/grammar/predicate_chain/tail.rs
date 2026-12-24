use crate::token::pos;
use super::*;

pub mod explanation_no;
pub mod quote_after_skip;
pub mod quote_extended;
pub mod quote_tail;
pub mod quote_unlicensed;

pub use self::{
    explanation_no::explanation_no_stage_proposal, quote_extended::quote_extended_stage_proposal,
    quote_tail::quote_tail_stage_proposal, quote_unlicensed::tte_before_verb,
};

const APPEARANCE_PAST_COPULA_LEN: usize = 2;

pub fn appearance_tail_copula(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let copula = appearance_copula(input.tokens, state.cursor)?;
    let mut edits = Vec::new();
    if copula.len == APPEARANCE_PAST_COPULA_LEN {
        edits.push(Edit::Tense(Tense::Past));
    }
    if copula.polite {
        edits.push(Edit::Polite(true));
    }
    Some(Proposal::apply(state, input, copula.len, edits, "AppearanceCopula"))
}

fn default_quote_mood(has_ka: bool) -> QuoteMood {
    if has_ka { QuoteMood::Question } else { QuoteMood::Declarative }
}

pub(super) fn quote_mood_or_default(
    state: &ChainState,
    input: &ChainInput<'_>,
    has_ka: bool,
) -> QuoteMood {
    state.nucleus_quote_mood(input, has_ka).unwrap_or(default_quote_mood(has_ka))
}

pub(super) fn trailing_quote_particle_len(rest: &[Token]) -> usize {
    match rest {
        [particle, tones @ ..]
            if (particle.is_surface(pos::CASE_PARTICLE, "と") || particle.is_tte_surface_quote())
                && tones.iter().all(quote::is_quote_tone) =>
        {
            1 + tones.len()
        }
        _ => 0,
    }
}

fn closing_quote_ending(carried: YouNiQuote, input: &ChainInput<'_>) -> FrameEnding {
    if carried == YouNiQuote::Directive && !input.ctx.next.is_say_passive() {
        ir::quotative(carried.mood())
    } else {
        carried.adnominal_ending(carried.mood())
    }
}

fn carried_quote_proposal(
    state: &ChainState,
    input: &ChainInput<'_>,
    stem: Stem,
    consumed: usize,
    quote_len: usize,
    carried: YouNiQuote,
) -> Proposal {
    if state.cursor + consumed == input.tokens.len() {
        return Proposal::Done(
            stem,
            state
                .inflection(closing_quote_ending(carried, input), "chain.seeming_you_ni_quote")
                .with_polarity(Polarity::Affirmative)
                .with_tense(Tense::NonPast),
            vec![Note::new(state.cursor, state.cursor + consumed, "SeemingYouNiQuote")],
        );
    }
    if quote_len > 1 {
        return Proposal::Done(
            stem,
            state
                .inflection(ir::quotative(carried.mood()), "chain.seeming_you_ni_quote_tone")
                .with_polarity(Polarity::Affirmative)
                .with_tense(Tense::NonPast),
            vec![Note::new(state.cursor, input.tokens.len(), "SeemingYouNiQuoteTone")],
        );
    }
    if let Some(particle) = quote::quote_no_particle(&input.tokens[state.cursor + consumed..]) {
        return Proposal::Done(
            stem,
            state
                .inflection(carried.no_ending(particle), "chain.seeming_you_ni_quote_no")
                .with_polarity(Polarity::Affirmative)
                .with_tense(Tense::NonPast),
            vec![Note::new(state.cursor, input.tokens.len(), "SeemingYouNiQuoteNo")],
        );
    }
    let edits = vec![
        Edit::Stem(stem),
        Edit::Polarity(Polarity::Affirmative),
        Edit::YouNiQuote(carried),
    ];
    Proposal::apply(state, input, consumed, edits, "SeemingYouNiQuote")
}

pub fn seeming_adverbial_claim(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(SeemingFrom { stem, consumed, frame, quote_len }) = seeming_adverbial_from(input, state)
    else {
        return Proposal::NoMatch;
    };
    if let Some(carried) = frame.carried_quote() {
        return carried_quote_proposal(state, input, stem, consumed, quote_len, carried);
    }
    let consumed = consumed + quote_len;
    let ending = match &input.tokens[state.cursor + consumed..] {
        [] => Some(FrameEnding::ADVERBIAL),
        [particle] if quote_len == 0 => adverbial_particle_ending(particle),
        _ => None,
    };
    let Some(ending) = ending else {
        return Proposal::fail();
    };
    Proposal::Done(
        stem,
        state
            .inflection(ending, "chain.seeming_adverbial")
            .with_polarity(Polarity::Affirmative)
            .with_tense(Tense::NonPast),
        vec![Note::new(state.cursor, input.tokens.len(), "SeemingAdverbial")],
    )
}
