use super::*;
use super::stem::aux_verb::compound_layer::v2_after_voice_stem;
use crate::transfer::{pattern_trace, rule_fault, rule_log, stage_counts};
use jk_trans_rules_ir::span_math::Consumed;

pub struct Note {
    pub start: usize,
    pub end: usize,
    pub op: &'static str,
}

impl Note {
    pub fn new(start: usize, end: usize, op: &'static str) -> Self {
        Note { start, end, op }
    }
}

pub enum Proposal {
    NoMatch,
    Apply(Transition),
    Fail(Vec<Note>),
    Done(Stem, Inflection, Vec<Note>),
}

impl Proposal {
    pub fn fail() -> Self {
        Proposal::Fail(Vec::new())
    }

    pub fn apply(
        state: &ChainState,
        input: &ChainInput<'_>,
        span: usize,
        edits: Vec<Edit>,
        op: &'static str,
    ) -> Self {
        Transition::new(state, input, span, edits, op).map_or(Proposal::NoMatch, Proposal::Apply)
    }

    pub(super) fn done_note(
        state: &ChainState,
        ending: FrameEnding,
        chain_key: &'static str,
        consumed: usize,
        label: &'static str,
    ) -> Self {
        Self::done_note_with_stem(
            state.stem.clone(),
            state,
            ending,
            chain_key,
            state.cursor + consumed,
            label,
        )
    }

    pub(super) fn done_note_source_tense(
        state: &ChainState,
        ending: FrameEnding,
        chain_key: &'static str,
        consumed: usize,
        label: &'static str,
    ) -> Self {
        Proposal::Done(
            state.stem.clone(),
            state.source_inflection(ending, chain_key),
            vec![Note::new(state.cursor, state.cursor + consumed, label)],
        )
    }

    pub(super) fn done_note_to_end(
        state: &ChainState,
        input: &ChainInput<'_>,
        ending: FrameEnding,
        chain_key: &'static str,
        label: &'static str,
    ) -> Self {
        Self::done_note_with_stem(
            state.stem.clone(),
            state,
            ending,
            chain_key,
            input.tokens.len(),
            label,
        )
    }

    pub(super) fn done_inflected_to_end(
        stem: Stem,
        inflection: Inflection,
        state: &ChainState,
        input: &ChainInput<'_>,
        label: &'static str,
    ) -> Self {
        Proposal::Done(stem, inflection, vec![Note::new(state.cursor, input.tokens.len(), label)])
    }

    pub(super) fn done_note_with_stem(
        stem: Stem,
        state: &ChainState,
        ending: FrameEnding,
        chain_key: &'static str,
        end: usize,
        label: &'static str,
    ) -> Self {
        Proposal::Done(
            stem,
            state.inflection(ending, chain_key),
            vec![Note::new(state.cursor, end, label)],
        )
    }

    pub fn with_lead(self, note: Note) -> Self {
        match self {
            Proposal::NoMatch => Proposal::NoMatch,
            Proposal::Apply(mut transition) => {
                transition.before.insert(0, note);
                Proposal::Apply(transition)
            }
            Proposal::Fail(mut notes) => {
                notes.insert(0, note);
                Proposal::Fail(notes)
            }
            Proposal::Done(stem, inflection, mut notes) => {
                notes.insert(0, note);
                Proposal::Done(stem, inflection, notes)
            }
        }
    }
}

pub struct Transition {
    pub consumed: Consumed,
    pub edits: Vec<Edit>,
    pub op: Option<&'static str>,
    pub before: Vec<Note>,
    pub after: Vec<Note>,
}

impl Transition {
    pub fn new(
        state: &ChainState,
        input: &ChainInput<'_>,
        span: usize,
        edits: Vec<Edit>,
        op: &'static str,
    ) -> Option<Self> {
        let remaining = input.tokens.len().saturating_sub(state.cursor);
        let Some(consumed) = Consumed::new(span, remaining) else {
            rule_fault::record(op);
            return None;
        };
        Some(Transition { consumed, edits, op: Some(op), before: Vec::new(), after: Vec::new() })
    }
}

