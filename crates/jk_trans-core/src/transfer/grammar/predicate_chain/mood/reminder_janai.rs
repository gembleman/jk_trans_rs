use crate::token::{CopulaForm, pos};
use super::*;
use crate::transfer::grammar::predicate_chain::pattern::is_ka_any;

fn is_no(t: &Token) -> bool {
    t.lemma.as_ref() == "の"
}

fn is_ne_or_na_particle(t: &Token) -> bool {
    t.is_lemma(pos::FINAL_PARTICLE, "ね") || t.is_lemma(pos::FINAL_PARTICLE, "な")
}

fn shape_and_tail<'a>(
    state: &ChainState,
    input: &ChainInput<'a>,
) -> Option<(ReminderNegation, &'a [Token])> {
    let tokens = input.tokens;
    let shape = reminder_negation_shape(&tokens[state.cursor..])?;
    let tail = &tokens[state.cursor + shape.head_len..];
    Some((shape, tail))
}

fn zu_not_that_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let (_, tail) = shape_and_tail(state, input)?;
    let (ending, _, _) =
        not_that_tail_ending(tail, false, false, input.ctx.next.is_final(), input.ctx.next.is_question_punct())?;
    Some(state.inflection(ending, "chain.zu_not_that"))
}

fn reminder_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let (shape, tail) = shape_and_tail(state, input)?;
    let (tail_polite, ending) = reminder_ending(&shape, tail)?;
    Some(state.inflection(ending, "chain.reminder").with_polite(state.polite || tail_polite || shape.polite))
}

fn tail_proposal(
    state: &ChainState,
    input: &ChainInput<'_>,
    inflection: Inflection,
    label: &'static str,
) -> Proposal {
    let note = Note::new(state.cursor, input.tokens.len(), label);
    Proposal::Done(state.stem.clone(), inflection, vec![note])
}

pub fn zu_not_that_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let inflection = zu_not_that_inflection(state, input)?;
    Some(tail_proposal(state, input, inflection, "ZuNotThat"))
}

pub fn reminder_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let inflection = reminder_inflection(state, input)?;
    Some(tail_proposal(state, input, inflection, "Reminder"))
}

fn reminder_ending(shape: &ReminderNegation, tail: &[Token]) -> Option<(bool, FrameEnding)> {
    let asks_with_no = tail.iter().any(is_no);
    let opens_with_question = tail.first().is_some_and(|t| is_ka_any(t) || is_no(t));
    match tail {
        [] if !shape.uses_dewa || shape.polite => Some((false, FrameEnding::REMINDER)),
        _ if opens_with_question
            && reminder_tail_complete(tail)
            && (!asks_with_no || !shape.uses_dewa && !shape.polite) =>
        {
            Some((false, FrameEnding::REMINDER))
        }
        [desu, ka] if !shape.polite && desu.is_desu_aux() && is_ka_any(ka) => Some((true, FrameEnding::REMINDER)),
        [desu, ka, rest @ ..]
            if !shape.polite
                && desu.is_copula(CopulaForm::Polite)
                && is_ka_any(ka)
                && !matches!(rest, [particle] if is_ne_or_na_particle(particle))
                && finals_or_empty(rest) =>
        {
            Some((true, FrameEnding::REMINDER))
        }
        _ => None,
    }
}
