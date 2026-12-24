use std::ops::Range;

use super::*;
use jk_trans_core::sense_choice::{SenseSettlement, Unrealized, Withdrawal};
use jk_trans_core::token::LexicalChoice;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SenseOutcome {
    Used,
    CollocationFallthrough,
    Unrealized(Unrealized),
}

pub(super) struct SenseOutcomes<'a> {
    pub nodes: &'a [PlanNode],
    pub collocation_fallthroughs: &'a [Range<usize>],
    pub uses: &'a [LexicalChoice],
}

impl SenseOutcomes<'_> {
    fn covered_by_collocation(&self, token: usize) -> bool {
        self.nodes.iter().any(|node| {
            matches!(&node.origin, PlanOrigin::Tokens(span) if (span.start..span.end).contains(&token))
                && matches!(node.kind(), PlanNodeKind::Predicate(chain) if chain.stem.is_collocation())
        })
    }

    pub(super) fn of_chosen(&self, grammar_token: usize, key: &'static str) -> SenseOutcome {
        if self.covered_by_collocation(grammar_token) {
            SenseOutcome::Unrealized(Unrealized::Collocation)
        } else if !self.uses.contains(&LexicalChoice::new(key, grammar_token)) {
            SenseOutcome::Unrealized(Unrealized::Bypass)
        } else if self.collocation_fallthroughs.iter().any(|span| span.contains(&grammar_token)) {
            SenseOutcome::CollocationFallthrough
        } else {
            SenseOutcome::Used
        }
    }

    pub(super) fn withdrawals(&self, senses: &[SenseSettlement]) -> Vec<Withdrawal> {
        senses
            .iter()
            .filter_map(SenseSettlement::chosen)
            .filter_map(|(grammar_token, key)| match self.of_chosen(grammar_token, key) {
                SenseOutcome::Unrealized(reason) => Some(Withdrawal { grammar_token, reason }),
                SenseOutcome::Used | SenseOutcome::CollocationFallthrough => None,
            })
            .collect()
    }
}
