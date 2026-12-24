use super::*;
use crate::transfer::pattern_trace::{self, Outcome, Phase, Record};

const PLANNER_RETRY_EVENT: &str = "planner_retry";
const MERGED_RETRY_EVENT: &str = "merged_retry";
const MERGED_PIECES_EVENT: &str = "merged_pieces";
const MERGED_PIECE_EVENT: &str = "merged_piece";
const CHECKPOINT_RESTORE_EVENT: &str = "checkpoint_restore";

#[derive(Clone)]
pub(in crate::transfer) struct LoggedFailure {
    pub(super) span: (usize, usize),
    pub(super) reason: FailReason,
}

#[derive(Clone, Copy)]
pub(in crate::transfer) enum RetryVariant {
    SaFiller { cut: usize },
    SentenceFinal,
    FinalParticle { cut: usize },
    TeSplit,
    VacantSlotSplit,
    TrailingParticleRun { cut: usize },
    GeneralTailCut { cut: usize },
    LoneJa,
    PastCopula,
    DictContent,
}

impl RetryVariant {
    fn cut(self) -> Option<usize> {
        match self {
            Self::SaFiller { cut }
            | Self::FinalParticle { cut }
            | Self::TrailingParticleRun { cut }
            | Self::GeneralTailCut { cut } => Some(cut),
            Self::SentenceFinal
            | Self::TeSplit
            | Self::VacantSlotSplit
            | Self::LoneJa
            | Self::PastCopula
            | Self::DictContent => None,
        }
    }
}

impl std::fmt::Display for RetryVariant {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SaFiller { cut } => write!(formatter, "sa_filler@{cut}"),
            Self::SentenceFinal => formatter.write_str("final"),
            Self::FinalParticle { cut } => write!(formatter, "particle@{cut}"),
            Self::TeSplit => formatter.write_str("te_split"),
            Self::VacantSlotSplit => formatter.write_str("vacant_slot_split"),
            Self::TrailingParticleRun { cut } => write!(formatter, "particle_run@{cut}"),
            Self::GeneralTailCut { cut } => write!(formatter, "tail_cut@{cut}"),
            Self::LoneJa => formatter.write_str("lone_ja"),
            Self::PastCopula => formatter.write_str("past_copula"),
            Self::DictContent => formatter.write_str("dict_content"),
        }
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum RejectionCause {
    NewFallback,
    NotAdopted,
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub(super) enum MergedRetryPath {
    Nominal,
    Predicate,
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub(super) enum MergedRetryStep {
    Enter,
    WholeAdopted,
    OriginalPieces,
    FollowPieces,
}

impl MergedRetryStep {
    fn outcome(self) -> Option<Outcome> {
        matches!(self, Self::WholeAdopted).then_some(Outcome::Adopted)
    }
}

pub(super) fn trace_merged_retry(path: MergedRetryPath, step: MergedRetryStep, segment: &Bunsetsu) {
    pattern_trace::record(|record| {
        record
            .phase(Phase::Retry)
            .event(MERGED_RETRY_EVENT)
            .text("path", path.into())
            .text("step", step.into())
            .interval("g", segment.span.start, segment.span.end)
            .text("rule", segment.rule_id.into())
            .text("kind", &format!("{:?}", segment.kind));
        if let Some(outcome) = step.outcome() {
            record.result(outcome);
        }
    });
}

pub(super) fn trace_merged_pieces(originals: &[Bunsetsu]) {
    pattern_trace::record(|record| {
        record
            .phase(Phase::Retry)
            .event(MERGED_PIECES_EVENT)
            .number("count", originals.len())
            .intervals("pieces", originals.iter().map(|piece| (piece.span.start, piece.span.end)));
    });
}

pub(super) fn trace_merged_piece(piece: &Bunsetsu, fell_back: bool) {
    pattern_trace::record(|record| {
        record
            .phase(Phase::Retry)
            .event(MERGED_PIECE_EVENT)
            .interval("g", piece.span.start, piece.span.end)
            .text("rule", piece.rule_id.into())
            .text("kind", &format!("{:?}", piece.kind))
            .result(if fell_back { Outcome::Fallback } else { Outcome::Confirmed });
    });
}

fn describe_retry_site(record: &mut Record, variant: RetryVariant, segment: &Bunsetsu) {
    record
        .display("variant", variant)
        .interval("g", segment.span.start, segment.span.end)
        .text("rule", segment.rule_id.into())
        .text("kind", &format!("{:?}", segment.kind));
    if let Some(cut) = variant.cut() {
        record.number("cut", cut);
    }
}

fn rest_token<'a>(
    tokens: &'a [Token],
    segment: &Bunsetsu,
    variant: RetryVariant,
) -> Option<&'a Token> {
    let cut = variant.cut().filter(|&cut| cut < segment.span.end)?;
    tokens.get(cut)
}

