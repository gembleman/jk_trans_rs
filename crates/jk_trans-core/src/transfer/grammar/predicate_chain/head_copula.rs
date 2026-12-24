use super::*;
use crate::ja_head::JaHead;
use crate::transfer::ir::Frame;
use crate::transfer::table_eval::handle::require_tail_pair;
use crate::transfer::table_eval::static_tables::necessity_tail;
use crate::transfer::grammar::nominal_chain::{
    HeadOrigin, interpret_copula_after_head, is_bare_tte_tail,
};

pub fn is_nominalizer_particle(token: &Token) -> bool {
    token.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(token.surface.sym(), SemClass::TailNominalizer)
}

fn is_explanation_no(token: &Token) -> bool {
    let is_no_particle = token.is(pos::NOMINALIZING_PARTICLE) || token.is(pos::FINAL_PARTICLE);
    is_no_particle && semantic_class::has_sym(token.surface.sym(), SemClass::TailNominalizer)
}

fn takes_copula(state: &ChainState) -> bool {
    let after_construction = state.cursor > 0 && matches!(state.head, JaHead::NaStem | JaHead::Noun);
    after_construction || state.stem.aux() == Some(AuxLayer::Appearance)
}

fn nominalizer_follows_na(state: &ChainState, input: &ChainInput<'_>) -> bool {
    matches!(
        &input.tokens[state.cursor..],
        [na, no] if na.is_plain_adnominal_da() && is_nominalizer_particle(no)
    ) && !input.closes_or_comma()
}

fn noun_head_takes_only_explanation_na(state: &ChainState, rest: &[Token]) -> bool {
    state.head == JaHead::Noun
        && matches!(rest, [na, ..] if na.is_plain_adnominal_da())
        && !matches!(rest, [_, no, ..] if is_explanation_no(no))
}

fn necessity_stem_awaits_other_tail(state: &ChainState, rest: &[Token]) -> bool {
    state.stem.outer_necessity().is_some() && !is_bare_tte_tail(rest)
}

fn combined_inflection(state: &ChainState, copula: Inflection) -> Inflection {
    let negative = state.polarity == Polarity::Negative || copula.polarity == Polarity::Negative;
    let past = state.tense.effective() == Tense::Past || copula.tense == Tense::Past;
    Inflection {
        polarity: if negative { Polarity::Negative } else { Polarity::Affirmative },
        tense: if past { Tense::Past } else { Tense::NonPast },
        polite: state.polite || copula.polite,
        past_korean_only: state.tense.completed_pending() || copula.past_korean_only,
        ..copula
    }
}

pub fn copula_declined(state: &ChainState, input: &ChainInput<'_>) -> bool {
    copula_parts(state, input).is_none()
}

fn copula_parts(state: &ChainState, input: &ChainInput<'_>) -> Option<(Option<Stem>, Inflection)> {
    Some(match head_copula_dame_stem(state, input) {
        Some(stem) => (Some(stem), copula_without_modal(state, input)?),
        None => (None, copula_reading(state, input, HeadOrigin::Construction)?),
    })
}

pub fn head_copula(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some((dame, copula)) = copula_parts(state, input) else {
        return Proposal::NoMatch;
    };
    Proposal::Done(
        dame.unwrap_or_else(|| state.stem.clone()),
        combined_inflection(state, copula),
        vec![Note::new(state.cursor, input.tokens.len(), "HeadCopula")],
    )
}

fn head_copula_dame_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    let rest = &input.tokens[state.cursor..];
    dame_condition_stem(state)
        .filter(|_| necessity_stem_awaits_other_tail(state, rest) && !follows_receiving_verb(state, input))
}

fn copula_without_modal(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let copula = copula_after(state, input, HeadOrigin::Construction)?;
    let modal = copula.ending.frames.iter().any(|frame| matches!(frame, Frame::Modal(_)));
    (!modal).then_some(copula)
}

fn rewrites_inner_verb(stem: &Stem) -> bool {
    stem.layer_slice().iter().any(|layer| {
        matches!(layer.op, LayerOp::Become | LayerOp::Benefactive | LayerOp::BenefactiveHonorific)
    })
}

fn follows_receiving_verb(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens[..state.cursor].iter().any(|token| token.lemma.as_ref() == "貰う")
}

fn dame_condition_stem(state: &ChainState) -> Option<Stem> {
    if rewrites_inner_verb(&state.stem) {
        return None;
    }
    let layer = state.stem.outer_layer()?;
    let LayerOp::Obligation(_, form) = layer.op else {
        return None;
    };
    if state.head != JaHead::NaStem || !form.is_casual() {
        return None;
    }
    require_tail_pair!(necessity_tail: Necessity::Must, NecessityForm::DameCondition);
    state.stem.with_outer_necessity_form(NecessityForm::DameCondition)
}

pub fn copula_reading(
    state: &ChainState,
    input: &ChainInput<'_>,
    origin: HeadOrigin,
) -> Option<Inflection> {
    let rest = &input.tokens[state.cursor..];
    if necessity_stem_awaits_other_tail(state, rest) {
        return None;
    }
    copula_after(state, input, origin)
}

fn copula_after(
    state: &ChainState,
    input: &ChainInput<'_>,
    origin: HeadOrigin,
) -> Option<Inflection> {
    let rest = &input.tokens[state.cursor..];
    let delegated = takes_copula(state)
        && !nominalizer_follows_na(state, input)
        && !noun_head_takes_only_explanation_na(state, rest);
    if !delegated {
        return None;
    }
    let head = last_token_before(input, state.cursor)?;
    interpret_copula_after_head(head, rest, input.ctx.next.quote_next(), origin)
}
