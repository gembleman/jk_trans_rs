use super::*;
use crate::act_ast::{ActionSyntax, BlankTarget, LexFailure};
use crate::act_census::{CellKey, ReadTally};
use crate::act_resolve::{ActProfile, BLANK_WORDS, EMPTY_QUOTES, Resolution};
use jk_trans_rules_ir::value_text::UNCLOSED_QUOTE_MESSAGE;

pub(super) struct ReadFailure {
    pub(super) message: String,
    pub(super) shown: Option<(usize, usize)>,
}

impl From<crate::act_resolve::ActFault> for ReadFailure {
    fn from(fault: crate::act_resolve::ActFault) -> Self {
        ReadFailure { message: fault.message, shown: fault.at.map(|at| (at.start as usize, at.len())) }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ReadPass<'x> {
    pub(super) store: Store<'x>,
}

#[derive(Clone, Copy)]
pub(super) enum PieceSplit {
    PerSlot,
    Merged,
}

impl PieceSplit {
    pub(super) fn of_blank(target: BlankTarget) -> Self {
        match target {
            BlankTarget::Named => PieceSplit::PerSlot,
            BlankTarget::Absent | BlankTarget::Moved => PieceSplit::Merged,
        }
    }
}

pub(super) fn plan_pieces(merged: &[(usize, usize)], split: PieceSplit) -> Vec<(usize, usize)> {
    match split {
        PieceSplit::PerSlot => {
            merged.iter().flat_map(|&(from, to)| (from..=to).map(|slot| (slot, slot))).collect()
        }
        PieceSplit::Merged => merged.to_vec(),
    }
}

pub(super) fn lex_error(failure: LexFailure) -> Spanned {
    match failure {
        LexFailure::BlankWords(span) => Spanned::new(0, span.len(), BLANK_WORDS),
        LexFailure::UnclosedQuote { at } => Spanned::new(at as usize, 1, UNCLOSED_QUOTE_MESSAGE),
        LexFailure::EmptyQuotes { at } => Spanned::new(at as usize, 2, EMPTY_QUOTES),
        LexFailure::BadEscape { at, len, fault } => Spanned::new(at as usize, len as usize, fault.message()),
    }
}

pub(super) struct PlanText<'p, 'x> {
    pub(super) syntax: &'p ActionSyntax,
    pub(super) source: &'x str,
    pub(super) cell: CellKey,
}

impl<'p, 'x> PlanText<'p, 'x> {
    pub(super) fn rebuild(&self, pass: ReadPass<'x>, stage: rs::Stage, last: usize, scope: &ActScope) -> Result<Option<cp::ActSpec<'x>>, ReadFailure> {
        census::act(census::ACT_READ, "call_parse_rebuild");
        let tally = ReadTally::of(self.cell);
        Resolution::new(self.syntax, self.source, scope, ActProfile::of(stage), pass.store, &tally)
            .rebuild(last)
            .map_err(ReadFailure::from)
    }

    pub(super) fn action(&self, pass: ReadPass<'x>, stage: rs::Stage, scope: &ActScope) -> Result<cp::ActSpec<'x>, ReadFailure> {
        census::act(census::ACT_READ, "call_parse_action");
        let tally = ReadTally::of(self.cell);
        Resolution::new(self.syntax, self.source, scope, ActProfile::of(stage), pass.store, &tally)
            .action()
            .map_err(ReadFailure::from)
    }

    pub(super) fn audit(&self, raw: &str, scope: &ActScope) -> Result<(), Spanned> {
        census::act(census::ACT_READ, "audit");
        crate::act_resolve::audit(self.syntax, raw, scope)
    }
}