pub enum Edit {
    Stem(Stem),
    Polarity(Polarity),
    Tense(Tense),
    CompletedAspect,
    Polite(bool),
    Rule(&'static str, ChainTag),
    Other(&'static str),
    AllowBareCopula(bool),
    AllowHearsayCopula(bool),
    HeadIsPotentialLike(bool),
    AgentActive,
    ObjectToSubject(usize),
    ObjectToSource(usize),
    NegatedTeiru(NegatedTeiru),
    PastFolded,
    SourceBenefactive,
    YouNiQuote(YouNiQuote),
}

pub enum Matcher {
    Rule(usize),
}

impl Matcher {
    pub fn propose(&self, state: &ChainState, input: &ChainInput<'_>, facts: Option<&first_token::TokenFacts>) -> Proposal {
        match self {
            Matcher::Rule(index) => {
                let group = &crate::transfer::chain_ir_static::RULE_GROUPS[*index];
                if let Some(facts) = facts {
                    let may_match = facts.group_may_match(*index);
                    stage_counts::record(stage_counts::PRED_VISIT, || group.id.to_string(), may_match);
                    if !may_match {
                        let skipped_hit = stage_counts::enabled()
                            && !matches!(interp::run_uncounted(group, state, input), Proposal::NoMatch);
                        if skipped_hit {
                            stage_counts::record(stage_counts::PRED_VISIT, || format!("{}!skip_hit", group.id), true);
                        }
                        return Proposal::NoMatch;
                    }
                }
                let diagnosing = stage_counts::enabled() || rule_log::enabled() || pattern_trace::enabled();
                let branches = facts.filter(|_| !diagnosing).map(|facts| facts.branch_filter(*index));
                let proposal = interp::run(group, state, input, branches);
                let hit = !matches!(proposal, Proposal::NoMatch);
                let unguarded = facts.is_some_and(|facts| !facts.group_has_guard(*index));
                let kind = if unguarded { stage_counts::PRED_NO_GUARD } else { stage_counts::PRED_RUN };
                stage_counts::record(kind, || group.id.to_string(), hit);
                proposal
            }
        }
    }
}

pub enum Step {
    NoMatch,
    Continue,
    Done(Stem, Inflection),
    Fail,
}

impl Edit {
    fn apply(self, state: &mut ChainState) {
        match self {
            Edit::Stem(stem) => state.replace_stem(stem),
            Edit::Polarity(polarity) => state.set_polarity(polarity),
            Edit::Tense(tense) => state.tense.set_source(tense),
            Edit::CompletedAspect => state.tense.begin_completed(),
            Edit::Polite(polite) => state.polite = polite,
            Edit::Rule(rule_id, tag) => state.set_rule(rule_id, tag),
            Edit::Other(rule_id) => state.set_other(rule_id),
            Edit::AllowBareCopula(value) => state.allow_bare_copula = value,
            Edit::AllowHearsayCopula(value) => state.allow_hearsay_copula = value,
            Edit::HeadIsPotentialLike(value) => state.head_is_potential_like = value,
            Edit::AgentActive => state.argument_shift = ArgumentShift::AgentToSubject,
            Edit::ObjectToSubject(particle_token) => {
                state.argument_shift = ArgumentShift::ObjectToSubject { particle_token }
            }
            Edit::ObjectToSource(particle_token) => {
                state.argument_shift = ArgumentShift::ObjectToSource { particle_token }
            }
            Edit::NegatedTeiru(negated) => state.negated_teiru = Some(negated),
            Edit::PastFolded => state.past_folded_into_adnominal = true,
            Edit::SourceBenefactive => state.source_benefactive = true,
            Edit::YouNiQuote(carried) => state.you_ni_quote = Some(carried),
        }
    }
}

fn write_notes(input: &ChainInput<'_>, trace: &mut ChainTrace<'_>, notes: Vec<Note>) {
    for note in notes {
        trace.note(input.tokens, note.start, note.end, note.op);
    }
}

fn consume_v2_after_voice(state: &mut ChainState, input: &ChainInput<'_>) {
    let found = v2_after_voice_stem(
        input.dictionary,
        input.content,
        input.tokens,
        state.cursor,
        &state.stem,
    );
    if let Some(stem) = found {
        state.replace_stem(stem);
        state.advance(input, 1);
    }
}

pub fn apply(
    state: &mut ChainState,
    input: &ChainInput<'_>,
    trace: &mut ChainTrace<'_>,
    proposal: Proposal,
) -> Step {
    match proposal {
        Proposal::NoMatch => Step::NoMatch,
        Proposal::Fail(notes) => {
            write_notes(input, trace, notes);
            Step::Fail
        }
        Proposal::Done(stem, inflection, notes) => {
            write_notes(input, trace, notes);
            let inflection = inflection.without_consumed_completion(&stem);
            let inflection = state.release_completion_into(inflection, &stem);
            Step::Done(stem, inflection)
        }
        Proposal::Apply(transition) => {
            write_notes(input, trace, transition.before);
            let negation_was_live = state.polarity == Polarity::Negative;
            for edit in transition.edits {
                edit.apply(state);
            }
            state.settle_consumed_negation(negation_was_live);
            let start = state.cursor;
            state.advance(input, transition.consumed.get());
            if let Some(op) = transition.op {
                trace.note_head(input.tokens, start..state.cursor, op, state.head, state.head_form);
            }
            consume_v2_after_voice(state, input);
            write_notes(input, trace, transition.after);
            Step::Continue
        }
    }
}
