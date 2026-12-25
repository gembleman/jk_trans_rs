use crate::ja_form::JaForm;
use super::*;
use crate::transfer::function_role::connective_run;
use crate::transfer::grammar::predicate_chain::te_aux::trailing_final_particles_only;
use crate::transfer::ir::{self, FrameEnding, Rel};
use crate::transfer::grammar::site::{ForceReason, reads_by_token_fallback};

const RETRY_CONNECTIVE_RULE: &str = "chain.retry_connective_absorbed";
const INTERJECTION_SA_DROP_RULE: &str = "chain.interjection_sa_drop";

#[derive(Clone, Copy)]
struct ConnectiveTail {
    relation: Rel,
    absorb_end: usize,
}

fn ends_with_relation(ending: FrameEnding, relation: Rel) -> bool {
    ir::is_relation(ending, relation)
        || ir::is_relation_final(ending, relation)
        || ir::closes_head_with(ending, relation)
}

pub(super) struct BunsetsuCall<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    ctx: &'a NeighborContext<'a>,
    spent: &'a NeighborContext<'a>,
    index: &'a mut usize,
    carry: SegmentCarry,
}

pub(super) struct RetryCall<'a> {
    tokens: &'a [Token],
    segment: &'a Bunsetsu,
    ctx: &'a NeighborContext<'a>,
    index: &'a mut usize,
    carry: SegmentCarry,
}

