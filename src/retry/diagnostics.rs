use crate::adopt_policy::{AdoptDumpRow, NodeScore, TokenKey, Verdict, changed_spans};
use crate::{CORE_OPS, LedgerSummary, Translation, Translator, ops_count};

use super::context::{AdoptCase, GateCache, RetryContext};
use super::judge::{ledger_regressions, lost_any_op, lost_core_op, retry_evidence_rejection};
use super::{remaining_japanese, shown_japanese};

const NO_VALUE: &str = "-";

fn dump_side_columns(translation: &Translation, ops: &str) -> String {
    let core_ops: usize = CORE_OPS.iter().map(|op| ops_count(ops, op)).sum();
    let all_ops = ops.split(' ').filter(|notation| !notation.is_empty()).count();
    format!(
        "{}\t{}\t{}\t{core_ops}\t{all_ops}",
        remaining_japanese(translation),
        shown_japanese(translation),
        NodeScore::of(translation).tab_columns(),
    )
}

impl Translator {
    fn dump_ledgers(
        &self,
        case: &AdoptCase,
        context: &RetryContext,
        gates: &GateCache,
    ) -> (LedgerSummary, LedgerSummary) {
        gates.ledgers.unwrap_or_else(|| {
            let options = case.pass.translate_options(self.ledger_options());
            let best = match context.best_ledger {
                _ if self.options.ledger && !self.options.ledger_all => case.first.ledger,
                Some(best) => best,
                None => self.translated_best_ledger(case.pass.line, context),
            };
            (best, self.candidate_ledger(case.document, case.tokens, case.second, &options))
        })
    }

    pub(super) fn dump_row(
        &self,
        case: &AdoptCase,
        verdict: &Verdict,
        context: &RetryContext,
        gates: &GateCache,
    ) -> AdoptDumpRow {
        let pass = case.pass;
        let best_ops = self.best_ops_text(pass.line, context, case.first).unwrap_or_default();
        let candidate_ops = gates.candidate_ops.clone().unwrap_or_else(|| {
            let options = pass.translate_options(self.options);
            self.core_ops_text(case.document, case.tokens, case.second, &options)
        });
        let ledgers = self.dump_ledgers(case, context, gates);
        let regressions = ledger_regressions(&ledgers.0, &ledgers.1);
        let evidence = retry_evidence_rejection(
            &case.first.text,
            &case.second.text,
            &ledgers.0,
            &ledgers.1,
            pass,
        );
        let (spans, gap) = if pass.is_rank() {
            let base = context.best_rewrites.unwrap_or_default();
            let spans = changed_spans(pass.anchor, &TokenKey::of_document(case.document));
            let gap = self.path_cost_gap(pass.line, base, pass.path_cost, context);
            (spans.to_string(), gap.map_or_else(|| "?".to_owned(), |gap| gap.to_string()))
        } else {
            (NO_VALUE.to_owned(), NO_VALUE.to_owned())
        };
        let features = [
            <&str>::from(verdict.reason).to_owned(),
            dump_side_columns(case.first, &best_ops),
            dump_side_columns(case.second, &candidate_ops),
            u8::from(lost_core_op(&best_ops, &candidate_ops).is_some()).to_string(),
            u8::from(lost_any_op(&best_ops, &candidate_ops, pass.exempt_ops()).is_some())
                .to_string(),
            if regressions.is_empty() { NO_VALUE.to_owned() } else { regressions.join(",") },
            evidence.map_or(NO_VALUE, |(check, _)| check).to_owned(),
            u8::from(pass.changes_literal_n(&case.second.text)).to_string(),
            spans,
            gap,
            u8::from(pass.rewrites.long_vowel_plan != 0).to_string(),
        ];
        AdoptDumpRow {
            kind: pass.kind_label(),
            adopted: verdict.reason.adopts(),
            features: features.join("\t"),
            first_text: case.first.clone().with_cover().text,
            candidate_text: case.second.clone().with_cover().text,
        }
    }

    pub(super) fn record_adoption_diagnostics(
        &self,
        case: &AdoptCase,
        verdict: &Verdict,
        context: &mut RetryContext,
        gates: &mut GateCache,
    ) {
        if context.dump_rows.is_some() {
            let row = self.dump_row(case, verdict, context, gates);
            context.dump_rows.get_or_insert_with(Vec::new).push(row);
        }
    }
}
