use std::ops::{Deref, Range};

use super::normalize::{NormalizedDocument, NormalizedSpan, NormalizedToken, SourceJoin};
use super::residual_schedule::ResidualSchedule;
use super::token_origins::{GrammarTokens, Origins, SlottedTokens};
use crate::token::Token;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineRegister {
    Spoken,
    Written,
}

impl LineRegister {
    pub fn of_spoken(spoken: bool) -> Self {
        if spoken { Self::Spoken } else { Self::Written }
    }

    pub fn is_spoken(self) -> bool {
        self == Self::Spoken
    }
}

const REGISTER_OF_VIEW: LineRegister = LineRegister::Written;
const UNBOUNDED_REACH: usize = usize::MAX;

#[derive(Clone, Copy)]
pub struct Line<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    register: LineRegister,
}

impl<'a> Line<'a> {
    pub fn new(
        document: &'a NormalizedDocument,
        grammar: &'a GrammarTokens,
        register: LineRegister,
    ) -> Self {
        Self::paired(grammar.view(document), &grammar.tokens, register, UNBOUNDED_REACH)
    }

    pub fn slotted(document: &'a NormalizedDocument, slotted: &'a SlottedTokens) -> Self {
        let reach = slotted.reference_reach();
        Self::paired(slotted.view(document), &slotted.tokens, REGISTER_OF_VIEW, reach)
    }

    pub fn register(&self) -> LineRegister {
        self.register
    }

    fn paired(
        origins: Origins<'a>,
        tokens: &'a [Token],
        register: LineRegister,
        reach: usize,
    ) -> Self {
        assert!(
            origins.len() == tokens.len(),
            "grammar tokens and origins differ in length: {}",
            origins.document().original_source()
        );
        assert!(
            origins.references_document_only(reach),
            "grammar origins reference tokens outside the document: {}",
            origins.document().original_source()
        );
        Self { origins, tokens, register }
    }

    pub fn document(&self) -> &'a NormalizedDocument {
        self.origins.document()
    }

    pub fn tokens(&self) -> &'a [Token] {
        self.tokens
    }

    pub fn origins(&self) -> Origins<'a> {
        self.origins
    }

    pub fn original(&self, index: usize) -> &'a NormalizedToken {
        self.origins.original(index)
    }

    pub fn original_get(&self, index: usize) -> Option<&'a NormalizedToken> {
        self.origins.original_get(index)
    }

    pub fn original_surface(&self, index: usize) -> &'a str {
        self.origins.original_surface(index)
    }

    pub fn original_source(&self, index: usize) -> Option<&'a str> {
        self.origins.original_source(index)
    }

    pub fn source_start(&self, index: usize) -> usize {
        self.origins.source_start(index)
    }

    pub fn source_end(&self, index: usize) -> usize {
        self.origins.source_end(index)
    }

    pub fn run_is_boundary_free(&self, run: Range<usize>) -> bool {
        self.origins.run_is_boundary_free(run)
    }

    pub fn source_touches(&self, previous: usize, next: usize) -> bool {
        previous.max(next) < self.tokens.len()
            && SourceJoin::between(self.source_end(previous), self.source_start(next))
                == SourceJoin::Touching
    }

    pub fn source_text(&self, index: usize) -> Option<&'a str> {
        self.origins.source_text(index)
    }

    pub fn gap_before(&self, index: usize) -> bool {
        self.origins.gap_before(index)
    }

    pub fn adjoins(&self, before: &NormalizedSpan, after: &NormalizedSpan) -> bool {
        self.origins.adjoins(before, after)
    }

    pub fn run_is_joined(&self, run: Range<usize>) -> bool {
        self.origins.run_is_joined(run)
    }

    pub fn joined_until(&self, from: usize, limit: usize) -> usize {
        self.origins.joined_until(from, limit)
    }

    pub fn residual_schedule(&self) -> ResidualSchedule {
        self.origins.residual_schedule()
    }
}

impl Deref for Line<'_> {
    type Target = [Token];

    fn deref(&self) -> &[Token] {
        self.tokens
    }
}

pub struct SubLine<'a> {
    tokens: &'a [Token],
    origins: Origins<'a>,
    register: LineRegister,
}

impl<'a> SubLine<'a> {
    pub fn of(line: Line<'a>, start: usize, end: usize) -> Option<Self> {
        if start >= end || end > line.tokens.len() {
            return None;
        }
        Some(Self {
            tokens: &line.tokens[start..end],
            origins: line.origins.sub_window(start, end),
            register: line.register,
        })
    }

    pub fn line(&self) -> Line<'a> {
        Line::paired(self.origins, self.tokens, self.register, UNBOUNDED_REACH)
    }
}