fn finishes_utterance(token: &Token) -> bool {
    [JaForm::Terminal, JaForm::Imperative, JaForm::Volitional]
        .into_iter()
        .any(|finite| token.form.is_plain(finite))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TailCutAcceptance {
    CleanOnly,
    DirtyAllowed,
    ComposedHead,
}

struct CutHead {
    carry: SegmentCarry,
    tail_start: usize,
}

struct CutReading {
    head: SegmentCarry,
    tail: SegmentCarry,
}

impl TransferPlanner<'_> {
    pub(super) fn dispatch_bunsetsu(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> SegmentCarry {
        debug_assert_eq!(*index, segment.span.start, "a phrase is dispatched only at its start");
        if reads_by_token_fallback(segment.kind) {
            self.record_attempt(
                census_kind_of(segment.kind),
                segment,
                segment.merged_from.is_some(),
            );
        }
        let spent = ctx.spent_by(segment.kind);
        let mut dispatch = BunsetsuCall {
            tokens,
            segment,
            ctx,
            spent: &spent,
            index: &mut *index,
            carry: SegmentCarry::NONE,
        };
        if self.bunsetsu_stage(&mut dispatch) {
            return dispatch.carry;
        }
        let carry = dispatch.carry;
        let rejections_before = self.state.retry_rejections;
        let mut call = RetryCall { tokens, segment, ctx: &spent, index, carry };
        if self.retry_stage(&mut call) {
            return call.carry;
        }
        self.note_retry_fallback(segment, rejections_before);
        self.fall_back_to_tokens(tokens, segment, call.index);
        call.carry
    }

    pub(super) fn bunsetsu_fixed_phrase(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        self.dispatch_fixed_phrase(call.tokens, call.segment, call.ctx, &mut *call.index)
    }

    pub(super) fn bunsetsu_nominal(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        self.dispatch_nominal(call.tokens, call.segment, call.ctx, &mut *call.index).settle(&mut call.carry)
    }

    pub(super) fn drop_interjection_sa(&mut self, sa: NormalizedSpan, index: &mut usize) {
        self.handle_gap_before(sa.start);
        *index = sa.end;
        let origin = PlanOrigin::Tokens(sa);
        self.push_node(origin, PlanNodeKind::StutterFiller, INTERJECTION_SA_DROP_RULE);
    }

    fn retry_merged_without_sa(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Option<SegmentCarry> {
        if self.retry.sa || ctx.suru_passive.is_some() {
            return None;
        }
        let sa_start = interjection_sa_start(tokens, segment)?;
        let variant = RetryVariant::SaFiller { cut: sa_start };
        let checkpoint = self.checkpoint(*index);
        let trimmed = trimmed_segment(segment, sa_start);
        let attempt = self.dispatch_flagged(RetryFlag::Sa, tokens, &trimmed, ctx, index);
        if checkpoint.no_new_fallback(self) && *index == sa_start {
            self.drop_interjection_sa(NormalizedSpan::new(sa_start, segment.span.end), index);
            self.note_retry_adopted(tokens, segment, variant);
            return Some(attempt);
        }
        self.reject_retry(checkpoint, index, variant, segment, Some(Unadopted::EndMismatch));
        None
    }

    pub(super) fn bunsetsu_predicate(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        self.dispatch_predicate(call.tokens, call.segment, call.ctx, &mut *call.index).settle(&mut call.carry)
    }

    pub(super) fn bunsetsu_adverbial(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        self.dispatch_adverbial(call.tokens, call.segment, call.spent, &mut *call.index).settle(&mut call.carry)
    }

    pub(super) fn bunsetsu_independent(&mut self, call: &mut BunsetsuCall<'_>) -> bool {
        self.dispatch_independent(call.tokens, call.segment, call.spent, &mut *call.index).settle(&mut call.carry)
    }

    pub(super) fn retry_lone_ja_nominal_stage(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        self.retry_lone_ja_nominal(tokens, segment, call.ctx, index).settle(&mut call.carry)
    }

    pub(super) fn retry_without_sa_filler(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        let index = &mut *call.index;
        if self.retry.sa {
            return false;
        }
        let Some(sa_start) = interjection_sa_start(tokens, segment) else {
            return false;
        };
        let variant = RetryVariant::SaFiller { cut: sa_start };
        let checkpoint = self.checkpoint(*index);
        self.undo_census_attempt(segment, census_kind_of(segment.kind));
        let trimmed = trimmed_segment(segment, sa_start);
        let attempt = self.dispatch_flagged(RetryFlag::Sa, tokens, &trimmed, call.ctx, index);
        if *index != sa_start {
            self.reject_retry(checkpoint, index, variant, segment, Some(Unadopted::EndMismatch));
            return false;
        }
        call.carry = call.carry.then(attempt);
        self.drop_interjection_sa(NormalizedSpan::new(sa_start, segment.span.end), index);
        self.note_retry_adopted(tokens, segment, variant);
        true
    }

    pub(super) fn retry_as_sentence_final(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let Some(attempt) = self.try_sentence_final(tokens, segment, ctx, &mut *call.index) else {
            return false;
        };
        call.carry = call.carry.then(attempt);
        true
    }

    pub(super) fn try_sentence_final(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Option<SegmentCarry> {
        if self.retry.final_
            || segment.kind != BunsetsuKind::Predicate
            || ctx.next.is_terminal_punct()
            || ctx.next.is_comma()
            || !final_retry_applies(self.line.origins(), tokens, segment, ctx.next.kind())
        {
            return None;
        }
        let checkpoint = self.checkpoint(*index);
        self.undo_census_attempt(segment, CENSUS_PREDICATE);
        let mut forced = ctx.clone();
        forced.next.site.forced_terminal(ForceReason::Contextual);
        let attempt = self.dispatch_flagged(RetryFlag::Final, tokens, segment, &forced, index);
        if checkpoint.no_new_fallback(self) {
            self.note_retry_adopted(tokens, segment, RetryVariant::SentenceFinal);
            return Some(attempt);
        }
        self.reject_retry(checkpoint, index, RetryVariant::SentenceFinal, segment, None);
        None
    }

    pub(super) fn retry_without_final_particle(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if self.retry.sa || self.retry.particle {
            return false;
        }
        let Some(drop_start) = trailing_final_particle_start(self.line, segment) else {
            return false;
        };
        let variant = RetryVariant::FinalParticle { cut: drop_start };
        let checkpoint = self.checkpoint(*index);
        self.undo_census_attempt(segment, census_kind_of(segment.kind));
        let trimmed = trimmed_segment(segment, drop_start);
        let attempt = self.dispatch_flagged(RetryFlag::Particle, tokens, &trimmed, ctx, index);
        if checkpoint.no_new_fallback(self) && *index == drop_start {
            let dropped = NormalizedSpan::new(drop_start, segment.span.end);
            self.keep_dropped_particle_shade(tokens, &dropped);
            self.handle_gap_before(drop_start);
            self.push_node(
                PlanOrigin::Tokens(dropped),
                PlanNodeKind::StutterFiller,
                "chain.final_particle_drop",
            );
            *index = segment.span.end;
            call.carry = call.carry.then(attempt);
            self.note_retry_adopted(tokens, segment, variant);
            return true;
        }
        self.reject_retry(checkpoint, index, variant, segment, None);
        false
    }

    fn keep_dropped_particle_shade(&mut self, tokens: &[Token], dropped: &NormalizedSpan) {
        let particles = &tokens[dropped.start..dropped.end];
        let run_before = grammar::mood_token_before(tokens, dropped.start);
        let Some(shade) = grammar::final_particle_shade(run_before, particles) else {
            return;
        };
        let last = self.state.nodes.last_mut().map(PlanNode::kind_mut);
        if let Some(PlanNodeKind::Predicate(chain)) = last
            && chain.inflection.final_mood() == Some(ir::FinalMood::Declarative)
        {
            chain.inflection.ending = chain.inflection.ending.with_final_shade(shade);
        }
    }

    pub(super) fn retry_te_split(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if self.te_split_depth >= 3 {
            return false;
        }
        let Some(pieces) = te_split_pieces(tokens, segment) else {
            return false;
        };
        let checkpoint = self.checkpoint(*index);
        self.te_split_depth += 1;
        let attempt = self.retry_merged(tokens, &pieces, ctx, ctx.suru_passive, index);
        self.te_split_depth -= 1;
        self.state.census.attempted = checkpoint.state.census.attempted;
        if checkpoint.no_new_fallback(self) {
            call.carry = call.carry.then(attempt);
            self.note_retry_adopted(tokens, segment, RetryVariant::TeSplit);
            return true;
        }
        self.reject_retry(checkpoint, index, RetryVariant::TeSplit, segment, None);
        false
    }

    pub(super) fn retry_vacant_slot_split(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let Some(attempt) = self.retry_across_vacant_slots(tokens, segment, ctx, &mut *call.index)
        else {
            return false;
        };
        call.carry = call.carry.then(attempt);
        true
    }

    pub(super) fn retry_merged_as_whole(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Option<SegmentCarry> {
        self.retry_merged_without_sa(tokens, segment, ctx, index)
            .or_else(|| self.try_sentence_final(tokens, segment, ctx, index))
            .or_else(|| self.retry_across_vacant_slots(tokens, segment, ctx, index))
    }

    pub(super) fn retry_original_pieces(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        originals: &[Bunsetsu],
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> SegmentCarry {
        let content_pieces = (!cuts_inflected_verb(tokens, segment.content.end))
            .then(|| bunsetsu::dict_content_pieces(segment, originals))
            .flatten();
        let Some(content_pieces) = content_pieces else {
            return self.retry_merged(tokens, originals, ctx, None, index);
        };
        let checkpoint = self.checkpoint(*index);
        let attempt = self.retry_merged(tokens, originals, ctx, None, index);
        let unread = self.fallback_tokens_since(&checkpoint);
        if unread == 0 {
            return attempt;
        }
        self.restore(checkpoint, index);
        let checkpoint = self.checkpoint(*index);
        let attempt = self.retry_merged(tokens, &content_pieces, ctx, None, index);
        if self.fallback_tokens_since(&checkpoint) < unread {
            self.note_retry_adopted(tokens, segment, RetryVariant::DictContent);
            return attempt;
        }
        self.reject_retry(checkpoint, index, RetryVariant::DictContent, segment, None);
        self.retry_merged(tokens, originals, ctx, None, index)
    }

    fn fallback_tokens_since(&self, checkpoint: &PlannerCheckpoint) -> usize {
        let added = &self.state.fallbacks[checkpoint.state.fallbacks.len()..];
        added.iter().map(|fallback| fallback.end - fallback.start).sum()
    }

    fn retry_across_vacant_slots(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        index: &mut usize,
    ) -> Option<SegmentCarry> {
        let origins = self.line.origins();
        if !self.retry.none() || !origins.cut_events_between(segment.span.start, segment.span.end) {
            return None;
        }
        let pieces =
            bunsetsu::segment_range_cut_at_events(self.line, self.dictionary, &segment.span)?;
        let attempted = self.state.census.attempted;
        self.release_interior_events(&segment.span);
        let attempt = self.retry_merged(tokens, &pieces, ctx, ctx.suru_passive, index);
        self.absorb_interior_events(&segment.span);
        self.state.census.attempted = attempted;
        self.note_retry_adopted(tokens, segment, RetryVariant::VacantSlotSplit);
        Some(attempt)
    }

    pub(super) fn retry_trailing_particle_run(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if !self.retry.none() || segment.kind != BunsetsuKind::Predicate {
            return false;
        }
        let tail_ctx = NeighborContext { suru_passive: None, ..ctx.clone() };
        for candidate in trailing_particle_run_starts(tokens, segment) {
            let drop_start = candidate.cut;
            let variant = RetryVariant::TrailingParticleRun { cut: drop_start };
            if let Some(refusal) = candidate.refusal {
                self.note_retry_blocked(variant, segment, refusal);
                continue;
            }
            let checkpoint = self.checkpoint(*index);
            self.undo_census_attempt(segment, CENSUS_PREDICATE);
            let trimmed = trimmed_segment(segment, drop_start);
            let connective = self.connective_tail(tokens, segment, ctx, drop_start);
            let (head, absorbed_end) =
                self.dispatch_retried_head(tokens, &trimmed, ctx, connective, index);
            let head_ended_at_cut = *index == drop_start;
            let adopted = checkpoint.no_new_fallback(self) && head_ended_at_cut;
            if adopted {
                let tail_start =
                    absorbed_end.map_or(drop_start, |end| self.absorb_run(drop_start, end, index));
                let tail = Bunsetsu {
                    span: NormalizedSpan::new(tail_start, segment.span.end),
                    content: NormalizedSpan::new(tail_start, segment.span.end),
                    function: NormalizedSpan::new(segment.span.end, segment.span.end),
                    kind: BunsetsuKind::Independent,
                    content_kind: BunsetsuKind::Independent,
                    rule_id: SegRule::OrphanFunction,
                    merged_from: None,
                    construction: None,
                    frame_match: None,
                    absorbs: None,
                    accepted: None,
                };
                let tail_from = self.state.nodes.len();
                let tail_carry = if tail_start < segment.span.end {
                    self.dispatch_bunsetsu(tokens, &tail, &tail_ctx, index)
                } else {
                    SegmentCarry::NONE
                };
                if !ends_with_connective(tokens, drop_start) || self.tail_read_cleanly(tail_from) {
                    call.carry = call.carry.then(head).then(tail_carry);
                    self.note_retry_adopted(tokens, segment, variant);
                    return true;
                }
            }
            let unadopted = if head_ended_at_cut {
                Unadopted::ConnectiveTailUnread
            } else {
                Unadopted::EndMismatch
            };
            self.reject_retry(checkpoint, index, variant, segment, Some(unadopted));
        }
        false
    }

    pub(super) fn retry_general_tail_cut(&mut self, call: &mut RetryCall<'_>) -> bool {
        self.tail_cut_stage(call, TailCutAcceptance::CleanOnly)
    }

    pub(super) fn retry_general_tail_cut_dirty(&mut self, call: &mut RetryCall<'_>) -> bool {
        self.tail_cut_stage(call, TailCutAcceptance::DirtyAllowed)
    }

    pub(super) fn retry_keeping_composed_head(&mut self, call: &mut RetryCall<'_>) -> bool {
        call.segment.kind == BunsetsuKind::Predicate
            && self.tail_cut_stage(call, TailCutAcceptance::ComposedHead)
    }

    fn tail_cut_stage(&mut self, call: &mut RetryCall<'_>, acceptance: TailCutAcceptance) -> bool {
        let (tokens, segment) = (call.tokens, call.segment);
        if !self.retry.none()
            || !matches!(
                segment.kind,
                BunsetsuKind::Nominal | BunsetsuKind::Predicate | BunsetsuKind::Adverbial
            )
        {
            return false;
        }
        let census_kind = census_kind_of(segment.kind);
        for candidate in general_tail_cut_starts(self.line, segment) {
            let cut = candidate.cut;
            let variant = RetryVariant::GeneralTailCut { cut };
            if let Some(refusal) = candidate.refusal {
                self.note_retry_blocked(variant, segment, refusal);
                continue;
            }
            if acceptance == TailCutAcceptance::ComposedHead && !finishes_utterance(&tokens[cut - 1]) {
                continue;
            }
            let checkpoint = self.checkpoint(*call.index);
            self.undo_census_attempt(segment, census_kind);
            match self.read_tail_cut(call, &checkpoint, cut, acceptance) {
                Ok(reading) => {
                    call.carry = call.carry.then(reading.head).then(reading.tail);
                    self.note_retry_adopted(tokens, segment, variant);
                    return true;
                }
                Err(unadopted) => {
                    self.reject_retry(checkpoint, &mut *call.index, variant, segment, unadopted);
                    if matches!(unadopted, Some(Unadopted::DirtyTailDeferred)) {
                        return false;
                    }
                }
            }
        }
        false
    }

    fn read_tail_cut(
        &mut self,
        call: &mut RetryCall<'_>,
        checkpoint: &PlannerCheckpoint,
        cut: usize,
        acceptance: TailCutAcceptance,
    ) -> Result<CutReading, Option<Unadopted>> {
        let head = self.read_cut_head(call, checkpoint, cut, acceptance)?;
        let Some(tail_segments) = self.cut_tail_segments(call.segment, head.tail_start) else {
            return Err(Some(Unadopted::TailUnsegmented));
        };
        let tail_from = self.state.nodes.len();
        let tail = if tail_segments.is_empty() {
            SegmentCarry::NONE
        } else {
            self.retry_merged(call.tokens, &tail_segments, call.ctx, None, &mut *call.index)
        };
        let clean = checkpoint.no_new_fallback(self) && self.tail_read_cleanly(tail_from);
        let connective = ends_with_connective(call.tokens, cut);
        if clean || (!connective && acceptance != TailCutAcceptance::CleanOnly) {
            Ok(CutReading { head: head.carry, tail })
        } else if connective {
            Err(Some(Unadopted::ConnectiveTailUnread))
        } else {
            Err(Some(Unadopted::DirtyTailDeferred))
        }
    }

    fn read_cut_head(
        &mut self,
        call: &mut RetryCall<'_>,
        checkpoint: &PlannerCheckpoint,
        cut: usize,
        acceptance: TailCutAcceptance,
    ) -> Result<CutHead, Option<Unadopted>> {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let trimmed = trimmed_segment(segment, cut);
        let connective = self.connective_tail(tokens, segment, ctx, cut);
        let mut head_ctx = ctx.clone();
        if acceptance == TailCutAcceptance::ComposedHead {
            head_ctx.next.site.forced_terminal(ForceReason::Contextual);
        }
        let (carry, absorbed_end) =
            self.dispatch_retried_head(tokens, &trimmed, &head_ctx, connective, &mut *call.index);
        let head_only = cut == segment.function.start;
        if let Some(unadopted) = self.front_unadopted(checkpoint, *call.index, cut, head_only) {
            return Err(Some(unadopted));
        }
        if !checkpoint.no_new_fallback(self) {
            return Err(None);
        }
        let tail_start = match absorbed_end {
            Some(end) => self.absorb_run(cut, end, &mut *call.index),
            None => cut,
        };
        Ok(CutHead { carry, tail_start })
    }

    fn cut_tail_segments(&self, segment: &Bunsetsu, tail_start: usize) -> Option<Vec<Bunsetsu>> {
        if tail_start < segment.span.end {
            bunsetsu::segment_range(self.line, self.dictionary, tail_start, segment.span.end)
        } else {
            Some(Vec::new())
        }
    }

    fn front_unadopted(
        &self,
        checkpoint: &PlannerCheckpoint,
        index: usize,
        cut: usize,
        head_only: bool,
    ) -> Option<Unadopted> {
        let nodes_before = checkpoint.state.nodes.len();
        if index != cut {
            return Some(Unadopted::EndMismatch);
        }
        if self.state.nodes.len() < nodes_before {
            return Some(Unadopted::FrontNodesConsumed);
        }
        let word_in_front = !head_only
            && self.state.nodes[nodes_before..].iter().any(|node| {
                node.tag() == NodeTag::Word && matches!(node.kind(), PlanNodeKind::Word { .. })
            });
        word_in_front.then_some(Unadopted::WordInFront)
    }

    pub(super) fn delegate_past_copula(&mut self, call: &mut RetryCall<'_>) -> bool {
        let (tokens, segment, ctx) = (call.tokens, call.segment, call.ctx);
        let index = &mut *call.index;
        if !matches!(segment.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial)
            || ctx.suru_passive.is_some()
        {
            return false;
        }
        let Some(chain) =
            grammar::nominal_chain::interpret_past_copula_delegate(tokens, segment, self.dictionary, ctx)
        else {
            return false;
        };
        let census_kind =
            if segment.kind == BunsetsuKind::Nominal { CENSUS_NOMINAL } else { CENSUS_ADVERBIAL };
        self.record_attempt(census_kind, segment, false);
        self.note_unknown_words(&chain, segment.span.start);
        self.emit_nominal(segment, index, chain);
        self.note_retry_adopted(tokens, segment, RetryVariant::PastCopula);
        true
    }

    fn connective_tail(
        &self,
        tokens: &[Token],
        segment: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        cut: usize,
    ) -> Option<ConnectiveTail> {
        let at_boundary = ctx.next.is_final_or_comma() || ctx.next.is_closing_bracket_only();
        let closes_with_relation =
            matches!(segment.kind, BunsetsuKind::Predicate | BunsetsuKind::Nominal);
        if !closes_with_relation || !at_boundary || cut == 0 {
            return None;
        }
        let tail = tokens.get(cut..segment.span.end)?;
        let run = connective_run(tail, &tokens[cut - 1], ctx.next.is_final())?;
        let after_run = &tokens[cut + run.length..segment.span.end];
        let run_closes_segment = after_run.is_empty() || trailing_final_particles_only(after_run);
        let joined = self.line.run_is_joined(cut..segment.span.end);
        (run_closes_segment && joined)
            .then_some(ConnectiveTail { relation: run.relation, absorb_end: segment.span.end })
    }

    fn dispatch_retried_head(
        &mut self,
        tokens: &[Token],
        trimmed: &Bunsetsu,
        ctx: &NeighborContext<'_>,
        connective: Option<ConnectiveTail>,
        index: &mut usize,
    ) -> (SegmentCarry, Option<usize>) {
        if let Some(found) = connective {
            let probe = self.checkpoint(*index);
            let head_from = self.state.nodes.len();
            let carry = self.dispatch_flagged_related(
                RetryFlag::Tail,
                tokens,
                trimmed,
                ctx,
                Some(found.relation),
                index,
            );
            let closed = probe.no_new_fallback(self)
                && *index == trimmed.span.end
                && self.head_closed_with(head_from, found.relation);
            if closed {
                return (carry, Some(found.absorb_end));
            }
            self.restore(probe, index);
        }
        (self.dispatch_flagged(RetryFlag::Tail, tokens, trimmed, ctx, index), None)
    }

    fn head_closed_with(&self, from: usize, relation: Rel) -> bool {
        let heads = &self.state.nodes[from.min(self.state.nodes.len())..];
        let closing = heads.iter().rev().find_map(|node| match node.kind() {
            PlanNodeKind::Predicate(chain) => Some(
                node.tag() != NodeTag::Unknown
                    && chain.unknown.is_empty()
                    && ends_with_relation(chain.inflection.ending, relation),
            ),
            PlanNodeKind::Nominal(chain) => Some(
                node.tag() != NodeTag::Unknown
                    && chain.tail.inflection().is_some_and(|inflection| {
                        ends_with_relation(inflection.ending, relation)
                    }),
            ),
            _ => None,
        });
        self.tail_read_cleanly(from) && closing == Some(true)
    }

    fn absorb_run(&mut self, start: usize, end: usize, index: &mut usize) -> usize {
        self.handle_gap_before(start);
        self.push_node(
            PlanOrigin::Tokens(NormalizedSpan::new(start, end)),
            PlanNodeKind::StutterFiller,
            RETRY_CONNECTIVE_RULE,
        );
        *index = end;
        end
    }

    fn fall_back_to_tokens(&mut self, tokens: &[Token], segment: &Bunsetsu, index: &mut usize) {
        self.state.fallback_count += 1;
        self.record_fallback(tokens, segment);
        let recording = self.options.census || self.options.trace;
        let token_fallback_is_normal = reads_by_token_fallback(segment.kind);
        let nodes_before = self.state.nodes.len();
        if recording && !token_fallback_is_normal {
            let reason = self.recorded_reason(segment);
            self.record_failure(tokens, segment, reason);
        }
        self.consume_through(tokens, &segment.span, index);
        if recording && token_fallback_is_normal {
            let fallback_nodes = self.state.nodes.get(nodes_before..).unwrap_or_default();
            let surfaces: Vec<String> = fallback_nodes
                .iter()
                .filter_map(PlanNode::unknown_word_text)
                .map(str::to_owned)
                .collect();
            if !surfaces.is_empty() {
                self.record_failure(tokens, segment, FailReason::Unread { surfaces });
            }
        }
    }
}

fn cuts_inflected_verb(tokens: &[Token], cut: usize) -> bool {
    cut > 0
        && tokens[cut - 1].is(pos::VERB)
        && tokens.get(cut).is_some_and(|next| next.is(pos::AUX_VERB) && !next.is_da_or_desu_aux())
}
