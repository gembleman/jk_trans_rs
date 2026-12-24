use super::{BunsetsuKind, FrameEnding, NextPunct, Rel, ir, or_bracket, or_symbol};
use crate::transfer::site_stats;

pub fn reads_by_token_fallback(kind: BunsetsuKind) -> bool {
    matches!(kind, BunsetsuKind::Independent | BunsetsuKind::Symbol)
}

#[derive(Default)]
pub struct SymbolFacts {
    pub is_terminal_punct: bool,
    pub is_question_punct: bool,
    pub is_comma: bool,
    pub is_closing_bracket_only: bool,
    pub opens_bracket: bool,
    pub opens_aside: bool,
    pub is_event_stand_in: bool,
    pub punct: NextPunct,
}

#[derive(Clone, Copy, Default)]
struct Physical {
    kind: Option<BunsetsuKind>,
    terminal: bool,
    question: bool,
    comma: bool,
    closing_bracket_only: bool,
    opens_bracket: bool,
    opens_aside: bool,
    event_stand_in: bool,
    tail_follows: bool,
}

#[derive(Clone, Copy)]
pub enum ForceReason {
    Polite,
    Contextual,
    QuoteInner,
}

#[derive(Clone, Copy, Default)]
pub enum Closure {
    #[default]
    Open,
    TerminalForced(ForceReason),
    FinalForced,
}

#[derive(Clone, Copy, Default)]
pub struct ClauseSite {
    physical: Physical,
    nominal_head: bool,
    closure: Closure,
    pub punct: NextPunct,
    pub head_is_nominal: bool,
    pub relation: Option<Rel>,
}

impl ClauseSite {
    pub fn from_facts(kind: Option<BunsetsuKind>, symbol: SymbolFacts) -> Self {
        Self {
            physical: Physical {
                kind,
                terminal: symbol.is_terminal_punct,
                question: symbol.is_question_punct,
                comma: symbol.is_comma,
                closing_bracket_only: symbol.is_closing_bracket_only,
                opens_bracket: symbol.opens_bracket,
                opens_aside: symbol.opens_aside,
                event_stand_in: symbol.is_event_stand_in,
                tail_follows: false,
            },
            nominal_head: false,
            closure: Closure::Open,
            punct: symbol.punct,
            head_is_nominal: false,
            relation: None,
        }
    }

    pub fn set_tail_follows(&mut self, follows: bool) {
        self.physical.tail_follows = follows;
    }

    fn final_forced(&self) -> bool {
        matches!(self.closure, Closure::FinalForced)
    }

    pub fn kind(&self) -> Option<BunsetsuKind> {
        if self.final_forced() {
            None
        } else if self.nominal_head {
            Some(BunsetsuKind::Nominal)
        } else {
            self.physical.kind
        }
    }

    pub fn is_quote_inner(&self) -> bool {
        matches!(self.closure, Closure::TerminalForced(ForceReason::QuoteInner))
    }

    pub fn is_terminal_punct(&self) -> bool {
        !matches!(self.closure, Closure::Open) || (!self.nominal_head && self.physical.terminal)
    }

    pub fn is_question_punct(&self) -> bool {
        self.physical.question
    }

    pub fn is_comma(&self) -> bool {
        !self.final_forced() && !self.nominal_head && self.physical.comma
    }

    pub fn is_closing_bracket_only(&self) -> bool {
        self.physical.closing_bracket_only
    }

    pub fn opens_bracket(&self) -> bool {
        !self.final_forced() && self.physical.opens_bracket
    }

    pub fn opens_aside(&self) -> bool {
        !self.final_forced() && self.physical.opens_aside
    }

    pub fn is_event_stand_in(&self) -> bool {
        !self.final_forced() && self.physical.event_stand_in
    }

    pub fn tail_follows(&self) -> bool {
        !self.final_forced() && self.physical.tail_follows
    }

    pub fn closure(&self) -> Closure {
        self.closure
    }

    pub fn is_final(&self) -> bool {
        self.kind().is_none() || self.is_terminal_punct()
    }

    pub fn is_line_end(&self) -> bool {
        self.kind().is_none() && !self.is_terminal_punct()
    }

    pub fn relation_ending(&self) -> Option<FrameEnding> {
        let relation = self.relation?;
        Some(if self.is_final() { ir::relation_final(relation) } else { ir::relation(relation) })
    }

    pub fn is_final_or_comma(&self) -> bool {
        self.is_final() || self.is_comma()
    }

    pub fn is_final_or_bracket(&self) -> bool {
        or_bracket(self.is_final(), self.is_closing_bracket_only())
    }

    pub fn is_final_or_symbol(&self) -> bool {
        or_symbol(self.is_final(), self.kind())
    }

    pub fn clause_continues(&self) -> bool {
        self.is_comma() || !or_symbol(self.is_final(), self.kind())
    }

    pub fn is_end_or_bracket(&self) -> bool {
        self.kind().is_none() || self.is_closing_bracket_only()
    }

    pub fn not_trailing_off(&self) -> bool {
        self.kind().is_none() || !self.punct.ellipsis_only_next
    }

    pub fn trails_off(&self) -> bool {
        self.kind().is_some() && self.punct.ellipsis_only_next
    }

    pub fn ends_bare(&self) -> bool {
        super::ends_bare_after(self.kind(), self.is_comma())
    }

    pub fn ends_utterance(&self) -> bool {
        let bare_end = self.ends_bare() && !self.is_event_stand_in() && !self.opens_bracket();
        !self.tail_follows() && (self.is_final() || bare_end)
    }

    pub fn next_is_nominal(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Nominal)
    }

    pub fn adverbial_view(&self) -> Self {
        Self {
            physical: Physical {
                closing_bracket_only: false,
                opens_bracket: false,
                opens_aside: false,
                ..self.physical
            },
            nominal_head: self.nominal_head,
            closure: self.closure,
            punct: NextPunct { ellipsis_only_next: self.punct.ellipsis_only_next, ..NextPunct::default() },
            head_is_nominal: self.head_is_nominal,
            relation: None,
        }
    }

    pub fn without_nominal_head(&mut self) {
        self.head_is_nominal = false;
    }

    pub fn as_nominalized_head(&mut self) {
        self.head_is_nominal = true;
    }

    pub fn as_nominal_head(&mut self) {
        site_stats::record_override("nominal_head", self);
        self.nominal_head = true;
    }

    pub fn forced_terminal(&mut self, reason: ForceReason) {
        let name = match reason {
            ForceReason::Polite => "terminal_polite",
            ForceReason::Contextual => "terminal_contextual",
            ForceReason::QuoteInner => "terminal_quote_inner",
        };
        site_stats::record_override(name, self);
        if matches!(self.closure, Closure::Open) {
            self.closure = Closure::TerminalForced(reason);
        }
    }

    pub fn as_comma(&mut self) {
        site_stats::record_override("comma", self);
        *self = Self {
            physical: Physical {
                kind: Some(BunsetsuKind::Symbol),
                comma: true,
                ..Physical::default()
            },
            ..Self::default()
        };
    }

    pub fn forced_final(&mut self) {
        site_stats::record_override("final", self);
        self.closure = Closure::FinalForced;
    }
}
