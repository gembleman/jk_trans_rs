use super::*;

fn indirect_has_no(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens.get(state.cursor).is_some_and(is_nominalizer_no)
}

fn indirect_tail<'a>(state: &ChainState, input: &'a ChainInput<'_>) -> &'a [Token] {
    let start = state.cursor + usize::from(indirect_has_no(state, input)) + 1;
    input.tokens.get(start..).unwrap_or(&[])
}

pub fn indirect_head_len(state: &ChainState, input: &ChainInput<'_>) -> Option<usize> {
    let rest = input.tokens.get(state.cursor..)?;
    let len = usize::from(rest.first().is_some_and(is_nominalizer_no)) + 1;
    (rest.len() >= len).then_some(len)
}

pub fn indirect_foci(state: &ChainState, input: &ChainInput<'_>) -> &'static [ir::Particle] {
    let foci = embedded_clause_particle_tail(indirect_tail(state, input)).unwrap_or(&[]);
    governed_foci(foci, input.ctx.next.next_is_factive_verb(), input.ctx.next.next_verb().ni_frame)
}

pub fn indirect_foci_tail(state: &ChainState, input: &ChainInput<'_>) -> bool {
    embedded_question_particle_tail(indirect_tail(state, input)).is_some()
}

pub fn indirect_pair_tail(state: &ChainState, input: &ChainInput<'_>) -> bool {
    embedded_clause_particle_tail(indirect_tail(state, input)).is_some()
}

pub fn indirect_foci_is_also(state: &ChainState, input: &ChainInput<'_>) -> bool {
    embedded_question_particle_tail(indirect_tail(state, input)) == Some(&[ir::Particle::Also][..])
}

pub fn indirect_copula_text(state: &ChainState, input: &ChainInput<'_>) -> bool {
    embedded_question_copula_text(indirect_tail(state, input)).is_some()
}

fn indirect_prospective_action(state: &ChainState, input: &ChainInput<'_>) -> bool {
    !indirect_has_no(state, input) && state.tense.source() == Tense::NonPast && state.stem.kind == PredKind::Action
}

pub fn indirect_dative_ending(input: &ChainInput<'_>) -> FrameEnding {
    let next = &input.ctx.next;
    let foci = governed_foci(
        &[ir::Particle::Dative],
        next.next_is_factive_verb(),
        next.next_verb().ni_frame,
    );
    ir::embedded_question(false, foci)
}

pub fn indirect_kurai_ending(state: &ChainState, input: &ChainInput<'_>) -> FrameEnding {
    ir::embedded_question_copula(indirect_prospective_action(state, input), " 정도")
}

pub fn indirect_copula_ending(state: &ChainState, input: &ChainInput<'_>) -> FrameEnding {
    match embedded_question_copula_text(indirect_tail(state, input)) {
        Some(text) => ir::embedded_question_copula(indirect_prospective_action(state, input), text),
        None => FrameEnding::QUESTION,
    }
}

pub fn next_is_uncertain_predicate(input: &ChainInput<'_>) -> bool {
    let is_uncertain = |token: Option<&Token>| token.is_some_and(is_uncertain_verb);
    match input.ctx.next.kind() {
        Some(BunsetsuKind::Predicate) => is_uncertain(input.next_first()),
        Some(BunsetsuKind::Nominal) => input
            .next_first()
            .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::WhetherClauseHeadLemma)),
        Some(BunsetsuKind::Adverbial) => {
            input.next_first().is_some_and(|t| t.is_lemma(pos::ADVERB, "どう"))
        }
        _ => false,
    }
}
