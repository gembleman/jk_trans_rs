use crate::ja_form::CForm;
use std::ops::{Deref, DerefMut, Range};
use std::sync::Arc;

use super::boundary::{
    BoundaryEvent, BoundaryPurpose, CompactTokens, ContextSkip, EventCuts, EventId, EventTable, NextTarget,
    TokenCue, slotted_bars, slotted_cue,
};
use super::bunsetsu::{Bunsetsu, BunsetsuKind, PrecedingSegments};
use super::normalize::{NormalizedDocument, NormalizedSpan, NormalizedToken};
use super::residual_schedule::ResidualSchedule;
use crate::sense_choice::SenseSettlement;
use crate::token::{CType, Token};

mod outside_run;

use outside_run::OutsideRun;
pub use outside_run::{DocAnswer, DocQuery, ReadLog};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceSet {
    first: Range<usize>,
    rest: Vec<Range<usize>>,
}

impl SourceSet {
    fn single(index: usize) -> Self {
        Self { first: index..index + 1, rest: Vec::new() }
    }

    fn is_empty(&self) -> bool {
        self.first.is_empty()
    }

    fn first_index(&self) -> Option<usize> {
        (!self.is_empty()).then_some(self.first.start)
    }

    fn last_index(&self) -> Option<usize> {
        self.ranges().last().map(|range| range.end - 1)
    }

    pub fn ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        std::iter::once(self.first.clone()).filter(|range| !range.is_empty()).chain(self.rest.iter().cloned())
    }

    fn union_with(&mut self, other: SourceSet) {
        let mut ranges: Vec<Range<usize>> = self.ranges().chain(other.ranges()).collect();
        ranges.sort_by_key(|range| range.start);
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        let mut merged = merged.into_iter();
        self.first = merged.next().unwrap_or(0..0);
        self.rest = merged.collect();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenOrigin {
    pub anchor: usize,
    pub sources: SourceSet,
}

impl TokenOrigin {
    pub fn within(&self, document_len: usize) -> bool {
        self.anchor < document_len && self.sources.ranges().all(|range| range.end <= document_len)
    }
}

#[derive(Default)]
pub struct SlottedOwned {
    pub tokens: Vec<Token>,
    pub origins: Vec<TokenOrigin>,
    pub position_of: Vec<usize>,
    pub stand_in: Vec<bool>,
}

impl SlottedOwned {
    pub fn real_tokens_in(&self, start: usize, count: usize) -> usize {
        let end = (start + count).min(self.stand_in.len());
        self.stand_in[start.min(end)..end].iter().filter(|&&stand_in| !stand_in).count()
    }

    pub fn segment(&self, segment: &Bunsetsu) -> Bunsetsu {
        segment.remapped(&self.position_of, self.tokens.len())
    }

    pub fn position(&self, cut: usize) -> usize {
        self.position_of.get(cut).copied().unwrap_or(self.tokens.len())
    }
}

pub struct SlottedLine<'t> {
    pub tokens: Vec<&'t Token>,
    pub position_of: Vec<usize>,
}

#[derive(Clone, Copy)]
pub struct Origins<'a> {
    origins: &'a [TokenOrigin],
    outside: OutsideRun<'a>,
}

impl<'a> Origins<'a> {
    pub fn new(document: &'a NormalizedDocument, origins: &'a [TokenOrigin]) -> Self {
        Self { origins, outside: OutsideRun::whole(document) }
    }

    pub fn with_cuts(self, cuts: Option<EventCuts<'a>>, schedule: Option<&'a ResidualSchedule>) -> Self {
        Self { outside: self.outside.with_cuts(cuts, schedule), ..self }
    }

    pub fn preceding(&self) -> Option<&'a PrecedingSegments<'a>> {
        self.outside.preceding()
    }

