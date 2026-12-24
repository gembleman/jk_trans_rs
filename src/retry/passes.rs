use crate::adopt_policy::{TokenKey, rank_keys_can_adopt};
use crate::mecab::CostedDocument;
use crate::rank_fork::ForkHit;
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::{GrammarTokens, NodeStatus, grammar_tokens};
use crate::{RuleEvent, Translation, Translator, analysis, rank_fork, transfer};

use std::ops::Range;

use super::context::{
    BestBuild, PreparedEvents, RebuiltDocument, RetryContext, RetryKind, RetryPass,
};
use super::{Residue, remaining_japanese, shown_japanese};

pub(super) const RANK_RETRY_LIMIT: usize = 7;
const UNREAD_REACH: usize = 2;

impl Translator {
    pub(crate) fn run_retries(
        &self,
        line: &str,
        first: Translation,
        document: &NormalizedDocument,
        tokens: &GrammarTokens,
        analysis_events: &[RuleEvent],
    ) -> Translation {
        let first_text = self.options.adopt_dump.then(|| first.clone().with_cover().text);
        let mut context =
            RetryContext::new(document, tokens, analysis_events, self.options.late_tails)
                .recording_dump(self.options.adopt_dump);
        let mut result = self.retry_rewrites(line, first, &mut context);
        result.adopt_dump = context.dump_report(first_text);
        result
    }

    fn retry_rewrites(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        self.retry_uncovered(line, first, context).with_cover()
    }

