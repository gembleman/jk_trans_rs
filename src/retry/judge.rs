use crate::adopt_policy::{AdoptReason, TokenKey, Verdict};
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::pattern_trace::{self, AttemptId, Outcome};
use crate::transfer::scope::ScopeView;
use crate::transfer::{GrammarTokens, translate_document};
use crate::{CORE_OPS, LEDGER_KINDS, LedgerSummary, Options, Translation, Translator};
use crate::{analysis, ops_count};

use super::context::{
    AdoptCase, GateCache, PreparedEvents, RebuiltDocument, RetryContext, RetryKind, RetryPass,
};

enum BestInput<'a> {
    Held(&'a NormalizedDocument, &'a GrammarTokens),
    Rebuilt(Box<RebuiltDocument>),
}

impl BestInput<'_> {
    fn pair(&self) -> (&NormalizedDocument, &GrammarTokens) {
        match self {
            Self::Held(document, tokens) => (document, tokens),
            Self::Rebuilt(rebuilt) => (&rebuilt.document, &rebuilt.tokens),
        }
    }
}

pub(super) fn lost_core_op(best_ops: &str, candidate_ops: &str) -> Option<&'static str> {
    CORE_OPS.iter().copied().find(|op| ops_count(candidate_ops, op) < ops_count(best_ops, op))
}

pub(super) fn lost_any_op(best_ops: &str, candidate_ops: &str, exempt: &[&str]) -> Option<String> {
    let names = best_ops.split(' ').flat_map(|notation| {
        let mut parts: Vec<&str> = notation.split('(').collect();
        parts.pop();
        parts
    });
    names
        .into_iter()
        .filter(|name| !exempt.contains(name))
        .find(|name| ops_count(candidate_ops, name) < ops_count(best_ops, name))
        .map(str::to_owned)
}

fn lost_ledger_evidence(best: &LedgerSummary, candidate: &LedgerSummary) -> Option<&'static str> {
    (1..LEDGER_KINDS.len())
        .find(|&kind| candidate.total[kind] < best.total[kind])
        .map(|kind| LEDGER_KINDS[kind])
}

pub(super) fn ledger_regressions(best: &LedgerSummary, candidate: &LedgerSummary) -> Vec<String> {
    (1..LEDGER_KINDS.len())
        .filter_map(|kind| {
            let (before, after) = (best.missed(kind), candidate.missed(kind));
            (after > before).then(|| format!("{}:{before}→{after}", LEDGER_KINDS[kind]))
        })
        .collect()
}

pub(super) fn retry_evidence_rejection(
    best_text: &str,
    candidate_text: &str,
    best: &LedgerSummary,
    candidate: &LedgerSummary,
    pass: &RetryPass,
) -> Option<(&'static str, String)> {
    let (before, after) = (
        analysis::count_negation_marks(best_text),
        analysis::count_negation_marks(candidate_text),
    );
    let (past_before, past_after) = (
        analysis::count_past_marks(best_text),
        analysis::count_past_marks(candidate_text),
    );
    let negation_dropped = after < before && !pass.rewrites.small_vowel;
    let past_dropped = past_after < past_before;
    for (kind, dropped) in [(1, negation_dropped), (2, past_dropped)] {
        if dropped && candidate.total[kind] < best.total[kind] {
            return Some((
                "total",
                format!("{}:{}→{}", LEDGER_KINDS[kind], best.total[kind], candidate.total[kind]),
            ));
        }
    }
    let negation_budget = best.raw[NEGATION_KIND]
        + best.missed(NEGATION_KIND)
        + declared_negation(pass, best, candidate);
    if !pass.nai_elongation() && after > before + negation_budget {
        return Some(("negprec", format!("marks:{before}→{after} raw:{negation_budget}")));
    }
    None
}

const NEGATION_KIND: usize = 1;

fn declared_negation(
    pass: &RetryPass,
    best: &LedgerSummary,
    candidate: &LedgerSummary,
) -> usize {
    if !pass.declares_negation() {
        return 0;
    }
    candidate.total[NEGATION_KIND].saturating_sub(best.total[NEGATION_KIND])
}

