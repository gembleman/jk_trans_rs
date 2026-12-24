use crate::token::pos;
use std::cell::{Cell, RefCell};

use super::node_state::FailureType;
use super::normalize::NormalizedSpan;
use crate::Token;
use crate::effects::{self, NoStore};

#[derive(Clone, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum FailReason {
    Lexical,
    Unsupported { cursor: usize, token: String },
    Refused { matcher: &'static str, cursor: usize },
    Unfinished { cursor: usize, last: String },
    Unread { surfaces: Vec<String> },
    Remainder { rule: &'static str, surfaces: Vec<String> },
    Other,
}

impl FailReason {
    pub fn detail(&self) -> String {
        match self {
            Self::Lexical | Self::Other => String::new(),
            Self::Unsupported { token, .. } => token.clone(),
            Self::Refused { matcher, cursor } => format!("{matcher}@{cursor}"),
            Self::Unfinished { last, .. } => last.clone(),
            Self::Unread { surfaces } => surfaces.join(" "),
            Self::Remainder { rule, surfaces } => format!("{rule}@{}", surfaces.join(" ")),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Partial {
    pub stem: crate::conjugate::Stem,
    pub polarity: crate::transfer::inflection::Polarity,
    pub tense: crate::transfer::inflection::Tense,
    pub polite: bool,
    pub cursor: usize,
    pub rest: Vec<String>,
}

impl Partial {
    pub fn trace_line(&self, start: usize, end: usize) -> String {
        use crate::transfer::ir::FrameEnding;
        use crate::transfer::inflection::{Inflection, InflectionRole, Polarity, Register, Tense, realize};
        use crate::transfer::ir::{self, Rel};
        let make = |ending: FrameEnding| Inflection {
            polarity: self.polarity,
            tense: self.tense,
            polite: self.polite,
            ending,
            rule_id: "partial",
            role: InflectionRole::Plain,
            past_korean_only: false,
            past_folded_into_adnominal: false,
            completion_left_unread: false,
            negated_teiru: None,
        };
        let register = if self.polite { Register::Haeyo } else { Register::Plain };
        let realize_or_question = |ending: FrameEnding| {
            match realize(&self.stem, &make(ending), register) {
                Some(text) if !text.is_empty() => text,
                _ => "?".to_owned(),
            }
        };
        format!(
            "#partial {start}..{end} cursor={} neg={} past={} polite={} rest={} => {} | {} | {}",
            self.cursor,
            u8::from(self.polarity == Polarity::Negative),
            u8::from(self.tense == Tense::Past),
            u8::from(self.polite),
            self.rest.join(" "),
            realize_or_question(FrameEnding::DECLARATIVE),
            realize_or_question(FrameEnding::ADNOMINAL),
            realize_or_question(ir::relation(Rel::And)),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordMode {
    Off,
    KindOnly,
    Full,
}

thread_local! {
    static MODE: Cell<RecordMode> = const { Cell::new(RecordMode::Off) };
    static LAST: RefCell<Option<FailReason>> = const { RefCell::new(None) };
    static PARTIAL: RefCell<Option<Partial>> = const { RefCell::new(None) };
    static KIND: Cell<Option<FailureType>> = const { Cell::new(None) };
}

fn holds_state() -> bool {
    KIND.with(Cell::get).is_some()
        || LAST.with(|cell| cell.borrow().is_some())
        || PARTIAL.with(|cell| cell.borrow().is_some())
}

fn mark_store_use() {
    if mode() != RecordMode::Off || holds_state() {
        effects::unmodelled(NoStore::FAIL_REASON);
    }
}

pub fn set_mode(mode: RecordMode) {
    MODE.with(|cell| cell.set(mode));
}

pub fn mode() -> RecordMode {
    MODE.with(Cell::get)
}

fn full() -> bool {
    mode() == RecordMode::Full
}

pub fn clear() {
    mark_store_use();
    if mode() != RecordMode::Off {
        KIND.with(|cell| cell.set(None));
    }
    if full() {
        LAST.with(|cell| *cell.borrow_mut() = None);
        PARTIAL.with(|cell| *cell.borrow_mut() = None);
    }
}

pub fn note_partial(make: impl FnOnce() -> Partial) {
    mark_store_use();
    if full() {
        let partial = make();
        PARTIAL.with(|cell| *cell.borrow_mut() = Some(partial));
    }
}

pub fn take_partial() -> Option<Partial> {
    mark_store_use();
    if full() { PARTIAL.with(|cell| cell.borrow_mut().take()) } else { None }
}

pub fn note(kind: FailureType, make: impl FnOnce() -> FailReason) {
    mark_store_use();
    if mode() != RecordMode::Off {
        KIND.with(|cell| cell.set(Some(kind)));
    }
    if full() {
        let reason = make();
        LAST.with(|cell| *cell.borrow_mut() = Some(reason));
        PARTIAL.with(|cell| *cell.borrow_mut() = None);
    }
}

pub fn take() -> Option<FailReason> {
    mark_store_use();
    if full() { LAST.with(|cell| cell.borrow_mut().take()) } else { None }
}

pub fn take_kind() -> Option<FailureType> {
    mark_store_use();
    KIND.with(Cell::take)
}

pub struct FailSnapshot {
    last: Option<FailReason>,
    partial: Option<Partial>,
    kind: Option<FailureType>,
}

pub fn snapshot() -> FailSnapshot {
    mark_store_use();
    FailSnapshot {
        last: LAST.with(|cell| cell.borrow().clone()),
        partial: PARTIAL.with(|cell| cell.borrow().clone()),
        kind: KIND.with(Cell::get),
    }
}

pub fn restore(snapshot: FailSnapshot) {
    mark_store_use();
    if snapshot.last.is_some() || snapshot.partial.is_some() || snapshot.kind.is_some() {
        effects::unmodelled(NoStore::FAIL_REASON);
    }
    LAST.with(|cell| *cell.borrow_mut() = snapshot.last);
    PARTIAL.with(|cell| *cell.borrow_mut() = snapshot.partial);
    KIND.with(|cell| cell.set(snapshot.kind));
}

pub fn token_label(token: &Token) -> String {
    format!("{}/{}/{}", token.surface, token.pos, token.form)
}

pub fn analysis_suspect(tokens: &[Token], span: &NormalizedSpan) -> bool {
    tokens[span.start..span.end].iter().any(|token| {
        if token.is(pos::SUPPLEMENTARY_SYMBOL) {
            return true;
        }
        token.kana.is_empty()
            && token.goshu.is_empty()
            && !token.is(pos::SYMBOL)
            && !token.is(pos::PARTICLE)
            && !token.is(pos::AUX_VERB)
    })
}
