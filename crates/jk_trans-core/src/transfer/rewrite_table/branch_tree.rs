use std::cell::OnceCell;
use std::ops::Range;

use crate::dictionary::Dictionary;
use crate::transfer::boundary::{CompactTokens, SlotTarget};
use crate::transfer::kakari::KakariTree;
use crate::transfer::normalize::NormalizedDocument;
use crate::transfer::line_facts::LineFacts;
use crate::transfer::residual_schedule::ResidualSchedule;
use crate::transfer::stage_counts::{self, LineCount};
use crate::transfer::token_origins::{GrammarTokens, SlottedTokens};

pub struct BranchTree {
    segments: Vec<Range<usize>>,
    segment_of_slot: Vec<Option<usize>>,
    kakari: KakariTree,
}

impl BranchTree {
    fn build(slotted: &SlottedTokens, document: &NormalizedDocument, dictionary: &Dictionary) -> Self {
        stage_counts::count(LineCount::BranchTreeBuild, 1);
        let compact = CompactTokens::from_slotted(slotted.clone());
        let slot_of_compact = slot_of_compact(&compact.slot_map);
        let schedule = ResidualSchedule::compact(document, &compact);
        let grammar = GrammarTokens::from_compact(compact, schedule);
        let facts = LineFacts::of(&grammar.tokens, grammar.view(document), dictionary);
        let mut segments = Vec::with_capacity(facts.segments.len());
        let mut segment_of_slot = vec![None; slotted.len()];
        for (index, segment) in facts.segments.iter().enumerate() {
            let span = &segment.span;
            if span.start >= span.end {
                segments.push(0..0);
                continue;
            }
            segments.push(slot_of_compact[span.start]..slot_of_compact[span.end - 1] + 1);
            for compact_index in span.start..span.end {
                segment_of_slot[slot_of_compact[compact_index]] = Some(index);
            }
        }
        Self { segments, segment_of_slot, kakari: facts.flags.into_kakari() }
    }

    fn head_span(&self, index: usize) -> Option<Range<usize>> {
        let segment = (*self.segment_of_slot.get(index)?)?;
        let span = self.segments[self.kakari.head(segment)?].clone();
        (!span.is_empty()).then_some(span)
    }

    fn dependent_spans(&self, index: usize) -> Option<Vec<Range<usize>>> {
        let segment = (*self.segment_of_slot.get(index)?)?;
        let spans = self.kakari.dependents(segment).map(|dependent| self.segments[dependent].clone());
        Some(spans.filter(|span| !span.is_empty()).collect())
    }
}

fn slot_of_compact(slot_map: &[SlotTarget]) -> Vec<usize> {
    let mut slots = Vec::with_capacity(slot_map.len());
    for (slot, target) in slot_map.iter().enumerate() {
        if matches!(target, SlotTarget::Active(_)) {
            slots.push(slot);
        }
    }
    slots
}

#[derive(Default)]
pub struct BranchTreeCache(OnceCell<BranchTree>);

impl BranchTreeCache {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy)]
pub struct BranchTreeView<'a> {
    pub cache: &'a BranchTreeCache,
    pub tokens: &'a SlottedTokens,
    pub document: &'a NormalizedDocument,
    pub dictionary: &'a Dictionary,
}

impl BranchTreeView<'_> {
    fn tree(&self) -> &BranchTree {
        self.cache.0.get_or_init(|| BranchTree::build(self.tokens, self.document, self.dictionary))
    }

    pub fn head_span(&self, index: usize) -> Option<Range<usize>> {
        self.tree().head_span(index)
    }

    pub fn dependent_spans(&self, index: usize) -> Option<Vec<Range<usize>>> {
        self.tree().dependent_spans(index)
    }
}