    fn retry_uncovered(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        if remaining_japanese(&first) == 0 {
            let best = if first.reading.kana_guess_weight() == 0 {
                first
            } else {
                self.retry_kana_spellings(line, analysis::retry_candidates(line), first, context)
            };
            let best = self.retry_forks(line, best, context);
            return self.retry_split(line, best, context);
        }
        let candidates = analysis::retry_candidates(line);
        let kana_spelling_candidates = candidates;
        let candidates = analysis::RetryRewrites {
            elongation: false,
            elongation_full: false,
            lisp_map: false,
            lisp_map_sa: false,
            ..candidates
        };
        let with_okuri_wanted = candidates.kata_okuri;
        let with_stutter_wanted =
            candidates.stutter && analysis::has_stutter_words(&self.dictionary, line);
        let with_stutter = analysis::RetryRewrites {
            stutter: true,
            small_vowel: candidates.small_vowel,
            ..Default::default()
        };
        let plain = analysis::RetryRewrites {
            particle_elong: false,
            punct_shift: false,
            dialect: false,
            dialect_wide: false,
            kata_okuri: false,
            stutter: false,
            ..candidates
        };
        let with_okuri = analysis::RetryRewrites { kata_okuri: true, ..Default::default() };
        let with_dialect = analysis::RetryRewrites {
            punct_shift: false,
            dialect_wide: false,
            kata_okuri: false,
            stutter: false,
            ..candidates
        };
        let with_dialect_wide_wanted = candidates.dialect_wide;
        let with_dialect_wide = analysis::RetryRewrites {
            dialect: true,
            dialect_wide: true,
            ..with_dialect
        };
        let with_elong_wanted = candidates.particle_elong;
        let with_elong = analysis::RetryRewrites { particle_elong: true, ..Default::default() };
        let candidates = analysis::RetryRewrites {
            dialect_wide: false,
            kata_okuri: false,
            stutter: false,
            particle_elong: false,
            ..candidates
        };
        let mut best = first;
        if plain.any() {
            best = self.retry_once(line, plain, best, context);
        }
        if with_okuri_wanted && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, with_okuri, best, context);
        }
        if with_stutter_wanted && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, with_stutter, best, context);
        }
        if candidates.dialect && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, with_dialect, best, context);
        }
        if with_dialect_wide_wanted && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, with_dialect_wide, best, context);
        }
        if candidates.punct_shift && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, candidates, best, context);
        }
        if with_elong_wanted && remaining_japanese(&best) > 0 {
            best = self.retry_once(line, with_elong, best, context);
        }
        if remaining_japanese(&best) > 0 {
            best = self.retry_late_tails(best, context);
        }
        if remaining_japanese(&best) > 0 {
            best = self.retry_long_vowel(line, best, context);
        }
        best = self.retry_kana_spellings(line, kana_spelling_candidates, best, context);
        let best = self.retry_forks_then_ranked(line, best, context);
        self.retry_split(line, best, context)
    }

    fn retry_kana_spellings(
        &self,
        line: &str,
        candidates: analysis::RetryRewrites,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let mut best = first;
        if candidates.elongation && Residue::WithKanaGuess.of(&best) > 0 {
            best = self.retry_elongation(line, candidates.elongation_full, best, context);
        }
        let lisp_wanted = candidates.lisp_map || candidates.lisp_map_sa;
        if lisp_wanted && Residue::WithKanaGuess.of(&best) > 0 {
            best = self.retry_lisp_map(line, best, context);
        }
        best
    }

    fn retry_elongation(
        &self,
        line: &str,
        full_wanted: bool,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let delete = analysis::RetryRewrites { elongation: true, ..Default::default() };
        let full = analysis::RetryRewrites { elongation_full: true, ..delete };
        let mut best = first;
        for rewrites in full_wanted.then_some(full).into_iter().chain(std::iter::once(delete)) {
            let adoptions_before = context.adopted.len();
            best = self.retry_once_weighing(
                line,
                rewrites,
                RetryKind::Rewrite { residue: Residue::WithKanaGuess, lisp_pass: false },
                best,
                context,
            );
            if context.adopted.len() > adoptions_before {
                break;
            }
        }
        best
    }

    fn retry_lisp_map(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let Some(plans) = self.lisp_plans(line, &first, context) else {
            return first;
        };
        let base = context.best_rewrites.unwrap_or_default();
        let mut best = first;
        for plan in plans {
            let adoptions_before = context.adopted.len();
            best = self.retry_once_weighing(
                line,
                base.with_lisp_plan(plan),
                RetryKind::Rewrite { residue: Residue::WithKanaGuess, lisp_pass: true },
                best,
                context,
            );
            if context.adopted.len() > adoptions_before {
                break;
            }
        }
        best
    }

    fn lisp_plans(
        &self,
        line: &str,
        best: &Translation,
        context: &mut RetryContext,
    ) -> Option<Vec<analysis::LispPlan>> {
        let failed: Vec<(usize, usize)> = best
            .node_states
            .iter()
            .filter(|node| matches!(node.status, NodeStatus::Unread(_) | NodeStatus::Covered(_)))
            .map(|node| node.source)
            .collect();
        if failed.is_empty() {
            return None;
        }
        self.ensure_best_build(line, context);
        let plans = match context.best_pair() {
            Some((document, _)) => analysis::lisp_retry_plans(&document.source, &failed),
            None => {
                let rebuilt = self.rebuild_document(line, context.best_rewrites?)?;
                analysis::lisp_retry_plans(&rebuilt.document.source, &failed)
            }
        };
        (!plans.is_empty()).then_some(plans)
    }

    fn retry_long_vowel(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let Ok(runs) = analysis::retry_long_vowel_modes(
            &self.analyzer,
            &self.dictionary,
            line,
            context.best_rewrites.unwrap_or_default(),
        ) else {
            return first;
        };
        let mut best = first;
        let mut plan = 0u64;
        context.best_ops = None;
        let mut best_document = self.best_document(line, context);
        let lazy = self.grammar_can_wait(context);
        for (run, choices) in runs.into_iter().enumerate() {
            for mode in choices.modes {
                let candidate = analysis::plan_with_mode(plan, run, mode);
                let base = context.best_rewrites.unwrap_or_default();
                let rewrites = analysis::RetryRewrites { long_vowel_plan: candidate, ..base };
                let Some(pending) = self.pending_rebuild(line, rewrites, lazy) else {
                    continue;
                };
                if !context.best_late_tails && best_document.as_ref() == Some(&pending.document) {
                    best.discarded_rule_events.append(&mut pending.into_events());
                    continue;
                }
                if self.early_reject_allowed(context)
                    && best_document.as_ref().is_some_and(|document| {
                        !edit_reaches_unread(&document.tokens, &pending.document.tokens, &best)
                    })
                {
                    best.discarded_rule_events.append(&mut pending.into_events());
                    continue;
                }
                let mut rebuilt = pending.finish(self);
                let settled_fired = std::mem::take(&mut best.rule_events);
                let settled_discarded = std::mem::take(&mut best.discarded_rule_events);
                let previous = best.clone();
                let previous_ledger = context.best_ledger;
                let previous_rewrites = context.best_rewrites;
                let previous_ops = context.best_ops.clone();
                let previous_late_tails = context.best_late_tails;
                let adoptions_before = context.adopted.len();
                best = self.adopt_rewrite(
                    line,
                    rewrites,
                    RetryKind::Rewrite { residue: Residue::Plain, lisp_pass: false },
                    &mut rebuilt,
                    best,
                    context,
                );
                let adopted = context.adopted.len() > adoptions_before;
                let kept = if choices.quotative {
                    shown_japanese(&best) < shown_japanese(&previous)
                } else {
                    remaining_japanese(&best) < remaining_japanese(&previous)
                        && shown_japanese(&best) <= shown_japanese(&previous)
                };
                if kept {
                    plan = candidate;
                    best_document = Some(rebuilt.document.clone());
                    context.promote_build(rewrites, rebuilt);
                    best.discarded_rule_events.splice(
                        0..0,
                        settled_discarded.into_iter().chain(settled_fired),
                    );
                } else {
                    let mut restored = previous;
                    restored.rule_events = settled_fired;
                    restored.discarded_rule_events = settled_discarded;
                    restored.discarded_rule_events.append(&mut best.rule_events);
                    restored.discarded_rule_events.append(&mut best.discarded_rule_events);
                    best = restored;
                    context.best_ledger = previous_ledger;
                    context.best_rewrites = previous_rewrites;
                    context.best_ops = previous_ops;
                    context.best_late_tails = previous_late_tails;
                    if adopted {
                        context.revert_adoption(adoptions_before);
                    }
                }
            }
            if remaining_japanese(&best) == 0 {
                break;
            }
        }
        best
    }

    pub(super) fn rebuild_document(
        &self,
        line: &str,
        rewrites: analysis::RetryRewrites,
    ) -> Option<RebuiltDocument> {
        Some(self.pending_rebuild(line, rewrites, false)?.finish(self))
    }

    fn pending_rebuild(
        &self,
        line: &str,
        rewrites: analysis::RetryRewrites,
        lazy: bool,
    ) -> Option<PendingRebuild> {
        transfer::stage_counts::count_rebuild(rewrites);
        transfer::rule_log::explore_taken();
        let _attempt = transfer::pattern_trace::begin_attempt("rebuild");
        let _scope = transfer::pattern_trace::begin_token_scope("normalized");
        let CostedDocument { document, path_cost, .. } =
            analysis::analyze_constrained_retry(&self.analyzer, &self.dictionary, line, rewrites)
                .ok()?;
        let pending = PendingRebuild { document, path_cost, grammar: None };
        Some(if lazy { pending } else { pending.completed(self) })
    }

    fn grammar_can_wait(&self, context: &RetryContext) -> bool {
        self.early_reject_allowed(context)
            && !transfer::pattern_trace::enabled()
            && !transfer::rewrite_table::vacant_probe::armed()
    }

    fn ranked_pending(
        &self,
        documents: &mut analysis::RankedDocuments<'_, '_, '_>,
        rank: usize,
        lazy: bool,
    ) -> Option<PendingRebuild> {
        transfer::rule_log::explore_taken();
        let (document, cost) = documents.document(rank).ok()?;
        let pending = PendingRebuild { document, path_cost: Some(cost), grammar: None };
        Some(if lazy { pending } else { pending.completed(self) })
    }

    pub(super) fn early_reject_allowed(&self, context: &RetryContext) -> bool {
        !self.options.trace
            && !self.options.adopt_dump
            && !self.options.rule_log
            && context.dump_rows.is_none()
            && !transfer::rule_log::enabled()
            && !crate::case_frame::stats_enabled()
    }

    pub(super) fn ensure_best_build(&self, line: &str, context: &mut RetryContext) {
        if context.best_pair().is_some() || transfer::rule_log::enabled() {
            return;
        }
        let Some(rewrites) = context.best_rewrites else {
            return;
        };
        if let Some(rebuilt) = self.rebuild_document(line, rewrites) {
            context.best_build = Some(BestBuild {
                rewrites,
                document: rebuilt.document,
                tokens: rebuilt.tokens,
            });
        }
    }

    pub(super) fn path_cost_gap(
        &self,
        line: &str,
        base: analysis::RetryRewrites,
        cost: Option<i64>,
        context: &RetryContext,
    ) -> Option<i64> {
        let remembered = *context.base_path_cost.borrow();
        let first = match remembered {
            Some((rewrites, first)) if rewrites == base => first,
            _ => {
                let rebuilt = self.rebuild_document(line, base);
                let first = rebuilt.and_then(|rebuilt| rebuilt.path_cost);
                *context.base_path_cost.borrow_mut() = Some((base, first));
                first
            }
        };
        first.zip(cost).map(|(first, cost)| cost - first)
    }

    pub(super) fn adopt_pass(
        &self,
        pass: &RetryPass,
        rebuilt: &mut RebuiltDocument,
        best: &mut Translation,
        context: &mut RetryContext,
    ) -> bool {
        let adoptions_before = context.adopted.len();
        let current = std::mem::take(best);
        *best = self.adopt_retry(
            pass,
            &rebuilt.document,
            &rebuilt.tokens,
            std::mem::take(&mut rebuilt.rule_events),
            current,
            context,
        );
        context.adopted.len() > adoptions_before
    }

    fn adopt_ranked(
        &self,
        pass: &RetryPass,
        base: analysis::RetryRewrites,
        rebuilt: &mut RebuiltDocument,
        best: &mut Translation,
        context: &mut RetryContext,
    ) -> bool {
        let adopted = self.adopt_pass(pass, rebuilt, best, context);
        if adopted && self.options.trace {
            let rank = pass.rewrites.rank;
            let note = self.cost_note(context, pass.line, base, rank, pass.path_cost);
            best.trace.push(note);
        }
        adopted
    }

    fn cost_note(
        &self,
        context: &RetryContext,
        line: &str,
        base: analysis::RetryRewrites,
        rank: usize,
        cost: Option<i64>,
    ) -> String {
        let gap = self.path_cost_gap(line, base, cost, context)
            .map_or_else(|| "?".to_owned(), |gap| gap.to_string());
        format!("#retry cost rank={rank} gap={gap}")
    }

    fn retry_late_tails(&self, first: Translation, context: &mut RetryContext) -> Translation {
        if first.late_tails_inert {
            return first;
        }
        let line = context.document.original_source();
        self.ensure_best_build(line, context);
        match context.best_rewrites {
            Some(rewrites) if context.best_pair().is_some() => {
                let Some(build) = context.best_build.take() else {
                    return first;
                };
                let pass = RetryPass {
                    kind: RetryKind::LateTails,
                    rewrites,
                    line,
                    anchor: &[],
                    path_cost: None,
                };
                let adopted = self.adopt_retry(
                    &pass,
                    &build.document,
                    &build.tokens,
                    Vec::new(),
                    first,
                    context,
                );
                context.best_build = Some(build);
                adopted
            }
            Some(rewrites) => {
                let Some(rebuilt) = self.rebuild_document(line, rewrites) else {
                    return first;
                };
                let pass = RetryPass {
                    kind: RetryKind::LateTails,
                    rewrites,
                    line,
                    anchor: &[],
                    path_cost: None,
                };
                self.adopt_retry(
                    &pass,
                    &rebuilt.document,
                    &rebuilt.tokens,
                    rebuilt.rule_events,
                    first,
                    context,
                )
            }
            None => {
                let pass = RetryPass {
                    kind: RetryKind::LateTails,
                    rewrites: analysis::RetryRewrites::default(),
                    line,
                    anchor: &[],
                    path_cost: None,
                };
                let analysis_events =
                    PreparedEvents::CountedInFirst(context.analysis_events.to_vec());
                self.adopt_retry(
                    &pass,
                    context.document,
                    context.tokens,
                    analysis_events,
                    first,
                    context,
                )
            }
        }
    }

    fn retry_once(
        &self,
        line: &str,
        rewrites: analysis::RetryRewrites,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        self.retry_once_weighing(
            line,
            rewrites,
            RetryKind::Rewrite { residue: Residue::Plain, lisp_pass: false },
            first,
            context,
        )
    }

    fn retry_once_weighing(
        &self,
        line: &str,
        rewrites: analysis::RetryRewrites,
        kind: RetryKind,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let lazy = self.grammar_can_wait(context);
        let Some(pending) = self.pending_rebuild(line, rewrites, lazy) else {
            return first;
        };
        let pass = RetryPass::rewriting(kind, rewrites, line);
        if lazy && self.foregone_rejection(&pass, &pending.document, &first, context) {
            return first;
        }
        let mut rebuilt = pending.finish(self);
        let adoptions_before = context.adopted.len();
        let adopted = self.adopt_rewrite(line, rewrites, kind, &mut rebuilt, first, context);
        if context.adopted.len() > adoptions_before {
            context.promote_build(rewrites, rebuilt);
        }
        adopted
    }

    fn best_document(&self, line: &str, context: &mut RetryContext) -> Option<NormalizedDocument> {
        self.ensure_best_build(line, context);
        match context.best_pair() {
            Some((document, _)) => Some(document.clone()),
            None => Some(self.rebuild_document(line, context.best_rewrites?)?.document),
        }
    }

    fn adopt_rewrite(
        &self,
        line: &str,
        rewrites: analysis::RetryRewrites,
        kind: RetryKind,
        rebuilt: &mut RebuiltDocument,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        self.adopt_retry(
            &RetryPass::rewriting(kind, rewrites, line),
            &rebuilt.document,
            &rebuilt.tokens,
            std::mem::take(&mut rebuilt.rule_events),
            first,
            context,
        )
    }

    pub(super) fn best_token_keys(&self, line: &str, context: &RetryContext) -> Option<Vec<TokenKey>> {
        match context.best_pair() {
            Some((document, _)) => Some(TokenKey::of_document(document)),
            None => Some(TokenKey::of_document(
                &self.rebuild_document(line, context.best_rewrites?)?.document,
            )),
        }
    }

    fn fork_candidates(
        &self,
        line: &str,
        context: &mut RetryContext,
    ) -> Option<(NormalizedDocument, Vec<ForkHit>)> {
        self.ensure_best_build(line, context);
        let rebuilt;
        let document = match context.best_pair() {
            Some((document, _)) => document,
            None => {
                rebuilt = self.rebuild_document(line, context.best_rewrites?)?.document;
                &rebuilt
            }
        };
        let hits = rank_fork::find_forks(document);
        (!hits.is_empty()).then(|| (document.clone(), hits))
    }

    fn retry_forks(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let Some((anchor_document, hits)) = self.fork_candidates(line, context) else {
            return first;
        };
        let mut best = first;
        let session_base = context.best_rewrites.unwrap_or_default();
        analysis::with_ranked_documents(
            &self.analyzer,
            &self.dictionary,
            line,
            session_base,
            RANK_RETRY_LIMIT,
            |documents| {
                let current = std::mem::take(&mut best);
                best = self.fork_phase(line, current, context, documents, anchor_document, &hits);
            },
        );
        best
    }

    fn retry_forks_then_ranked(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let forks = self.fork_candidates(line, context);
        let ranked_wanted = shown_japanese(&first) != 0;
        if forks.is_none() && !ranked_wanted {
            return first;
        }
        let leading_anchor = if forks.is_none() {
            let Some(anchor) = self.best_token_keys(line, context) else {
                return first;
            };
            Some(anchor)
        } else {
            None
        };
        let mut best = first;
        let session_base = context.best_rewrites.unwrap_or_default();
        analysis::with_ranked_documents(
            &self.analyzer,
            &self.dictionary,
            line,
            session_base,
            RANK_RETRY_LIMIT,
            |documents| {
                if let Some((anchor_document, hits)) = forks {
                    let current = std::mem::take(&mut best);
                    best = self.fork_phase(line, current, context, documents, anchor_document, &hits);
                }
                let current = std::mem::take(&mut best);
                best = self.ranked_phase(line, current, context, documents, leading_anchor);
            },
        );
        best
    }

    fn fork_phase(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
        documents: &mut analysis::RankedDocuments<'_, '_, '_>,
        mut anchor_document: NormalizedDocument,
        hits: &[ForkHit],
    ) -> Translation {
        let lazy = self.early_reject_allowed(context);
        let mut best = first;
        for hit in hits {
            if !hit.present_in(&anchor_document) {
                continue;
            }
            let anchor = TokenKey::of_document(&anchor_document);
            let adoptions_before = context.adopted.len();
            for rank in 2..=RANK_RETRY_LIMIT {
                let base = context.best_rewrites.unwrap_or_default();
                let rewrites = analysis::RetryRewrites { rank, ..base };
                let Some(pending) = self.ranked_pending(documents, rank, lazy) else {
                    break;
                };
                if !hit.reads_as_alt(&pending.document) {
                    continue;
                }
                if lazy && !rank_keys_can_adopt(&anchor, &TokenKey::of_document(&pending.document)) {
                    continue;
                }
                let mut rebuilt = pending.finish(self);
                let kind = RetryKind::Fork { late_tails: context.late_tails_adopted, row: hit.row };
                let pass = RetryPass {
                    kind,
                    rewrites,
                    line,
                    anchor: &anchor,
                    path_cost: rebuilt.path_cost,
                };
                if self.adopt_ranked(&pass, base, &mut rebuilt, &mut best, context) {
                    anchor_document = rebuilt.document;
                    break;
                }
            }
            if self.options.trace {
                let outcome =
                    if context.adopted.len() > adoptions_before { "adopted" } else { "kept" };
                best.trace.push(format!("#retry fork {} {outcome}", rank_fork::fork_row(hit.row).id));
            }
        }
        best
    }

    fn ranked_phase(
        &self,
        line: &str,
        first: Translation,
        context: &mut RetryContext,
        documents: &mut analysis::RankedDocuments<'_, '_, '_>,
        leading_anchor: Option<Vec<TokenKey>>,
    ) -> Translation {
        if shown_japanese(&first) == 0 {
            return first;
        }
        let anchor = match leading_anchor {
            Some(anchor) => Some(anchor),
            None => {
                self.ensure_best_build(line, context);
                self.best_token_keys(line, context)
            }
        };
        let Some(mut anchor) = anchor else {
            return first;
        };
        let lazy = self.early_reject_allowed(context);
        let mut tried = vec![anchor.clone()];
        let mut best = first;
        for rank in 2..=RANK_RETRY_LIMIT {
            if shown_japanese(&best) == 0 {
                break;
            }
            let base = context.best_rewrites.unwrap_or_default();
            let rewrites = analysis::RetryRewrites { rank, ..base };
            let Some(pending) = self.ranked_pending(documents, rank, lazy) else {
                break;
            };
            let keys = TokenKey::of_document(&pending.document);
            if tried.contains(&keys) {
                continue;
            }
            if lazy && !rank_keys_can_adopt(&anchor, &keys) {
                tried.push(keys);
                continue;
            }
            let mut rebuilt = pending.finish(self);
            let kind = RetryKind::Rank { late_tails: context.late_tails_adopted };
            let pass = RetryPass {
                kind,
                rewrites,
                line,
                anchor: &anchor,
                path_cost: rebuilt.path_cost,
            };
            if self.adopt_ranked(&pass, base, &mut rebuilt, &mut best, context) {
                anchor = keys.clone();
            }
            tried.push(keys);
        }
        best
    }
}

