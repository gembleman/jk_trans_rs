use jk_trans_rules_ir::chain_ir::fixed::StageFn;
use super::*;
use crate::token::TeLink;

enum ConnStep {
    Conn(FrameEnding),
    Finish(Proposal),
}

impl ConnStep {
    fn rewrite_if(hit: bool, to: FrameEnding, conn: FrameEnding) -> ConnStep {
        ConnStep::Conn(if hit { to } else { conn })
    }
}

#[derive(Clone, Copy)]
struct ConnectiveProbe<'a, 'i> {
    state: &'a ChainState,
    input: &'a ChainInput<'i>,
    consumed: usize,
}

type ConnStage = fn(&ConnectiveProbe, FrameEnding) -> ConnStep;

static CONN_STAGES: [(StageFn, ConnStage); 14] = [
    (StageFn::ConnectiveBenefactiveArigatou, try_benefactive_arigatou),
    (StageFn::ConnectiveTeEmotionFollows, try_te_emotion_follows),
    (StageFn::ConnectiveTeAdjectiveNegativePotential, try_te_adjective_negative_potential),
    (StageFn::ConnectiveNaruResultTo, try_naru_result_to),
    (StageFn::ConnectiveCauseTe, try_cause_te),
    (StageFn::ConnectiveTokoroYangbo, try_tokoro_yangbo),
    (StageFn::ConnectiveMikaneru, try_mikaneru),
    (StageFn::ConnectiveIkuKuruHead, try_iku_kuru_head),
    (StageFn::ConnectiveTeStateChange, try_te_state_change),
    (StageFn::ConnectiveDamatteAdverb, try_damatte_adverb),
    (StageFn::ConnectiveTeMotionHead, try_te_motion_head),
    (StageFn::ConnectiveBaYokatta, try_ba_yokatta),
    (StageFn::ConnectivePastNdeReason, try_past_nde_reason),
    (StageFn::ConnectiveAndTeHada, try_and_te_hada),
];

const CONNECTIVE_NOTE: &str = "Connective";

impl<'a, 'i> ConnectiveProbe<'a, 'i> {
    fn note(&self) -> Note {
        Note::new(self.state.cursor, self.state.cursor + self.consumed, CONNECTIVE_NOTE)
    }

    fn done(&self, ending: FrameEnding, rule_id: &'static str) -> Proposal {
        Proposal::done_note(self.state, ending, rule_id, self.consumed, CONNECTIVE_NOTE)
    }

    fn single_te(&self) -> bool {
        self.consumed == 1 && self.input.tokens[self.state.cursor].is_te_de()
    }

    fn lone_te(&self) -> bool {
        self.single_te() && self.input.tokens.len() == 1
    }

    fn head_single_lemma_is(&self, lemma: &str) -> bool {
        self.input.head_single_token.is_some_and(|head| head.lemma.as_ref() == lemma)
    }

    fn next_is_predicate(&self) -> bool {
        self.input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
    }

    fn head_is_predicate(&self) -> bool {
        self.input.ctx.next.te_head_is_predicate()
    }
}

