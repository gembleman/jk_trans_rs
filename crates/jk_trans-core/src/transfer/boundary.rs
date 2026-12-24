use jk_trans_text::letters;
use crate::token::pos;
use std::ops::Range;
use std::sync::Arc;

use super::context::punct::{QUESTION_MARKS, TERMINAL_MARK_CHARS, TILDE_MARKS};
use super::is_punctuation;
use super::normalize::NormalizedDocument;
use super::token_origins::{SlottedTokens, TokenOrigin};
use crate::token::{HouSense, RetagMark, StutterMark, Token};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrammarCut(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventClass {
    Slot { moved: bool },
    VacantMark,
    Layout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventAnnotations {
    pub moved_comma: bool,
    pub kana_name: bool,
    pub retag: Option<RetagMark>,
    pub elongated: bool,
    pub hou: HouSense,
    pub stutter: Option<StutterMark>,
    pub drop: Option<DropEvidence>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropEvidence {
    pub reason: &'static str,
    pub mark: char,
    pub len: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventPresentation {
    EmptyLayout,
    VacantPunctuation { kana: Arc<str>, before_neg: bool },
    LiteralLayout(Arc<str>),
}

#[derive(Clone, Debug)]
pub struct BoundaryEvent {
    pub cut: GrammarCut,
    pub order: usize,
    pub class: EventClass,
    pub origin: TokenOrigin,
    pub annotations: EventAnnotations,
    pub presentation: EventPresentation,
    pub token: Token,
}

impl BoundaryEvent {
    pub fn stand_in_token(&self) -> Token {
        self.token.clone()
    }

    pub fn is_plain_vacant_slot(&self) -> bool {
        TokenCue::VacantSlot.holds_for_event(self)
            && !TokenCue::MovedComma.holds_for_event(self)
            && self.presentation == EventPresentation::EmptyLayout
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotTarget {
    Active(usize),
    Event(EventId),
}

#[derive(Clone, Debug)]
pub struct EventTable {
    pub events: Vec<BoundaryEvent>,
    pub cut_events: Vec<Vec<EventId>>,
}

#[derive(Clone, Debug)]
pub struct CompactTokens {
    pub tokens: Vec<Token>,
    pub origins: Vec<TokenOrigin>,
    pub table: EventTable,
    pub slot_map: Vec<SlotTarget>,
}

impl EventAnnotations {
    fn of(token: &Token) -> Self {
        let mark = &token.mark;
        Self {
            moved_comma: mark.moved_comma,
            kana_name: mark.kana_name,
            retag: mark.retag,
            elongated: mark.elongated,
            hou: mark.hou(),
            stutter: mark.stutter,
            drop: DropEvidence::of(token),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundaryPurpose {
    SegmentSplit,
    PhraseEnd,
    SpanLimit,
    Dependency,
}

const QUOTE_BREAK_CHARS: &str = "、,…‥.・";
const QUESTION_FILLER_CHARS: &str = "っッー〜~…・.!ぁぃぅぇぉァィゥェォゃゅょャュョ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenCue {
    MovedBlank,
    MovedComma,
    VacantSlot,
    Vacant,
    SlotToken,
    QuoteBreak,
    WaveMark,
    Stutter,
    AuxiliarySymbol,
    TerminalMark,
    QuestionMark,
    QuestionFiller,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContextSkip {
    MovedComma,
    VacantSlots,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextTarget {
    pub index: usize,
    pub skipped: usize,
}

struct CueView<'a> {
    slot: bool,
    vacant: bool,
    moved_comma: bool,
    stutter: bool,
    auxiliary_symbol: bool,
    symbol: bool,
    surface: &'a str,
}

impl ContextSkip {
    pub fn cue(self) -> TokenCue {
        match self {
            Self::MovedComma => TokenCue::MovedComma,
            Self::VacantSlots => TokenCue::VacantSlot,
        }
    }
}

impl<'a> CueView<'a> {
    fn of_token(token: &'a Token) -> Self {
        Self {
            slot: token.is_slot(),
            vacant: token.is_vacant(),
            moved_comma: token.mark.moved_comma,
            stutter: token.mark.stutter.is_some(),
            auxiliary_symbol: token.is(pos::SUPPLEMENTARY_SYMBOL),
            symbol: token.is(pos::SYMBOL),
            surface: token.surface.as_ref(),
        }
    }

    fn of_event(event: &'a BoundaryEvent) -> Self {
        let surface = match &event.presentation {
            EventPresentation::LiteralLayout(surface) => surface.as_ref(),
            EventPresentation::EmptyLayout | EventPresentation::VacantPunctuation { .. } => "",
        };
        Self {
            slot: matches!(event.class, EventClass::Slot { .. } | EventClass::Layout),
            vacant: surface.is_empty(),
            moved_comma: event.annotations.moved_comma,
            stutter: event.annotations.stutter.is_some(),
            auxiliary_symbol: event.class == EventClass::VacantMark,
            symbol: false,
            surface,
        }
    }
}

impl TokenCue {
    pub fn holds_for_event(self, event: &BoundaryEvent) -> bool {
        self.holds(&CueView::of_event(event))
    }

    fn holds(self, view: &CueView) -> bool {
        match self {
            Self::MovedBlank => view.vacant && view.moved_comma,
            Self::MovedComma => view.moved_comma,
            Self::VacantSlot => view.slot && view.vacant,
            Self::Vacant => view.vacant,
            Self::SlotToken => view.slot,
            Self::QuoteBreak => view.surface.chars().all(|c| QUOTE_BREAK_CHARS.contains(c)),
            Self::WaveMark => {
                !view.vacant && view.surface.chars().all(|c| TILDE_MARKS.contains(&c))
            }
            Self::Stutter => view.stutter,
            Self::AuxiliarySymbol => view.auxiliary_symbol,
            Self::TerminalMark => {
                view.auxiliary_symbol
                    && (view.surface == "." || view.surface.chars().all(|c| TERMINAL_MARK_CHARS.contains(c)))
            }
            Self::QuestionMark => view.surface.contains(QUESTION_MARKS),
            Self::QuestionFiller => {
                view.auxiliary_symbol
                    || view.symbol
                    || view.surface.chars().all(|c| QUESTION_FILLER_CHARS.contains(c))
            }
        }
    }
}

pub fn slotted_cue(token: &Token, cue: TokenCue) -> bool {
    cue.holds(&CueView::of_token(token))
}

impl EventClass {
    fn of(token: &Token) -> Self {
        match (token.is_slot(), token.is_vacant()) {
            (true, true) => Self::Slot { moved: token.mark.moved_comma },
            (true, false) => Self::Layout,
            (false, _) => Self::VacantMark,
        }
    }

    fn removed(token: &Token) -> Option<Self> {
        let vacant_mark = token.is_vacant() && is_punctuation(token);
        (token.is_slot() || vacant_mark).then(|| Self::of(token))
    }

    fn bars(self, purpose: BoundaryPurpose) -> bool {
        match (self, purpose) {
            (
                Self::Slot { .. } | Self::Layout | Self::VacantMark,
                BoundaryPurpose::SegmentSplit
                | BoundaryPurpose::PhraseEnd
                | BoundaryPurpose::SpanLimit
                | BoundaryPurpose::Dependency,
            ) => true,
        }
    }
}

pub fn slotted_bars(token: &Token, purpose: BoundaryPurpose) -> bool {
    EventClass::removed(token).is_some_and(|class| class.bars(purpose))
}

#[derive(Clone, Copy)]
pub struct EventCuts<'a> {
    table: &'a EventTable,
    offset: usize,
    len: usize,
    edges_visible: bool,
}

impl<'a> EventCuts<'a> {
    pub fn whole(table: &'a EventTable, len: usize) -> Self {
        Self { table, offset: 0, len, edges_visible: true }
    }

    pub fn window(self, start: usize, len: usize) -> Self {
        Self { offset: self.offset + start, len, edges_visible: false, ..self }
    }

    pub fn edges_visible(&self) -> bool {
        self.edges_visible
    }

    fn visible_cuts(&self) -> Range<usize> {
        if self.edges_visible { 0..self.len + 1 } else { 1..self.len }
    }

    pub fn absolute(&self, cut: usize) -> Option<usize> {
        self.visible_cuts().contains(&cut).then_some(self.offset + cut)
    }

    pub fn absolute_between(&self, start: usize, end: usize) -> Range<usize> {
        let visible = self.visible_cuts();
        let from = (start + 1).max(visible.start);
        let to = end.min(visible.end).max(from);
        self.offset + from..self.offset + to
    }

    pub fn at_absolute(&self, absolute: usize) -> &'a [EventId] {
        let table: &'a EventTable = self.table;
        &table.cut_events[absolute]
    }

    pub fn at(&self, cut: usize) -> &'a [EventId] {
        self.absolute(cut).map_or(&[], |absolute| self.at_absolute(absolute))
    }

    pub fn event(&self, id: EventId) -> &'a BoundaryEvent {
        let table: &'a EventTable = self.table;
        &table.events[id.0]
    }

    pub fn event_count(&self) -> usize {
        self.table.events.len()
    }
}

impl DropEvidence {
    fn of(token: &Token) -> Option<Self> {
        token.mark.drop.map(|reason| Self {
            reason,
            mark: token.mark.drop_mark,
            len: token.mark.drop_len,
        })
    }
}

impl EventPresentation {
    fn of(token: &Token, class: EventClass) -> Self {
        match class {
            EventClass::Slot { .. } => Self::EmptyLayout,
            EventClass::Layout => Self::LiteralLayout(token.surface.arc()),
            EventClass::VacantMark => {
                Self::VacantPunctuation { kana: token.kana.clone(), before_neg: token.mark.before_neg }
            }
        }
    }

    pub fn of_removed(token: &Token) -> Self {
        Self::of(token, EventClass::of(token))
    }

    pub fn surface_text(&self) -> &str {
        match self {
            Self::LiteralLayout(surface) => surface,
            Self::EmptyLayout | Self::VacantPunctuation { .. } => "",
        }
    }

    pub fn counted_text(&self) -> &str {
        match self {
            Self::VacantPunctuation { kana, before_neg: true, .. } => kana,
            _ => self.surface_text(),
        }
    }
}

pub struct MarkEvidence<'a> {
    token: &'a Token,
    removed: Option<(EventPresentation, EventAnnotations)>,
}

impl<'a> MarkEvidence<'a> {
    pub fn of(token: &'a Token) -> Self {
        let removed = (!survives(token)).then(|| (EventPresentation::of_removed(token), EventAnnotations::of(token)));
        let evidence = Self { token, removed };
        assert!(
            evidence.counted_text() == Self::marked_text(token) && evidence.drop() == DropEvidence::of(token),
            "removed token evidence differs between the slot and its event: {:?}",
            token.surface
        );
        evidence
    }

    fn marked_text(token: &Token) -> &str {
        if token.mark.before_neg { token.kana.as_ref() } else { token.surface.as_ref() }
    }

    pub fn counted_text(&self) -> &str {
        match &self.removed {
            Some((presentation, _)) => presentation.counted_text(),
            None => Self::marked_text(self.token),
        }
    }

    pub fn punctuation_text(&self) -> Option<&str> {
        let text = self.counted_text();
        let is_punctuation = self.token.is(pos::SUPPLEMENTARY_SYMBOL)
            && !text.is_empty()
            && text.chars().all(|character| character == 'ー' || !letters::is_alphanumeric(character));
        is_punctuation.then_some(text)
    }

    pub fn drop(&self) -> Option<DropEvidence> {
        match &self.removed {
            Some((_, annotations)) => annotations.drop,
            None => DropEvidence::of(self.token),
        }
    }
}

fn survives(token: &Token) -> bool {
    !token.is_slot() && !token.is_vacant()
}

impl CompactTokens {
    pub fn from_slotted(grammar: SlottedTokens) -> Self {
        let (slotted, origins) = grammar.into_parts();
        let event_count = slotted.iter().filter(|token| !survives(token)).count();
        let active_count = slotted.len() - event_count;
        let mut cut_events = Vec::with_capacity(active_count + 1);
        cut_events.push(Vec::new());
        let mut compact = Self {
            tokens: Vec::with_capacity(active_count),
            origins: Vec::with_capacity(active_count),
            table: EventTable { events: Vec::with_capacity(event_count), cut_events },
            slot_map: Vec::with_capacity(slotted.len()),
        };
        for (token, origin) in slotted.into_iter().zip(origins) {
            if survives(&token) {
                compact.slot_map.push(SlotTarget::Active(compact.tokens.len()));
                compact.tokens.push(token);
                compact.origins.push(origin);
                compact.table.cut_events.push(Vec::new());
            } else {
                let id = compact.push_event(token, origin);
                compact.slot_map.push(SlotTarget::Event(id));
            }
        }
        compact
    }

    fn push_event(&mut self, token: Token, origin: TokenOrigin) -> EventId {
        let id = EventId(self.table.events.len());
        let cut = self.tokens.len();
        let class = EventClass::of(&token);
        self.table.events.push(BoundaryEvent {
            cut: GrammarCut(cut),
            order: self.table.cut_events[cut].len(),
            class,
            origin,
            annotations: EventAnnotations::of(&token),
            presentation: EventPresentation::of(&token, class),
            token,
        });
        self.table.cut_events[cut].push(id);
        id
    }

    pub fn assert_consistent(&self, document: &NormalizedDocument) {
        let sound = self.owns_document_exactly_once(document.tokens.len())
            && self.cuts_are_ordered()
            && self.slot_map_is_sequential(document.tokens.len());
        assert!(sound, "compact grammar tokens break the event contract: {}", document.original_source());
    }

    fn owns_document_exactly_once(&self, document_len: usize) -> bool {
        let mut seen = vec![false; document_len];
        let owners = self.origins.iter().chain(self.table.events.iter().map(|event| &event.origin));
        let mut claims_once = true;
        for origin in owners {
            claims_once &= origin.within(document_len)
                && origin.sources.ranges().all(|mut range| range.all(|index| !std::mem::replace(&mut seen[index], true)));
        }
        claims_once && self.tokens.len() == self.origins.len() && seen.iter().all(|&covered| covered)
    }

    fn cuts_are_ordered(&self) -> bool {
        let table = &self.table;
        table.cut_events.len() == self.tokens.len() + 1
            && table.cut_events.iter().enumerate().all(|(cut, ids)| {
                ids.iter().enumerate().all(|(order, id)| {
                    table.events.get(id.0).is_some_and(|event| event.cut == GrammarCut(cut) && event.order == order)
                })
            })
            && table.cut_events.iter().map(Vec::len).sum::<usize>() == table.events.len()
    }

    fn slot_map_is_sequential(&self, slotted_len: usize) -> bool {
        let mut next_active = 0;
        let mut next_event = 0;
        let sequential = self.slot_map.iter().all(|target| match *target {
            SlotTarget::Active(index) => {
                next_active += 1;
                index + 1 == next_active
            }
            SlotTarget::Event(id) => {
                next_event += 1;
                id.0 + 1 == next_event
            }
        });
        sequential
            && self.slot_map.len() == slotted_len
            && next_active == self.tokens.len()
            && next_event == self.table.events.len()
    }
}