    pub fn events_at(&self, cut: usize) -> &'a [EventId] {
        self.outside.events_at(cut)
    }

    pub fn vacant_slot_at(&self, cut: usize) -> bool {
        self.outside.vacant_slot_at(cut)
    }

    pub fn run(&self, range: Range<usize>) -> Self {
        let all: &'a [TokenOrigin] = self.origins;
        Self { origins: &all[range.clone()], outside: self.outside.run(range) }
    }

    pub fn sub_window(&self, start: usize, end: usize) -> Self {
        let all: &'a [TokenOrigin] = self.origins;
        let outside = self.outside.sub_window(&all[..start], start, end - start);
        Self { origins: &all[start..end], outside }
    }

    pub fn over_stand_ins<'s>(
        &self,
        list: &'s [TokenOrigin],
        preceding: &'s PrecedingSegments<'s>,
    ) -> Origins<'s>
    where
        'a: 's,
    {
        Origins { origins: list, outside: self.outside.over_stand_ins(preceding) }
    }

    pub fn barrier_before(&self, cut: usize) -> bool {
        self.outside.has_events_at(cut)
    }

    pub fn slotted_line<'t>(&self, tokens: &'t [Token]) -> SlottedLine<'t>
    where
        'a: 't,
    {
        let capacity = tokens.len();
        let mut line =
            SlottedLine { tokens: Vec::with_capacity(capacity), position_of: Vec::with_capacity(capacity) };
        for cut in 0..=tokens.len() {
            line.tokens.extend(self.events_at(cut).iter().filter_map(|&id| self.event(id)).map(|event| &event.token));
            if let Some(token) = tokens.get(cut) {
                line.position_of.push(line.tokens.len());
                line.tokens.push(token);
            }
        }
        line
    }

    pub fn slotted_owned(&self, tokens: &[Token]) -> SlottedOwned {
        let capacity = tokens.len();
        let mut owned = SlottedOwned {
            tokens: Vec::with_capacity(capacity),
            origins: Vec::with_capacity(capacity),
            position_of: Vec::with_capacity(capacity),
            stand_in: Vec::with_capacity(capacity),
        };
        for cut in 0..=tokens.len() {
            for event in self.events_at(cut).iter().filter_map(|&id| self.event(id)) {
                owned.tokens.push(event.token.clone());
                owned.origins.push(event.origin.clone());
                owned.stand_in.push(true);
            }
            if let Some(token) = tokens.get(cut) {
                owned.position_of.push(owned.tokens.len());
                owned.tokens.push(token.clone());
                owned.origins.push(self.origins[cut].clone());
                owned.stand_in.push(false);
            }
        }
        owned
    }

    pub fn over_slotted<'s>(&self, owned: &'s SlottedOwned) -> Origins<'s>
    where
        'a: 's,
    {
        Origins { origins: &owned.origins, outside: self.outside.over_slotted() }
    }

    pub fn token_after<'t>(&self, tokens: &'t [Token], cut: usize) -> Option<&'t Token>
    where
        'a: 't,
    {
        match self.events_at(cut).first().and_then(|&id| self.event(id)) {
            Some(event) => Some(&event.token),
            None => tokens.get(cut),
        }
    }

    pub fn tokens_from_cut<'t>(
        &self,
        tokens: &'t [Token],
        cut: usize,
    ) -> impl Iterator<Item = &'t Token> + 't + use<'a, 't>
    where
        'a: 't,
    {
        let origins = *self;
        (cut..=tokens.len()).flat_map(move |cut| {
            let events = origins.events_at(cut).iter().filter_map(move |&id| origins.event(id));
            events.map(|event| &event.token).chain(tokens.get(cut))
        })
    }

    pub fn only_plain_vacant_slots_at(&self, cut: usize) -> bool {
        self.outside.only_plain_vacant_slots_at(cut)
    }

    pub fn cut_events_between(&self, start: usize, end: usize) -> bool {
        self.outside.cut_events_between(start, end)
    }

    pub fn bars(&self, tokens: &[Token], index: usize, purpose: BoundaryPurpose) -> bool {
        slotted_bars(&tokens[index], purpose)
    }

    pub fn event(&self, id: EventId) -> Option<&'a BoundaryEvent> {
        self.outside.event(id)
    }

    pub fn event_source_range(&self, event: &BoundaryEvent) -> (usize, usize) {
        let first = event.origin.sources.first_index().unwrap_or(event.origin.anchor);
        let last = event.origin.sources.last_index().unwrap_or(event.origin.anchor);
        (self.outside.token_range(first).start, self.outside.token_range(last).end)
    }

    pub fn event_count(&self) -> usize {
        self.outside.event_count()
    }

    pub fn segment_bars(
        &self,
        tokens: &[Token],
        span: &NormalizedSpan,
        purpose: BoundaryPurpose,
    ) -> bool {
        span.end == span.start + 1 && self.bars(tokens, span.start, purpose)
    }

    pub fn token_cue(&self, tokens: &[Token], index: usize, cue: TokenCue) -> bool {
        slotted_cue(&tokens[index], cue)
    }

    pub fn span_cue(&self, tokens: &[Token], span: &NormalizedSpan, cue: TokenCue) -> bool {
        (span.start..span.end).all(|index| self.token_cue(tokens, index, cue))
    }

    pub fn segment_span_cue(&self, tokens: &[Token], segment: &Bunsetsu, cue: TokenCue) -> bool {
        match segment.event().and_then(|id| self.event(id)) {
            Some(event) => cue.holds_for_event(event),
            None => self.span_cue(tokens, &segment.span, cue),
        }
    }

    pub fn symbol_surface<'t>(&self, tokens: &'t [Token], segment: &Bunsetsu) -> &'t str
    where
        'a: 't,
    {
        match segment.event().and_then(|id| self.event(id)) {
            Some(event) => event.presentation.surface_text(),
            None => tokens[segment.span.start].surface.as_ref(),
        }
    }

    pub fn segment_cue(&self, tokens: &[Token], segment: &Bunsetsu, cue: TokenCue) -> bool {
        (segment.event().is_some() || !segment.span.is_empty()) && self.segment_span_cue(tokens, segment, cue)
    }

    pub fn cue_at(&self, tokens: &[Token], index: usize, cue: TokenCue) -> bool {
        index < tokens.len() && self.token_cue(tokens, index, cue)
    }

    pub fn skip_cue(&self, tokens: &[Token], from: usize, cue: TokenCue) -> usize {
        let mut index = from;
        while self.cue_at(tokens, index, cue) {
            index += 1;
        }
        index
    }

    pub fn skip_slots(&self, tokens: &[Token], from: usize) -> usize {
        self.skip_cue(tokens, from, TokenCue::SlotToken)
    }

    pub fn run_is_boundary_free(&self, run: Range<usize>) -> bool {
        self.outside.is_boundary_free(run)
    }

    pub fn next_context_target(
        &self,
        tokens: &[Token],
        segments: &[Bunsetsu],
        from: usize,
        skip: ContextSkip,
    ) -> NextTarget {
        let mut index = from;
        while segments.get(index).is_some_and(|segment| {
            segment.kind == BunsetsuKind::Symbol && self.segment_cue(tokens, segment, skip.cue())
        }) {
            index += 1;
        }
        NextTarget { index, skipped: index - from }
    }

    pub fn references_document_only(&self, reach: usize) -> bool {
        self.outside.references_only(self.origins, reach)
    }

    pub fn line_text(&self) -> &'a str {
        self.outside.line_text()
    }

    pub fn document(&self) -> &'a NormalizedDocument {
        self.outside.document()
    }

    pub fn len(&self) -> usize {
        self.origins.len()
    }

    pub fn is_empty(&self) -> bool {
        self.origins.is_empty()
    }

    pub fn slice(&self, range: Range<usize>) -> &'a [TokenOrigin] {
        &self.origins[range]
    }

    fn first_source(&self, index: usize) -> Option<usize> {
        let origin = self.origins.get(index)?;
        Some(origin.sources.first_index().unwrap_or(origin.anchor))
    }

    fn last_source(&self, index: usize) -> Option<usize> {
        let origin = self.origins.get(index)?;
        Some(origin.sources.last_index().unwrap_or(origin.anchor))
    }

    pub fn anchor_at(&self, index: usize) -> Option<usize> {
        self.origins.get(index).map(|origin| origin.anchor)
    }

    pub fn original_get(&self, index: usize) -> Option<&'a NormalizedToken> {
        self.outside.whole_tokens().get(self.origins.get(index)?.anchor)
    }

    pub fn original(&self, index: usize) -> &'a NormalizedToken {
        &self.outside.whole_tokens()[self.origins[index].anchor]
    }

    pub fn original_surface(&self, index: usize) -> &'a str {
        self.outside.surface(self.origins[index].anchor)
    }

    pub fn original_tokens_from_first_source(&self, index: usize) -> &'a [NormalizedToken] {
        let first = self.origins.get(index).and_then(|origin| origin.sources.first_index());
        first.and_then(|first| self.outside.whole_tokens().get(first..)).unwrap_or(&[])
    }

    pub fn original_ranges_covered_by(&self, run: Range<usize>) -> Vec<Range<usize>> {
        let mut covered = SourceSet::default();
        for origin in self.origins.get(run).unwrap_or(&[]) {
            covered.union_with(origin.sources.clone());
        }
        covered.ranges().collect()
    }

    pub fn original_tokens_covered_by(&self, run: Range<usize>) -> Vec<&'a NormalizedToken> {
        let tokens = self.outside.whole_tokens();
        self.original_ranges_covered_by(run)
            .into_iter()
            .flat_map(|range| tokens.get(range).into_iter().flatten())
            .collect()
    }

    pub fn original_source(&self, index: usize) -> Option<&'a str> {
        self.outside.anchor_source_text(self.origins.get(index)?.anchor)
    }

    pub fn spelled_surface<'t>(&self, tokens: &'t [Token], index: usize) -> &'t str
    where
        'a: 't,
    {
        let anchor = self.origins.get(index).map(|origin| origin.anchor);
        let spelled = if tokens[index].mark.big_vowel { anchor } else { None };
        spelled
            .and_then(|anchor| self.outside.surface_get(anchor))
            .unwrap_or_else(|| tokens[index].surface.as_str())
    }

    pub fn source_start(&self, index: usize) -> usize {
        self.outside.token_range(self.first_source(index).expect("grammar index in range")).start
    }

    pub fn source_end(&self, index: usize) -> usize {
        self.outside.token_range(self.last_source(index).expect("grammar index in range")).end
    }

    pub fn written_text(&self, run: Range<usize>) -> Option<&'a str> {
        let last = run.end.checked_sub(1)?;
        self.outside.written_text(self.source_start(run.start)..self.source_end(last))
    }

    pub fn source_text(&self, index: usize) -> Option<&'a str> {
        self.origins.get(index)?;
        self.outside.source_text(self.source_start(index)..self.source_end(index))
    }

    pub fn gap_before(&self, index: usize) -> bool {
        let Some(first) = self.first_source(index) else {
            return false;
        };
        match self.last_source_before(index) {
            Some(previous_last) => self.outside.residual_between(previous_last, first),
            None => self.outside.separated_from_previous(first),
        }
    }

    pub fn adjoins(&self, before: &NormalizedSpan, after: &NormalizedSpan) -> bool {
        let abuts = before.end == after.start;
        abuts && !before.is_empty() && !after.is_empty() && !self.gap_before(after.start)
    }

    pub fn joined_until(&self, from: usize, limit: usize) -> usize {
        (from + 1..limit).find(|&index| self.gap_before(index)).unwrap_or(limit)
    }

    pub fn run_is_joined(&self, run: Range<usize>) -> bool {
        self.joined_until(run.start, run.end) == run.end
    }

    fn last_source_before(&self, index: usize) -> Option<usize> {
        let window = self.origins.get(..index)?;
        self.outside.last_source_before(window)
    }

    pub fn residual_schedule(&self) -> ResidualSchedule {
        self.outside.schedule().map_or_else(ResidualSchedule::empty, ResidualSchedule::clone)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Kept,
    Edited,
    Blanked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Absorption {
    Untouched,
    Absorbed,
    Ambiguous,
}

pub struct RowEdit {
    pub at: usize,
    pub token: Token,
    pub kind: EditKind,
}

#[derive(Clone, Debug)]
pub struct GrammarTokens {
    pub tokens: Vec<Token>,
    pub senses: Vec<SenseSettlement>,
    origins: Vec<TokenOrigin>,
    events: Arc<EventTable>,
    schedule: ResidualSchedule,
}

impl Deref for GrammarTokens {
    type Target = [Token];

    fn deref(&self) -> &[Token] {
        &self.tokens
    }
}

impl GrammarTokens {
    pub fn from_compact(compact: CompactTokens, schedule: ResidualSchedule) -> Self {
        let CompactTokens { tokens, origins, table, .. } = compact;
        Self { tokens, senses: Vec::new(), origins, events: Arc::new(table), schedule }
    }

    pub fn view<'a>(&'a self, document: &'a NormalizedDocument) -> Origins<'a> {
        let cuts = EventCuts::whole(&self.events, self.tokens.len());
        Origins::new(document, &self.origins).with_cuts(Some(cuts), Some(&self.schedule))
    }

    pub fn joined_runs<'a>(&'a self, document: &'a NormalizedDocument) -> impl Iterator<Item = &'a [Token]> {
        let origins = self.view(document);
        let mut start = 0;
        std::iter::from_fn(move || {
            let end = (start < self.tokens.len()).then(|| origins.joined_until(start, self.tokens.len()))?;
            let run = &self.tokens[start..end];
            start = end;
            Some(run)
        })
    }
}

#[derive(Clone, Debug)]
pub struct SlottedTokens {
    pub tokens: Vec<Token>,
    origins: Vec<TokenOrigin>,
}

impl Deref for SlottedTokens {
    type Target = [Token];

    fn deref(&self) -> &[Token] {
        &self.tokens
    }
}

impl DerefMut for SlottedTokens {
    fn deref_mut(&mut self) -> &mut [Token] {
        &mut self.tokens
    }
}

impl SlottedTokens {
    pub fn in_document_order(tokens: Vec<Token>) -> Self {
        let origins = (0..tokens.len()).map(|index| TokenOrigin { anchor: index, sources: SourceSet::single(index) }).collect();
        Self { tokens, origins }
    }

    pub fn into_parts(self) -> (Vec<Token>, Vec<TokenOrigin>) {
        (self.tokens, self.origins)
    }

    pub fn view<'a>(&'a self, document: &'a NormalizedDocument) -> Origins<'a> {
        Origins::new(document, &self.origins)
    }

    pub fn reference_reach(&self) -> usize {
        self.origins.len()
    }

    pub fn gap_before(&self, document: &NormalizedDocument, index: usize) -> bool {
        self.view(document).gap_before(index)
    }

    pub fn joined_run_end(
        &self,
        document: &NormalizedDocument,
        head: usize,
        limit: usize,
        accepts: impl Fn(&Token) -> bool,
    ) -> usize {
        let accepted_end =
            (head + 1..limit).find(|&at| !accepts(&self.tokens[at])).unwrap_or(limit);
        self.view(document).joined_until(head, accepted_end)
    }

    pub fn split_for_edit(&mut self) -> (&mut [Token], &[TokenOrigin]) {
        (&mut self.tokens, &self.origins)
    }

    fn move_sources(&mut self, from: usize, receiver: usize) {
        let sources = std::mem::take(&mut self.origins[from].sources);
        self.origins[receiver].sources.union_with(sources);
    }

    pub fn absorb(&mut self, from: usize, receiver: usize) {
        self.move_sources(from, receiver);
    }

    pub fn absorb_row(&mut self, kinds: impl IntoIterator<Item = (usize, EditKind)>) -> Absorption {
        let mut edited = None;
        let mut edited_count = 0;
        let mut blanked = Vec::new();
        for (at, kind) in kinds {
            match kind {
                EditKind::Kept => {}
                EditKind::Edited => {
                    edited = Some(at);
                    edited_count += 1;
                }
                EditKind::Blanked if !self.origins[at].sources.is_empty() => blanked.push(at),
                EditKind::Blanked => {}
            }
        }
        if blanked.is_empty() {
            return Absorption::Untouched;
        }
        match edited {
            Some(receiver) if edited_count == 1 => {
                blanked.into_iter().for_each(|from| self.move_sources(from, receiver));
                Absorption::Absorbed
            }
            _ => Absorption::Ambiguous,
        }
    }

    pub fn apply_row(&mut self, edits: Vec<RowEdit>) -> Absorption {
        let absorption = self.absorb_row(edits.iter().map(|edit| (edit.at, edit.kind)));
        for edit in edits {
            self.tokens[edit.at] = edit.token;
        }
        absorption
    }

    pub fn reorder_from(&mut self, first: usize, taken_from: &[usize]) {
        let tokens: Vec<Token> = taken_from.iter().map(|&index| self.tokens[index].clone()).collect();
        let origins: Vec<TokenOrigin> = taken_from.iter().map(|&index| self.origins[index].clone()).collect();
        for (offset, (token, origin)) in tokens.into_iter().zip(origins).enumerate() {
            self.tokens[first + offset] = token;
            self.origins[first + offset] = origin;
        }
    }

    pub fn rotate_left(&mut self, range: Range<usize>, mid: usize) {
        self.tokens[range.clone()].rotate_left(mid);
        self.origins[range].rotate_left(mid);
    }

    pub fn rotate_right(&mut self, range: Range<usize>, mid: usize) {
        self.tokens[range.clone()].rotate_right(mid);
        self.origins[range].rotate_right(mid);
    }

    pub fn vacate_into(&mut self, from: usize, receiver: usize) {
        self.tokens[from].vacate();
        self.move_sources(from, receiver);
    }

    pub fn vacate_moved_into(&mut self, from: usize, receiver: usize) {
        self.tokens[from].vacate();
        self.tokens[from].mark.moved_comma = true;
        self.move_sources(from, receiver);
    }

    pub fn blank_into(&mut self, from: usize, receiver: usize) {
        let token = &mut self.tokens[from];
        token.vacate();
        token.mark.moved_comma = true;
        token.conjugation_type = CType::EMPTY;
        token.form = CForm::EMPTY;
        self.move_sources(from, receiver);
    }

    pub fn vacate_mark_moved_into(&mut self, from: usize, receiver: usize) {
        self.vacate_mark_moved_unclaimed(from);
        self.move_sources(from, receiver);
    }

    pub fn vacate_mark_moved_unclaimed(&mut self, from: usize) {
        self.tokens[from].vacate_mark();
        self.tokens[from].mark.moved_comma = true;
    }

    pub fn assert_covers(&self, document: &NormalizedDocument) {
        let len = document.tokens.len();
        let mut seen = vec![false; len];
        let sound = self.tokens.len() == self.origins.len()
            && self.origins.iter().all(|origin| {
                origin.within(len)
                    && origin.sources.ranges().all(|mut range| range.all(|index| !std::mem::replace(&mut seen[index], true)))
            })
            && seen.iter().all(|&covered| covered);
        assert!(sound, "grammar token origins do not cover the document exactly once: {}", document.original_source());
    }

    pub fn assert_slotted(&self, document: &NormalizedDocument) {
        assert!(
            self.tokens.len() == document.tokens.len(),
            "slotted grammar tokens differ from document in length: {}",
            document.original_source()
        );
    }
}