fn try_benefactive_arigatou(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.state.stem.outer_is_benefactive_honorific()
        && is_arigatou_next(p.input);
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_te_emotion_follows(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And) && p.single_te() && emotion_follows(p.input.ctx);
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_te_adjective_negative_potential(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.single_te()
        && adjective_before_negative_potential(p.input);
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_naru_result_to(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.input.ctx.prev.previous_nominal_to()
        && p.input.tokens.len() == 1
        && is_naru_content(p.input.content);
    ConnStep::rewrite_if(hit, ir::INFINITIVE, conn)
}

fn try_cause_te(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.consumed == 1
        && p.input.tokens[p.state.cursor].is_cause_te();
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_tokoro_yangbo(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.consumed == 1
        && p.input.tokens[p.state.cursor].mark.retag == Some(crate::token::RetagMark::TokoroYangbo);
    ConnStep::rewrite_if(hit, ir::INFINITIVE, conn)
}

fn try_mikaneru(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And) && p.lone_te() && p.head_single_lemma_is("見かねる");
    ConnStep::rewrite_if(hit, ir::INFINITIVE, conn)
}

fn try_iku_kuru_head(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.input.tokens.len() == 1
        && p.head_is_predicate()
        && p.input
            .head_single_token
            .is_some_and(|head| head.is_lemma(pos::VERB, "行く") || head.is_lemma(pos::VERB, "来る"));
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_te_state_change(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.lone_te()
        && p.head_is_predicate()
        && !next_starts_with_auxiliary_verb(p.input)
        && !next_lists_a_property(p.input)
        && p.input.te_state_change_head();
    ConnStep::rewrite_if(hit, ir::relation(Rel::Sequence), conn)
}

fn try_damatte_adverb(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::And)
        && p.lone_te()
        && p.state.cursor == 0
        && p.state.polarity == Polarity::Affirmative
        && p.state.tense.source() == Tense::NonPast
        && p.next_is_predicate()
        && p.input.head_single_token.is_some_and(|head| head.is_lemma(pos::VERB, "黙る"));
    if !hit {
        return ConnStep::Conn(conn);
    }
    ConnStep::Finish(Proposal::Done(
        Stem::regular("잠자코".to_string(), PredKind::Descriptive).with_closed(),
        p.state.inflection(FrameEnding::ADVERBIAL, "chain.damatte_adverb"),
        vec![p.note(), Note::new(0, 1, "SilentlyAdverb")],
    ))
}

fn try_te_motion_head(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let next = &p.input.ctx.next;
    if !(ir::is_relation(conn, Rel::And) && p.lone_te() && next.kind().is_some()) {
        return ConnStep::Conn(conn);
    }
    let time_follows = next.next_is_nominal()
        && next.content_first_token.is_some_and(|t| t.is(pos::NOUN_NUMERAL));
    ConnStep::Conn(match p.input.head_single_token.map(|head| head.lemma.as_ref()) {
        Some(word) if semantic_class::has(word, SemClass::WalkRunLemma) && time_follows => ir::relation(Rel::Sequence),
        Some(word)
            if semantic_class::has(word, SemClass::MovePostureVerbLemma) && next.later_predicate_is_move_verb() => {
            ir::relation(Rel::Sequence)
        }
        Some("急ぐ") if next.later_predicate_is_move_verb() => ir::INFINITIVE,
        _ => conn,
    })
}

fn try_ba_yokatta(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = ir::is_relation(conn, Rel::Condition)
        && p.consumed == 1
        && p.input.ctx.next.next_is_yokatta()
        && p.input.tokens[p.state.cursor].is_surface(pos::CONJUNCTIVE_PARTICLE, "ば");
    if !hit {
        return ConnStep::Conn(conn);
    }
    ConnStep::Finish(p.done(ir::cond_wish(""), "chain.ba_yokatta"))
}

fn try_past_nde_reason(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let nde = nde_surface(p.input.tokens, p.state.cursor, p.consumed);
    let hit = (ir::is_relation(conn, Rel::Sequence) || ir::is_relation(conn, Rel::And))
        && p.state.tense.reading() == Tense::Past
        && nde;
    ConnStep::rewrite_if(hit, ir::relation(Rel::Reason), conn)
}

fn try_and_te_hada(p: &ConnectiveProbe, conn: FrameEnding) -> ConnStep {
    let hit = conn == ir::relation(Rel::And)
        && p.single_te()
        && !p.input.ctx.next.is_comma()
        && p.input.ctx.before.object()
        && p.input.ctx.scope.written_line()
        && !p.input.ctx.next.main_clause_directive()
        && is_hada_compound_stem(&p.state.stem)
        && !p.input.next_first().is_some_and(|next| next.is(pos::VERB_NON_INDEPENDENT));
    ConnStep::rewrite_if(hit, ir::AND_TE, conn)
}

fn nde_surface(tokens: &[Token], cursor: usize, consumed: usize) -> bool {
    (consumed == 1 && tokens[cursor].surface.as_ref() == "んで")
        || (consumed == 2
            && tokens[cursor].surface.as_ref() == "ん"
            && tokens[cursor + 1].surface.as_ref() == "で")
}

fn is_hada_compound_stem(stem: &Stem) -> bool {
    stem.text.ends_with('하') && stem.text != "하" && !stem.text.ends_with(" 하")
}

pub fn adjective_before_negative_potential(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    input.content.last().is_some_and(|last| last.is(pos::ADJECTIVE))
        && next.kind() == Some(BunsetsuKind::Predicate)
        && next.follow.function_has_negation()
        && (next.content_first_token.is_some_and(is_godan_potential)
            || next.function_first_token.is_some_and(|token| token.is_lemma(pos::AUX_VERB, "られる")))
}

fn next_starts_with_auxiliary_verb(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| next.is(pos::VERB_NON_INDEPENDENT))
}

fn next_lists_a_property(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| {
        (next.is(pos::ADJECTIVE) || next.is(pos::ADJECTIVAL_NOUN))
            && !next.form.is_stem_continuative()
            && !is_emotion_token(next)
    })
}