fn edit_reaches_unread<T: PartialEq>(before: &[T], after: &[T], best: &Translation) -> bool {
    let edited = edited_tokens(before, after);
    best.node_states
        .iter()
        .filter(|node| {
            node.shown_japanese
                || matches!(node.status, NodeStatus::Unread(_) | NodeStatus::Covered(_))
        })
        .any(|node| {
            let (start, end) = node.tokens;
            start <= edited.end + UNREAD_REACH && edited.start <= end + UNREAD_REACH
        })
}

fn edited_tokens<T: PartialEq>(before: &[T], after: &[T]) -> Range<usize> {
    let start = before.iter().zip(after).take_while(|(old, new)| old == new).count();
    let kept_after = before[start..]
        .iter()
        .rev()
        .zip(after[start..].iter().rev())
        .take_while(|(old, new)| old == new)
        .count();
    start..before.len() - kept_after
}

struct PendingRebuild {
    document: NormalizedDocument,
    path_cost: Option<i64>,
    grammar: Option<(GrammarTokens, Vec<RuleEvent>)>,
}

impl PendingRebuild {
    fn completed(mut self, translator: &Translator) -> Self {
        let tokens = grammar_tokens(&self.document, &translator.dictionary);
        let rule_events = transfer::rule_log::take();
        self.grammar = Some((tokens, rule_events));
        self
    }

    fn finish(self, translator: &Translator) -> RebuiltDocument {
        let Self { document, path_cost, grammar } = self;
        let (tokens, rule_events) = grammar.unwrap_or_else(|| {
            let tokens = grammar_tokens(&document, &translator.dictionary);
            (tokens, transfer::rule_log::take())
        });
        RebuiltDocument { document, tokens, rule_events, path_cost }
    }

    fn into_events(self) -> Vec<RuleEvent> {
        self.grammar.map(|(_, events)| events).unwrap_or_default()
    }
}
