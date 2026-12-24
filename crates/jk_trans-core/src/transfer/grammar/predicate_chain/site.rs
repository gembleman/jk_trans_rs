use std::cell::OnceCell;

use super::aspect::{progressive_facts, ProgressiveFacts, TeAuxRead};
use super::te_aux::{te_auxiliary_from, AuxMatch};
use super::*;

#[derive(Default)]
pub(super) struct RunFacts {
    te_aux: OnceCell<Option<AuxMatch>>,
    progressive: OnceCell<Option<ProgressiveFacts>>,
}

#[derive(Clone, Copy)]
pub(super) struct SiteCtx<'r, 'a> {
    pub(super) state: &'r ChainState,
    pub(super) input: &'r ChainInput<'a>,
    facts: &'r RunFacts,
}

impl<'r, 'a> SiteCtx<'r, 'a> {
    pub(super) fn new(
        state: &'r ChainState,
        input: &'r ChainInput<'a>,
        facts: &'r RunFacts,
    ) -> Self {
        Self { state, input, facts }
    }

    pub(super) fn te_aux(self) -> Option<&'r AuxMatch> {
        self.facts.te_aux.get_or_init(|| te_auxiliary_from(self.input, self.state)).as_ref()
    }

    pub(super) fn te_read(self) -> Option<TeAuxRead<'r>> {
        self.te_aux().map(|facts| TeAuxRead::of(self.state, self.input, facts))
    }

    pub(super) fn progressive(self) -> Option<&'r ProgressiveFacts> {
        self.facts.progressive.get_or_init(|| progressive_facts(self.state, self.input)).as_ref()
    }

    pub(super) fn token_after(self, offset: usize) -> Option<&'r Token> {
        self.state.cursor.checked_add(offset).and_then(|index| self.input.tokens.get(index))
    }

    pub(super) fn ta_aux_after(self, offset: usize) -> bool {
        self.token_after(offset).is_some_and(|token| token.is_lemma_untagged(pos::AUX_VERB, "た"))
    }
}
