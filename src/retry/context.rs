use crate::adopt_policy::{
    AdoptDumpRow, AdoptReason, TokenKey, fork_retry_reason, rank_retry_reason, split_retry_reason,
};
use crate::transfer::GrammarTokens;
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::pattern_trace;
use crate::{AdoptDumpReport, LedgerSummary, Options, RuleEvent, Translation};
use crate::{analysis, rank_fork};

use std::cell::RefCell;

use super::Residue;

pub(super) struct BestBuild {
    pub(super) rewrites: analysis::RetryRewrites,
    pub(super) document: NormalizedDocument,
    pub(super) tokens: GrammarTokens,
}

pub(super) struct RejectedCandidate {
    document: NormalizedDocument,
    late_tails: bool,
    residue: Residue,
    remaining_japanese: usize,
}

pub(super) struct RetryContext<'a> {
    pub(super) document: &'a NormalizedDocument,
    pub(super) tokens: &'a GrammarTokens,
    pub(super) analysis_events: &'a [RuleEvent],
    pub(super) best_ledger: Option<LedgerSummary>,
    pub(super) best_rewrites: Option<analysis::RetryRewrites>,
    pub(super) best_ops: Option<String>,
    pub(super) best_late_tails: bool,
    pub(super) best_build: Option<BestBuild>,
    pub(super) dump_rows: Option<Vec<AdoptDumpRow>>,
    pub(super) adopted: Vec<String>,
    pub(super) late_tails_adopted: bool,
    pub(super) base_path_cost: RefCell<Option<(analysis::RetryRewrites, Option<i64>)>>,
    pub(super) rejected: Vec<RejectedCandidate>,
}

impl<'a> RetryContext<'a> {
    pub(super) fn new(
        document: &'a NormalizedDocument,
        tokens: &'a GrammarTokens,
        analysis_events: &'a [RuleEvent],
        late_tails: bool,
    ) -> Self {
        Self {
            document,
            tokens,
            analysis_events,
            best_ledger: None,
            best_rewrites: None,
            best_ops: None,
            best_late_tails: late_tails,
            best_build: None,
            dump_rows: None,
            adopted: Vec::new(),
            late_tails_adopted: false,
            base_path_cost: RefCell::new(None),
            rejected: Vec::new(),
        }
    }

    pub(super) fn translates_like_best(
        &self,
        document: &NormalizedDocument,
        late_tails: bool,
    ) -> bool {
        self.best_late_tails == late_tails
            && self.best_pair().is_some_and(|(best, _)| best == document)
    }

    pub(super) fn repeats_rejection(
        &self,
        document: &NormalizedDocument,
        late_tails: bool,
        residue: Residue,
        best_remaining_japanese: usize,
    ) -> bool {
        self.rejected.iter().any(|rejected| {
            rejected.late_tails == late_tails
                && rejected.residue == residue
                && rejected.remaining_japanese >= best_remaining_japanese
                && rejected.document == *document
        })
    }

    pub(super) fn remember_rejection(
        &mut self,
        document: &NormalizedDocument,
        late_tails: bool,
        residue: Residue,
        remaining_japanese: usize,
    ) {
        self.rejected.push(RejectedCandidate {
            document: document.clone(),
            late_tails,
            residue,
            remaining_japanese,
        });
    }

    pub(super) fn best_pair(&self) -> Option<(&NormalizedDocument, &GrammarTokens)> {
        match self.best_rewrites {
            None => Some((self.document, self.tokens)),
            Some(rewrites) => self
                .best_build
                .as_ref()
                .filter(|build| build.rewrites == rewrites)
                .map(|build| (&build.document, &build.tokens)),
        }
    }

    pub(super) fn rank_adopted(&self) -> bool {
        self.best_rewrites.is_some_and(|rewrites| rewrites.rank > 1)
    }

    pub(super) fn promote_build(
        &mut self,
        rewrites: analysis::RetryRewrites,
        rebuilt: RebuiltDocument,
    ) {
        if self.best_rewrites == Some(rewrites) && !crate::transfer::rule_log::enabled() {
            self.best_build = Some(BestBuild {
                rewrites,
                document: rebuilt.document,
                tokens: rebuilt.tokens,
            });
        }
    }

    pub(super) fn recording_dump(mut self, enabled: bool) -> Self {
        self.dump_rows = enabled.then(Vec::new);
        self
    }

    pub(super) fn dump_report(&mut self, first_text: Option<String>) -> Option<AdoptDumpReport> {
        let rows = self.dump_rows.take()?;
        Some(AdoptDumpReport { rows, first_text: first_text.unwrap_or_default() })
    }

    pub(super) fn revert_adoption(&mut self, adoptions_kept: usize) {
        let reverted = self.adopted.iter().skip(adoptions_kept).map(String::as_str);
        pattern_trace::revert_adoptions(adoptions_kept, reverted);
        self.adopted.truncate(adoptions_kept);
        if let Some(row) = self.dump_rows.as_mut().and_then(|rows| rows.last_mut()) {
            row.adopted = false;
        }
    }
}

#[derive(Default)]
pub(super) struct GateCache {
    pub(super) ledgers: Option<(LedgerSummary, LedgerSummary)>,
    pub(super) candidate_ops: Option<String>,
}

pub(super) struct AdoptCase<'a> {
    pub(super) pass: &'a RetryPass<'a>,
    pub(super) document: &'a NormalizedDocument,
    pub(super) tokens: &'a GrammarTokens,
    pub(super) first: &'a Translation,
    pub(super) second: &'a Translation,
}