fn learned_te_relation(
    state: &ChainState,
    input: &ChainInput<'_>,
    conn: FrameEnding,
    consumed: usize,
) -> FrameEnding {
    let cause = ir::is_relation(conn, Rel::And)
        && consumed == 1
        && input.tokens[state.cursor].is_te_de()
        && input.tokens[state.cursor].mark.te_link == Some(TeLink::Cause);
    if cause { ir::relation(Rel::Sequence) } else { conn }
}

fn connective_ending(
    state: &ChainState,
    input: &ChainInput<'_>,
    conn: FrameEnding,
    consumed: usize,
) -> FrameEnding {
    let conn = learned_te_relation(state, input, conn, consumed);
    finalize_connective(conn, &input.tokens[state.cursor..], &input.ctx.next)
}

pub fn match_connective_from_rung(
    first: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Proposal {
    let Some(Connective { ending: mut conn, consumed, .. }) = connective_from(input, state) else {
        return Proposal::NoMatch;
    };
    debug_assert!(state.cursor + consumed == input.tokens.len());
    let probe = ConnectiveProbe { state, input, consumed };
    let start = CONN_STAGES
        .iter()
        .position(|(function, _)| *function == first)
        .expect("match_connective_from_rung starts at a CONN_STAGES stage");
    for (_, stage) in &CONN_STAGES[start..] {
        match stage(&probe, conn) {
            ConnStep::Conn(next) => conn = next,
            ConnStep::Finish(proposal) => return proposal,
        }
    }
    probe.done(connective_ending(state, input, conn, consumed), "chain.connective")
}

pub fn connective_found(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    connective_from(input, state).is_some()
}

pub fn connective_ending_call(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> FrameEnding {
    let found = connective_from(input, state).expect("connective.found guards connective_ending_call");
    connective_ending(state, input, found.ending, found.consumed)
}

pub fn connective_tail_remains(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    connective_from(input, state)
        .is_some_and(|found| state.cursor + found.consumed != input.tokens.len())
}

fn found_relation(state: &ChainState, input: &ChainInput<'_>, accept: fn(FrameEnding) -> bool) -> bool {
    connective_from(input, state).is_some_and(|found| accept(found.ending))
}

pub fn connective_is_and(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    found_relation(state, input, |conn| ir::is_relation(conn, Rel::And))
}

pub fn connective_is_condition(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    found_relation(state, input, |conn| ir::is_relation(conn, Rel::Condition))
}

pub fn connective_is_sequence_or_and(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    found_relation(state, input, |conn| ir::is_relation(conn, Rel::Sequence) || ir::is_relation(conn, Rel::And))
}

pub fn connective_consumed_one(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    connective_from(input, state).is_some_and(|found| found.consumed == 1)
}

pub fn connective_reads_source_tense(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    connective_from(input, state).is_some_and(|found| found.tense == ConnectiveTense::Source)
}

pub fn connective_te_state_change_follow(
    input: &ChainInput<'_>,
) -> bool {
    !next_starts_with_auxiliary_verb(input) && !next_lists_a_property(input) && input.te_state_change_head()
}

pub fn connective_nde_surface(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    connective_from(input, state)
        .is_some_and(|found| nde_surface(input.tokens, state.cursor, found.consumed))
}

pub fn connective_hada_context(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> bool {
    input.ctx.before.object()
        && input.ctx.scope.written_line()
        && !input.ctx.next.main_clause_directive()
        && is_hada_compound_stem(&state.stem)
        && !input.next_first().is_some_and(|next| next.is(pos::VERB_NON_INDEPENDENT))
}