#[derive(Clone, Copy)]
pub(in crate::transfer) enum Unadopted {
    EndMismatch,
    FrontNodesConsumed,
    WordInFront,
    TailUnsegmented,
    ConnectiveTailUnread,
    DirtyTailDeferred,
    NotHandled,
}

impl std::fmt::Display for Unadopted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::EndMismatch => "end_mismatch",
            Self::FrontNodesConsumed => "front_nodes_consumed",
            Self::WordInFront => "word_in_front",
            Self::TailUnsegmented => "tail_unsegmented",
            Self::ConnectiveTailUnread => "connective_tail_unread",
            Self::DirtyTailDeferred => "dirty_tail_deferred",
            Self::NotHandled => "not_handled",
        })
    }
}

impl TransferPlanner<'_> {
    pub(super) fn reject_retry(
        &mut self,
        checkpoint: PlannerCheckpoint,
        index: &mut usize,
        variant: RetryVariant,
        segment: &Bunsetsu,
        unadopted: Option<Unadopted>,
    ) {
        self.trace_retry_rejected(&checkpoint, variant, segment, unadopted);
        let line = self
            .options
            .trace
            .then(|| self.rejected_retry_line(&checkpoint, variant, segment, unadopted));
        self.restore_state(checkpoint, index);
        if let Some(line) = line {
            self.state.chain_trace_lines.push(line);
        }
        if self.options.trace || pattern_trace::enabled() {
            self.state.retry_rejections += 1;
        }
    }

    pub(super) fn restore(&mut self, checkpoint: PlannerCheckpoint, index: &mut usize) {
        self.trace_checkpoint_restored(&checkpoint);
        self.restore_state(checkpoint, index);
    }

    pub(super) fn note_retry_adopted(
        &mut self,
        tokens: &[Token],
        segment: &Bunsetsu,
        variant: RetryVariant,
    ) {
        pattern_trace::record(|record| {
            record.phase(Phase::Retry).event(PLANNER_RETRY_EVENT);
            describe_retry_site(record, variant, segment);
            record.result(Outcome::Adopted).number("nodes_after", self.state.nodes.len());
            if let Some(token) = rest_token(tokens, segment, variant) {
                let major = token.pos.split('-').next().unwrap_or("");
                record.text("rest", &format!("{}/{major}", token.surface));
            }
        });
        if !self.options.trace {
            return;
        }
        let mut line = format!(
            "{RETRY_LINE_PREFIX}{variant} {}..{} adopted",
            segment.span.start, segment.span.end
        );
        if let Some(token) = rest_token(tokens, segment, variant) {
            let major = token.pos.split('-').next().unwrap_or("");
            line.push_str(&format!(" rest={}/{major}", token.surface));
        }
        self.state.chain_trace_lines.push(line);
    }

    pub(super) fn note_retry_blocked(
        &mut self,
        variant: RetryVariant,
        segment: &Bunsetsu,
        refusal: CutRefusal,
    ) {
        pattern_trace::record(|record| {
            record.phase(Phase::Retry).event(PLANNER_RETRY_EVENT);
            describe_retry_site(record, variant, segment);
            record.result(Outcome::Blocked).reason(&refusal.to_string());
        });
        if !self.options.trace {
            return;
        }
        self.state.chain_trace_lines.push(format!(
            "{RETRY_LINE_PREFIX}{variant} {}..{} blocked {refusal}",
            segment.span.start, segment.span.end
        ));
    }

    pub(super) fn note_retry_fallback(&mut self, segment: &Bunsetsu, rejections_before: usize) {
        if segment.kind == BunsetsuKind::Symbol {
            return;
        }
        let tried = self.state.retry_rejections - rejections_before;
        pattern_trace::record(|record| {
            record
                .phase(Phase::Retry)
                .event(PLANNER_RETRY_EVENT)
                .text("variant", "fallback")
                .interval("g", segment.span.start, segment.span.end)
                .text("rule", segment.rule_id.into())
                .text("kind", &format!("{:?}", segment.kind))
                .result(Outcome::Fallback)
                .number("tried", tried);
        });
        if !self.options.trace {
            return;
        }
        self.state.chain_trace_lines.push(format!(
            "{RETRY_LINE_PREFIX}fallback {}..{} tried={tried}",
            segment.span.start, segment.span.end
        ));
    }

    fn trace_retry_rejected(
        &self,
        checkpoint: &PlannerCheckpoint,
        variant: RetryVariant,
        segment: &Bunsetsu,
        unadopted: Option<Unadopted>,
    ) {
        pattern_trace::record(|record| {
            let cause = self.rejection_cause(checkpoint);
            record.phase(Phase::Retry).event(PLANNER_RETRY_EVENT);
            describe_retry_site(record, variant, segment);
            record
                .result(Outcome::Rejected)
                .reason(cause.into())
                .number("nodes_before", checkpoint.state.nodes.len())
                .number("nodes_after", self.state.nodes.len());
            match cause {
                RejectionCause::NewFallback => self.describe_first_new_fallback(record, checkpoint),
                RejectionCause::NotAdopted => {
                    match unadopted {
                        Some(unadopted) => record.display("unadopted", unadopted),
                        None => record.unavailable("unadopted"),
                    };
                }
            }
        });
    }

    fn trace_checkpoint_restored(&self, checkpoint: &PlannerCheckpoint) {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Retry)
                .event(CHECKPOINT_RESTORE_EVENT)
                .result(Outcome::Reverted)
                .number("nodes_before", checkpoint.state.nodes.len())
                .number("nodes_after", self.state.nodes.len());
        });
    }

    fn describe_first_new_fallback(&self, record: &mut Record, checkpoint: &PlannerCheckpoint) {
        if let Some(fallback) = self.state.fallbacks.get(checkpoint.state.fallbacks.len()) {
            record.interval("fallback", fallback.start, fallback.end);
            match fallback.failure {
                Some(failure) => record.text("failure", failure.into()),
                None => record.unavailable("failure"),
            };
        }
        if let Some(logged) = self.failure_of_first_new_fallback(checkpoint) {
            record.text("fail", <&str>::from(&logged.reason));
            let detail = logged.reason.detail();
            if !detail.is_empty() {
                record.text("detail", &detail);
            }
        }
    }

    fn rejection_cause(&self, checkpoint: &PlannerCheckpoint) -> RejectionCause {
        if checkpoint.no_new_fallback(self) {
            RejectionCause::NotAdopted
        } else {
            RejectionCause::NewFallback
        }
    }

    fn rejected_retry_line(
        &self,
        checkpoint: &PlannerCheckpoint,
        variant: RetryVariant,
        segment: &Bunsetsu,
        unadopted: Option<Unadopted>,
    ) -> String {
        let cause = self.rejection_cause(checkpoint);
        let mut line = format!(
            "{RETRY_LINE_PREFIX}{variant} {}..{} rejected {}",
            segment.span.start,
            segment.span.end,
            <&str>::from(cause)
        );
        if matches!(cause, RejectionCause::NewFallback) {
            let reason = self
                .failure_of_first_new_fallback(checkpoint)
                .map_or(FailReason::Other, |logged| logged.reason.clone());
            line.push(' ');
            line.push_str(<&str>::from(&reason));
            let detail = reason.detail();
            if !detail.is_empty() {
                line.push(' ');
                line.push_str(&detail);
            }
        } else if let Some(unadopted) = unadopted {
            line.push_str(&format!(" {unadopted}"));
        }
        line
    }

    fn failure_of_first_new_fallback(
        &self,
        checkpoint: &PlannerCheckpoint,
    ) -> Option<&LoggedFailure> {
        let fallback = self.state.fallbacks.get(checkpoint.state.fallbacks.len())?;
        let span = (fallback.start, fallback.end);
        let since = self.state.fail_log.get(checkpoint.state.fail_log.len()..)?;
        since.iter().find(|logged| logged.span == span)
    }
}