#[derive(Clone, Copy)]
pub(super) enum RetryKind {
    Rewrite { residue: Residue, lisp_pass: bool },
    Rank { late_tails: bool },
    Split { late_tails: bool },
    Fork { late_tails: bool, row: usize },
    LateTails,
}

pub(super) struct RetryPass<'a> {
    pub(super) kind: RetryKind,
    pub(super) rewrites: analysis::RetryRewrites,
    pub(super) line: &'a str,
    pub(super) anchor: &'a [TokenKey],
    pub(super) path_cost: Option<i64>,
}

impl<'a> RetryPass<'a> {
    pub(super) fn rewriting(
        kind: RetryKind,
        rewrites: analysis::RetryRewrites,
        line: &'a str,
    ) -> Self {
        Self { kind, rewrites, line, anchor: &[], path_cost: None }
    }

    pub(super) fn label(&self) -> String {
        match self.kind {
            RetryKind::Rewrite { .. }
            | RetryKind::Rank { .. }
            | RetryKind::Split { .. }
            | RetryKind::Fork { .. } => self.rewrites.label(),
            RetryKind::LateTails => "late_tails".to_owned(),
        }
    }

    pub(super) fn kind_label(&self) -> String {
        match self.kind {
            RetryKind::Rewrite { .. } => format!("rewrite:{}", self.label()),
            RetryKind::Rank { .. } => format!("rank:{}", self.label()),
            RetryKind::Split { .. } => format!("split:{}", self.label()),
            RetryKind::Fork { row, .. } =>
                format!("fork:{}:{}", rank_fork::fork_row(row).id, self.label()),
            RetryKind::LateTails => self.label(),
        }
    }

    pub(super) fn translate_options(&self, base: Options) -> Options {
        match self.kind {
            RetryKind::Rewrite { .. } => base,
            RetryKind::Rank { late_tails }
            | RetryKind::Split { late_tails }
            | RetryKind::Fork { late_tails, .. } => {
                Options { late_tails, ..base }
            }
            RetryKind::LateTails => Options { late_tails: true, ..base },
        }
    }

    pub(super) fn changes_literal_n(&self, text: &str) -> bool {
        match self.kind {
            RetryKind::Rewrite { .. }
            | RetryKind::Rank { .. }
            | RetryKind::Split { .. }
            | RetryKind::Fork { .. } => {
                self.rewrites.literal_n
                    && text.matches('n').count() != self.line.matches('n').count()
            }
            RetryKind::LateTails => false,
        }
    }

    pub(super) fn nai_elongation(&self) -> bool {
        match self.kind {
            RetryKind::Rewrite { .. }
            | RetryKind::Rank { .. }
            | RetryKind::Split { .. }
            | RetryKind::Fork { .. } => {
                self.rewrites.small_vowel && analysis::has_nai_elongation(self.line)
            }
            RetryKind::LateTails => false,
        }
    }

    pub(super) fn remembered_rewrites(&self) -> Option<analysis::RetryRewrites> {
        match self.kind {
            RetryKind::Rewrite { .. }
            | RetryKind::Rank { .. }
            | RetryKind::Split { .. }
            | RetryKind::Fork { .. } => Some(self.rewrites),
            RetryKind::LateTails => None,
        }
    }

    pub(super) fn gates_meaning(&self) -> bool {
        self.rewrites.long_vowel_plan != 0 || self.is_rank()
    }

    pub(super) fn residue(&self) -> Residue {
        match self.kind {
            RetryKind::Rewrite { residue, .. } => residue,
            RetryKind::Rank { .. }
            | RetryKind::Split { .. }
            | RetryKind::Fork { .. }
            | RetryKind::LateTails => Residue::Plain,
        }
    }

    pub(super) fn is_fixed_document(&self) -> bool {
        matches!(self.kind, RetryKind::Rewrite { .. } | RetryKind::LateTails)
    }

    pub(super) fn is_rank(&self) -> bool {
        matches!(self.kind, RetryKind::Rank { .. } | RetryKind::Split { .. } | RetryKind::Fork { .. })
    }

    pub(super) fn declares_negation(&self) -> bool {
        match self.kind {
            RetryKind::Fork { row, .. } => rank_fork::fork_row(row).negates(),
            RetryKind::Rewrite { lisp_pass, .. } => lisp_pass,
            RetryKind::Rank { .. } | RetryKind::Split { .. } | RetryKind::LateTails => false,
        }
    }

    pub(super) fn rank_reason(
        &self,
        first: &Translation,
        second: &Translation,
        candidate: &[TokenKey],
    ) -> AdoptReason {
        match self.kind {
            RetryKind::Fork { .. } => fork_retry_reason(first, second, self.anchor, candidate),
            RetryKind::Split { .. } => split_retry_reason(first, second, self.anchor, candidate),
            _ => rank_retry_reason(first, second, self.anchor, candidate),
        }
    }

    pub(super) fn exempt_ops(&self) -> &'static [&'static str] {
        match self.kind {
            RetryKind::Fork { row, .. } => rank_fork::fork_row(row).exempt_ops(),
            _ => &[],
        }
    }
}

pub(super) enum PreparedEvents {
    Fresh(Vec<RuleEvent>),
    CountedInFirst(Vec<RuleEvent>),
}

impl From<Vec<RuleEvent>> for PreparedEvents {
    fn from(events: Vec<RuleEvent>) -> Self {
        Self::Fresh(events)
    }
}

pub(super) struct RebuiltDocument {
    pub(super) document: NormalizedDocument,
    pub(super) tokens: GrammarTokens,
    pub(super) rule_events: Vec<RuleEvent>,
    pub(super) path_cost: Option<i64>,
}