fn record_retry_outcome(
    pass: &RetryPass,
    outcome: Outcome,
    reason: &str,
    first: AttemptId,
    second: AttemptId,
) {
    if pattern_trace::enabled() {
        pattern_trace::record_retry(&pass.label(), outcome, reason, first, second);
    }
}

fn carry_retry_notes(from: &mut Translation, to: &mut Translation) {
    let notes: Vec<String> =
        from.trace.drain(..).filter(|line| line.starts_with("#retry ")).collect();
    to.trace.extend(notes);
}

impl Translator {
    pub(super) fn ledger_options(&self) -> Options {
        Options { ledger: true, ledger_all: false, ..self.options }
    }

    fn best_input<'a>(&self, line: &str, context: &'a RetryContext) -> Option<BestInput<'a>> {
        match context.best_pair() {
            Some((document, tokens)) => Some(BestInput::Held(document, tokens)),
            None => self
                .rebuild_document(line, context.best_rewrites?)
                .map(|rebuilt| BestInput::Rebuilt(Box::new(rebuilt))),
        }
    }

    pub(super) fn translated_best_ledger(
        &self,
        line: &str,
        context: &RetryContext,
    ) -> LedgerSummary {
        let options = Options { late_tails: context.best_late_tails, ..self.ledger_options() };
        let input = self.best_input(line, context);
        let (document, tokens) =
            input.as_ref().map_or((context.document, context.tokens), BestInput::pair);
        let _probe = pattern_trace::suspend();
        translate_document(document, tokens, &self.dictionary, &options).ledger
    }

    fn best_ledger(
        &self,
        line: &str,
        context: &mut RetryContext,
        best: &Translation,
    ) -> LedgerSummary {
        if self.options.ledger && !self.options.ledger_all {
            return best.ledger;
        }
        if let Some(ledger) = context.best_ledger {
            return ledger;
        }
        self.ensure_best_build(line, context);
        let ledger = self.translated_best_ledger(line, context);
        *context.best_ledger.insert(ledger)
    }

    pub(super) fn candidate_ledger(
        &self,
        document: &NormalizedDocument,
        tokens: &GrammarTokens,
        candidate: &Translation,
        options: &Options,
    ) -> LedgerSummary {
        if self.options.ledger && !self.options.ledger_all {
            return candidate.ledger;
        }
        let _probe = pattern_trace::suspend();
        translate_document(document, tokens, &self.dictionary, options).ledger
    }

    pub(super) fn core_ops_text(
        &self,
        document: &NormalizedDocument,
        tokens: &GrammarTokens,
        translation: &Translation,
        options: &Options,
    ) -> String {
        if self.options.ops == Some(ScopeView::Meaning) {
            return translation.ops.join(" ");
        }
        let _probe = pattern_trace::suspend();
        translate_document(document, tokens, &self.dictionary, &Options { ops: Some(ScopeView::Meaning), ..*options })
            .ops.join(" ")
    }

    pub(super) fn best_ops_text(
        &self,
        line: &str,
        context: &RetryContext,
        best: &Translation,
    ) -> Option<String> {
        let options = Options { late_tails: context.best_late_tails, ..self.options };
        let input = self.best_input(line, context)?;
        let (document, tokens) = input.pair();
        Some(self.core_ops_text(document, tokens, best, &options))
    }

    fn settled_best_ops(
        &self,
        line: &str,
        context: &mut RetryContext,
        best: &Translation,
    ) -> Option<String> {
        if context.best_ops.is_none() {
            self.ensure_best_build(line, context);
            context.best_ops = self.best_ops_text(line, context, best);
        }
        context.best_ops.clone()
    }

    fn gate_ledgers(
        &self,
        case: &AdoptCase,
        context: &mut RetryContext,
        gates: &mut GateCache,
    ) -> (LedgerSummary, LedgerSummary) {
        if let Some(ledgers) = gates.ledgers {
            return ledgers;
        }
        let best = self.best_ledger(case.pass.line, context, case.first);
        let candidate = self.gate_candidate_ledger(case, gates);
        *gates.ledgers.insert((best, candidate))
    }

    fn gate_candidate_ledger(&self, case: &AdoptCase, gates: &mut GateCache) -> LedgerSummary {
        let options = case.pass.translate_options(self.ledger_options());
        let reads_own_ledger = self.options.ledger && !self.options.ledger_all;
        let shares_ops = self.options.ops.is_none() && case.pass.gates_meaning();
        if reads_own_ledger || !shares_ops {
            return self.candidate_ledger(case.document, case.tokens, case.second, &options);
        }
        let _probe = pattern_trace::suspend();
        let probe = translate_document(
            case.document,
            case.tokens,
            &self.dictionary,
            &Options { ops: Some(ScopeView::Meaning), ..options },
        );
        gates.candidate_ops = Some(probe.ops.join(" "));
        probe.ledger
    }

    fn lost_meaning(
        &self,
        case: &AdoptCase,
        ledgers: (LedgerSummary, LedgerSummary),
        context: &mut RetryContext,
        gates: &mut GateCache,
    ) -> Option<String> {
        let options = case.pass.translate_options(self.options);
        let candidate_ops = gates
            .candidate_ops
            .get_or_insert_with(|| {
                self.core_ops_text(case.document, case.tokens, case.second, &options)
            });
        let planned = case.pass.rewrites.long_vowel_plan != 0;
        let ranked = case.pass.is_rank();
        let lost_evidence =
            if planned || ranked { lost_ledger_evidence(&ledgers.0, &ledgers.1) } else { None };
        lost_evidence.map(str::to_owned).or_else(|| {
            let best_ops = self.settled_best_ops(case.pass.line, context, case.first)?;
            if ranked {
                return lost_any_op(&best_ops, candidate_ops, case.pass.exempt_ops());
            }
            lost_core_op(&best_ops, candidate_ops).map(str::to_owned)
        })
    }

    pub(super) fn judge(
        &self,
        case: &AdoptCase,
        context: &mut RetryContext,
        gates: &mut GateCache,
    ) -> Verdict {
        if case.pass.changes_literal_n(&case.second.text) {
            return Verdict::plain(AdoptReason::LiteralN);
        }
        let residue = case.pass.residue();
        let adopted = if case.pass.is_rank() {
            let candidate = TokenKey::of_document(case.document);
            case.pass.rank_reason(case.first, case.second, &candidate)
        } else if residue.of(case.second) >= residue.of(case.first) {
            return Verdict::plain(AdoptReason::NotFewerChars);
        } else {
            AdoptReason::AdoptedChars
        };
        if !adopted.adopts() {
            return Verdict::plain(adopted);
        }
        let label = case.pass.label();
        let ledgers = self.gate_ledgers(case, context, gates);
        let regressions = ledger_regressions(&ledgers.0, &ledgers.1);
        if !regressions.is_empty() {
            return Verdict::rejected(
                AdoptReason::Ledger,
                format!("ledger {label} {}", regressions.join(",")),
            );
        }
        if let Some((check, detail)) = retry_evidence_rejection(
            &case.first.text,
            &case.second.text,
            &ledgers.0,
            &ledgers.1,
            case.pass,
        ) {
            return Verdict::rejected(AdoptReason::Evidence, format!("{check} {label} {detail}"));
        }
        if case.pass.gates_meaning()
            && let Some(lost) = self.lost_meaning(case, ledgers, context, gates)
        {
            return Verdict::rejected(AdoptReason::Meaning, format!("meaning {label} {lost}"));
        }
        Verdict::plain(adopted)
    }

    pub(super) fn foregone_rejection(
        &self,
        pass: &RetryPass,
        document: &NormalizedDocument,
        first: &Translation,
        context: &RetryContext,
    ) -> bool {
        let late_tails = pass.translate_options(self.options).late_tails;
        let residue = pass.residue();
        pass.is_fixed_document()
            && self.early_reject_allowed(context)
            && (context.translates_like_best(document, late_tails)
                || context.repeats_rejection(document, late_tails, residue, residue.of(first)))
    }

    pub(super) fn adopt_retry(
        &self,
        pass: &RetryPass,
        document: &NormalizedDocument,
        tokens: &GrammarTokens,
        prepared_events: impl Into<PreparedEvents>,
        mut first: Translation,
        context: &mut RetryContext,
    ) -> Translation {
        let prepared_events = prepared_events.into();
        let first_attempt = pattern_trace::surviving_attempt();
        if self.foregone_rejection(pass, document, &first, context) {
            let unplanned = AttemptId::ROOT;
            record_retry_outcome(pass, Outcome::Blocked, "foregone", first_attempt, unplanned);
            if let PreparedEvents::Fresh(events) = prepared_events {
                first.discarded_rule_events.extend(events);
            }
            return first;
        }
        let mut second = translate_document(
            document,
            tokens,
            &self.dictionary,
            &pass.translate_options(self.options),
        );
        let second_attempt = pattern_trace::translated_attempt();
        second.mark_rewritten(document, context.document);
        let mut gates = GateCache::default();
        let case = AdoptCase { pass, document, tokens, first: &first, second: &second };
        let verdict = self.judge(&case, context, &mut gates);
        self.record_adoption_diagnostics(&case, &verdict, context, &mut gates);
        if verdict.reason == AdoptReason::NotFewerChars
            && pass.is_fixed_document()
            && self.early_reject_allowed(context)
        {
            let late_tails = pass.translate_options(self.options).late_tails;
            let residue = pass.residue();
            context.remember_rejection(document, late_tails, residue, residue.of(&second));
        }
        let verdict_reason = <&str>::from(verdict.reason);
        if !verdict.reason.adopts() {
            let rejected = Outcome::Rejected;
            record_retry_outcome(pass, rejected, verdict_reason, first_attempt, second_attempt);
            if let Some(note) = verdict.note.filter(|_| self.options.trace) {
                first.trace.push(format!("#retry reject {note}"));
            }
            if let PreparedEvents::Fresh(events) = prepared_events {
                first.discarded_rule_events.extend(events);
            }
            first.discarded_rule_events.append(&mut second.rule_events);
            first.discarded_rule_events.append(&mut second.discarded_rule_events);
            return first;
        }
        record_retry_outcome(pass, Outcome::Adopted, verdict_reason, first_attempt, second_attempt);
        pattern_trace::adopt_attempt(second_attempt);
        let first_is_original = context.adopted.is_empty();
        context.adopted.push(pass.label());
        context.late_tails_adopted |= matches!(pass.kind, RetryKind::LateTails);
        context.best_late_tails = pass.translate_options(self.options).late_tails;
        context.best_ledger = gates.ledgers.map(|(_, candidate_ledger)| candidate_ledger);
        context.best_ops = gates.candidate_ops.take();
        if let Some(rewrites) = pass.remembered_rewrites() {
            context.best_rewrites = Some(rewrites);
        }
        second.retried_tokens = document.tokens.clone();
        second.retried_rewrites = document.rewrites.clone();
        second.retried_grammar_tokens = tokens.to_vec();
        let prepared_events = match prepared_events {
            PreparedEvents::Fresh(events) => events,
            PreparedEvents::CountedInFirst(events) => {
                let holder = if first_is_original {
                    &mut first.rule_events
                } else {
                    &mut first.discarded_rule_events
                };
                crate::transfer::rule_log::reclaim_counted(holder, &events);
                events
            }
        };
        second.rule_events.splice(0..0, prepared_events);
        first.discarded_rule_events.append(&mut first.rule_events);
        second.discarded_rule_events.splice(0..0, std::mem::take(&mut first.discarded_rule_events));
        if self.options.trace {
            carry_retry_notes(&mut first, &mut second);
        }
        second
    }
}
