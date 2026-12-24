use std::ops::Range;

use super::TokenOrigin;
use crate::effects::{self, NoStore};
use crate::transfer::boundary::{BoundaryEvent, EventCuts, EventId};
use crate::transfer::bunsetsu::PrecedingSegments;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken, SourceJoin};
use crate::transfer::residual_schedule::ResidualSchedule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrammarScope {
    Whole,
    Window,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunPath {
    Plain,
    StandIns,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutsShape {
    Absent,
    EdgesHidden,
    EdgesVisible,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunShape {
    pub path: RunPath,
    pub scope: GrammarScope,
    pub cuts: CutsShape,
    pub has_schedule: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocQuery {
    TokenCount,
    SourceRange(u32),
    Surface(u32),
    ResidualBetween { previous_last: u32, first: u32 },
    SourceText { start: u32, end: u32 },
    VacantSlotAt(u32),
    HasEventsAt(u32),
    OnlyPlainVacantSlotsAt(u32),
    CutEventsIn { from: u32, to: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocAnswer {
    Count(u32),
    Range(Option<Range<u32>>),
    Text(Option<Box<str>>),
    Flag(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocRead {
    pub query: DocQuery,
    pub answer: DocAnswer,
}

#[derive(Default)]
struct SeenIndices(Vec<u64>);

impl SeenIndices {
    fn first_time(&mut self, index: u32) -> bool {
        let (word, bit) = (index as usize / u64::BITS as usize, index % u64::BITS);
        if word >= self.0.len() {
            self.0.resize(word + 1, 0);
        }
        let first = self.0[word] & (1 << bit) == 0;
        self.0[word] |= 1 << bit;
        first
    }
}

#[derive(Default)]
struct LastSecond(Vec<Option<u32>>);

impl LastSecond {
    fn changed(&mut self, key: u32, second: u32) -> bool {
        let key = key as usize;
        if key >= self.0.len() {
            self.0.resize(key + 1, None);
        }
        let changed = self.0[key] != Some(second);
        self.0[key] = Some(second);
        changed
    }
}

#[derive(Default)]
pub struct ReadLog {
    records: Vec<DocRead>,
    counted: bool,
    source_ranges: SeenIndices,
    surfaces: SeenIndices,
    vacant_slots: SeenIndices,
    event_cuts: SeenIndices,
    plain_vacant_only: SeenIndices,
    residuals: LastSecond,
    texts: LastSecond,
    cut_ranges: LastSecond,
}

impl ReadLog {
    pub(crate) fn note(&mut self, query: DocQuery, answer: impl FnOnce() -> DocAnswer) {
        let distinct = match query {
            DocQuery::TokenCount => !std::mem::replace(&mut self.counted, true),
            DocQuery::SourceRange(index) => self.source_ranges.first_time(index),
            DocQuery::Surface(index) => self.surfaces.first_time(index),
            DocQuery::VacantSlotAt(cut) => self.vacant_slots.first_time(cut),
            DocQuery::HasEventsAt(cut) => self.event_cuts.first_time(cut),
            DocQuery::OnlyPlainVacantSlotsAt(cut) => self.plain_vacant_only.first_time(cut),
            DocQuery::ResidualBetween { previous_last, first } => {
                self.residuals.changed(first, previous_last)
            }
            DocQuery::SourceText { start, end } => self.texts.changed(start, end),
            DocQuery::CutEventsIn { from, to } => self.cut_ranges.changed(from, to),
        };
        if distinct {
            self.records.push(DocRead { query, answer: answer() });
        }
    }
}

fn narrow(value: usize) -> Option<u32> {
    let narrowed = u32::try_from(value).ok();
    if narrowed.is_none() {
        effects::unmodelled(NoStore::WHOLE);
    }
    narrowed
}

fn narrow_range(range: &Range<usize>) -> Option<Range<u32>> {
    Some(narrow(range.start)?..narrow(range.end)?)
}

fn note(query: Option<DocQuery>, answer: impl FnOnce() -> DocAnswer) {
    if let Some(query) = query {
        effects::record_read(query, answer);
    }
}

fn note_token_count(count: usize) {
    if let Some(count) = narrow(count) {
        effects::record_read(DocQuery::TokenCount, || DocAnswer::Count(count));
    }
}

fn note_source_range(index: usize, range: Option<&Range<usize>>) {
    let answer = range.and_then(narrow_range);
    note(narrow(index).map(DocQuery::SourceRange), || DocAnswer::Range(answer));
}

fn note_surface(index: usize, surface: Option<&str>) {
    note(narrow(index).map(DocQuery::Surface), || DocAnswer::Text(surface.map(Box::from)));
}

fn note_source_text(range: &Range<usize>, text: Option<&str>) {
    let query = narrow(range.start).zip(narrow(range.end));
    note(query.map(|(start, end)| DocQuery::SourceText { start, end }), || {
        DocAnswer::Text(text.map(Box::from))
    });
}

fn note_flag(query: Option<DocQuery>, flag: bool) {
    note(query, || DocAnswer::Flag(flag));
}

fn note_residual_between(previous_last: usize, first: usize, between: bool) {
    let pair = narrow(previous_last).zip(narrow(first));
    let query = pair.map(|(previous_last, first)| {
        DocQuery::ResidualBetween { previous_last, first }
    });
    note_flag(query, between);
}

fn note_event_cut(query: fn(u32) -> DocQuery, absolute: usize, answer: bool) {
    note_flag(narrow(absolute).map(query), answer);
}

#[derive(Clone, Copy)]
pub(super) struct OutsideRun<'a> {
    document: &'a NormalizedDocument,
    before: &'a [TokenOrigin],
    scope: GrammarScope,
    cuts: Option<EventCuts<'a>>,
    schedule: Option<&'a ResidualSchedule>,
    preceding: Option<&'a PrecedingSegments<'a>>,
}

impl<'a> OutsideRun<'a> {
    pub(super) fn whole(document: &'a NormalizedDocument) -> Self {
        let scope = GrammarScope::Whole;
        Self { document, before: &[], scope, cuts: None, schedule: None, preceding: None }
    }

    pub(super) fn with_cuts(
        self,
        cuts: Option<EventCuts<'a>>,
        schedule: Option<&'a ResidualSchedule>,
    ) -> Self {
        Self { cuts, schedule, ..self }
    }

    pub(super) fn run(&self, range: Range<usize>) -> Self {
        let cuts = self.cuts.map(|cuts| cuts.window(range.start, range.len()));
        let before: &'a [TokenOrigin] = if range.start == 0 { self.before } else { &[] };
        Self { before, cuts, schedule: None, preceding: None, ..*self }
    }

    pub(super) fn sub_window(&self, before: &'a [TokenOrigin], start: usize, len: usize) -> Self {
        let cuts = self.cuts.map(|cuts| cuts.window(start, len));
        let scope = GrammarScope::Window;
        Self { before, scope, cuts, schedule: None, preceding: None, ..*self }
    }

    pub(super) fn over_slotted(&self) -> Self {
        Self { cuts: None, schedule: None, preceding: None, ..*self }
    }

    pub(super) fn over_stand_ins<'s>(&self, preceding: &'s PrecedingSegments<'s>) -> OutsideRun<'s>
    where
        'a: 's,
    {
        OutsideRun {
            document: self.document,
            before: &[],
            scope: GrammarScope::Whole,
            cuts: None,
            schedule: None,
            preceding: Some(preceding),
        }
    }

    #[expect(dead_code, reason = "keys the segmentation memo from step S1")]
    pub(super) fn shape(&self) -> RunShape {
        let path = if self.preceding.is_some() { RunPath::StandIns } else { RunPath::Plain };
        let cuts = match self.cuts {
            None => CutsShape::Absent,
            Some(cuts) if cuts.edges_visible() => CutsShape::EdgesVisible,
            Some(_) => CutsShape::EdgesHidden,
        };
        RunShape { path, scope: self.scope, cuts, has_schedule: self.schedule.is_some() }
    }

    pub(super) fn preceding(&self) -> Option<&'a PrecedingSegments<'a>> {
        self.preceding
    }

    pub(super) fn last_source_before(&self, window: &[TokenOrigin]) -> Option<usize> {
        window
            .iter()
            .rev()
            .chain(self.before.iter().rev())
            .find_map(|origin| origin.sources.last_index())
    }

    pub(super) fn token_range(&self, index: usize) -> Range<usize> {
        let range = self.document.tokens[index].source_range.clone();
        note_source_range(index, Some(&range));
        range
    }

    fn token_range_get(&self, index: usize) -> Option<Range<usize>> {
        let range = self.document.tokens.get(index).map(|token| token.source_range.clone());
        note_source_range(index, range.as_ref());
        range
    }

    pub(super) fn surface(&self, anchor: usize) -> &'a str {
        let surface = self.document.tokens[anchor].token.surface.as_str();
        note_surface(anchor, Some(surface));
        surface
    }

    pub(super) fn surface_get(&self, anchor: usize) -> Option<&'a str> {
        let surface = self.document.tokens.get(anchor).map(|token| token.token.surface.as_str());
        note_surface(anchor, surface);
        surface
    }

    pub(super) fn written_text(&self, range: Range<usize>) -> Option<&'a str> {
        self.document.written_slice(range)
    }

    pub(super) fn source_text(&self, range: Range<usize>) -> Option<&'a str> {
        let text = self.document.source_slice(range.clone());
        note_source_text(&range, text);
        text
    }

    pub(super) fn anchor_source_text(&self, anchor: usize) -> Option<&'a str> {
        let range = self.token_range_get(anchor)?;
        self.source_text(range)
    }

    pub(super) fn separated_from_previous(&self, first: usize) -> bool {
        let Some(range) = self.token_range_get(first) else {
            return false;
        };
        let previous_end = match first.checked_sub(1) {
            Some(previous) => self.token_range(previous).end,
            None => 0,
        };
        SourceJoin::between(previous_end, range.start) == SourceJoin::Separated
    }

    pub(super) fn residual_between(&self, previous_last: usize, first: usize) -> bool {
        let between = self.residual_between_unrecorded(previous_last, first);
        note_residual_between(previous_last, first, between);
        between
    }

    fn residual_between_unrecorded(&self, previous_last: usize, first: usize) -> bool {
        let tokens = &self.document.tokens;
        let (Some(previous), Some(next)) = (tokens.get(previous_last), tokens.get(first)) else {
            return false;
        };
        if first <= previous_last {
            return false;
        }
        let (previous_end, next_start) = (previous.source_range.end, next.source_range.start);
        let residuals = &self.document.residuals;
        let from = residuals.partition_point(|residual| residual.start < previous_end);
        residuals.get(from).is_some_and(|residual| residual.end <= next_start)
    }

    pub(super) fn references_only(&self, origins: &[TokenOrigin], reach: usize) -> bool {
        let count = self.document.tokens.len();
        note_token_count(count);
        reach <= count || origins.iter().all(|origin| origin.within(count))
    }

    pub(super) fn document(&self) -> &'a NormalizedDocument {
        effects::unmodelled(NoStore::WHOLE);
        self.document
    }

    pub(super) fn line_text(&self) -> &'a str {
        effects::unmodelled(NoStore::WHOLE);
        match self.scope {
            GrammarScope::Whole => self.document.original_source(),
            GrammarScope::Window => &self.document.source,
        }
    }

    pub(super) fn whole_tokens(&self) -> &'a [NormalizedToken] {
        effects::unmodelled(NoStore::WHOLE);
        &self.document.tokens
    }

    pub(super) fn schedule(&self) -> Option<&'a ResidualSchedule> {
        if self.schedule.is_some() {
            effects::unmodelled(NoStore::WHOLE);
        }
        self.schedule
    }

    fn raw_events(&self) -> Option<EventCuts<'a>> {
        if self.cuts.is_some() {
            effects::unmodelled(NoStore::EVENTS);
        }
        self.cuts
    }

    pub(super) fn events_at(&self, cut: usize) -> &'a [EventId] {
        self.raw_events().map_or(&[], |cuts| cuts.at(cut))
    }

    pub(super) fn event(&self, id: EventId) -> Option<&'a BoundaryEvent> {
        self.raw_events().map(|cuts| cuts.event(id))
    }

    pub(super) fn event_count(&self) -> usize {
        self.raw_events().map_or(0, |cuts| cuts.event_count())
    }

    pub(super) fn has_events_at(&self, cut: usize) -> bool {
        let Some(cuts) = self.cuts else {
            return false;
        };
        let has_events = !cuts.at(cut).is_empty();
        if let Some(absolute) = cuts.absolute(cut) {
            note_event_cut(DocQuery::HasEventsAt, absolute, has_events);
        }
        has_events
    }

    pub(super) fn vacant_slot_at(&self, cut: usize) -> bool {
        let Some(cuts) = self.cuts else {
            return false;
        };
        let vacant = cuts.at(cut).iter().any(|&id| cuts.event(id).is_plain_vacant_slot());
        if let Some(absolute) = cuts.absolute(cut) {
            note_event_cut(DocQuery::VacantSlotAt, absolute, vacant);
        }
        vacant
    }

    pub(super) fn only_plain_vacant_slots_at(&self, cut: usize) -> bool {
        let Some(cuts) = self.cuts else {
            return true;
        };
        let only_plain = cuts.at(cut).iter().all(|&id| cuts.event(id).is_plain_vacant_slot());
        if let Some(absolute) = cuts.absolute(cut) {
            note_event_cut(DocQuery::OnlyPlainVacantSlotsAt, absolute, only_plain);
        }
        only_plain
    }

    pub(super) fn cut_events_between(&self, start: usize, end: usize) -> bool {
        let Some(cuts) = self.cuts else {
            return false;
        };
        let visible = cuts.absolute_between(start, end);
        let any = visible.clone().any(|absolute| !cuts.at_absolute(absolute).is_empty());
        if !visible.is_empty() {
            let pair = narrow(visible.start).zip(narrow(visible.end));
            let query = pair.map(|(from, to)| DocQuery::CutEventsIn { from, to });
            note_flag(query, any);
        }
        any
    }

    pub(super) fn is_boundary_free(&self, run: Range<usize>) -> bool {
        self.cuts.is_none() || !self.cut_events_between(run.start, run.end)
    }
}
