use std::cell::{Cell, RefCell};
use std::fmt::{self, Display, Write as _};

const MAX_RECORDS: usize = 2048;
const MAX_BYTES: usize = 256 * 1024;
const SUMMARY_RESERVE_RECORDS: usize = 1;
const SUMMARY_RESERVE_BYTES: usize = 512;
const UNAVAILABLE: &str = "-";
const LINE_SLOT_HEAD: &str = "#pat\tv=1\tline=";

thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static SESSION: RefCell<Option<Session>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Phase {
    Repair,
    Branch,
    Scan,
    Merge,
    Interpret,
    Realize,
    Retry,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum Outcome {
    Hit,
    Miss,
    Veto,
    Selected,
    Rejected,
    Confirmed,
    Failed,
    Adopted,
    Reverted,
    Blocked,
    Fallback,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AttemptId(u32);

impl AttemptId {
    pub const ROOT: Self = Self(0);
}

impl Display for AttemptId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

struct Session {
    records: Vec<String>,
    bytes: usize,
    omitted: usize,
    next_sequence: u32,
    next_attempt: u32,
    next_scope: u32,
    active_attempt: u32,
    active_scope: u32,
    translated: u32,
    retained_attempts: Vec<u32>,
    suspended: u32,
}

struct Slot {
    sequence: u32,
    attempt: u32,
    scope: u32,
}

impl Session {
    fn new() -> Self {
        Self {
            records: Vec::new(),
            bytes: 0,
            omitted: 0,
            next_sequence: 0,
            next_attempt: 0,
            next_scope: 0,
            active_attempt: 0,
            active_scope: 0,
            translated: 0,
            retained_attempts: Vec::new(),
            suspended: 0,
        }
    }

    fn is_full(&self) -> bool {
        self.records.len() + SUMMARY_RESERVE_RECORDS >= MAX_RECORDS
            || self.bytes + SUMMARY_RESERVE_BYTES >= MAX_BYTES
    }

    fn next_slot(&mut self) -> Option<Slot> {
        self.next_sequence += 1;
        if self.is_full() {
            self.omitted += 1;
            return None;
        }
        Some(Slot {
            sequence: self.next_sequence,
            attempt: self.active_attempt,
            scope: self.active_scope,
        })
    }

    fn store(&mut self, rendered: String) {
        if self.bytes + rendered.len() + SUMMARY_RESERVE_BYTES >= MAX_BYTES {
            self.omitted += 1;
            self.bytes = MAX_BYTES;
            return;
        }
        self.bytes += rendered.len();
        self.records.push(rendered);
    }

    fn summary(&mut self) -> Option<String> {
        if self.omitted == 0 {
            return None;
        }
        self.next_sequence += 1;
        let slot = Slot {
            sequence: self.next_sequence,
            attempt: self.active_attempt,
            scope: self.active_scope,
        };
        let mut record = Record::new();
        record
            .phase(Phase::Retry)
            .event("summary")
            .number("truncated", 1)
            .number("omitted", self.omitted);
        Some(record.render(&slot))
    }

    fn into_records(mut self) -> Vec<String> {
        let summary = self.summary();
        self.records.extend(summary);
        self.records
    }
}

fn sync_enabled(session: &Option<Session>) {
    ENABLED.set(session.as_ref().is_some_and(|session| session.suspended == 0));
}

fn with_session<T>(operate: impl FnOnce(&mut Session) -> T) -> Option<T> {
    SESSION.with(|cell| cell.borrow_mut().as_mut().map(operate))
}

pub fn enabled() -> bool {
    ENABLED.get()
}

pub struct LineGuard {
    previous: Option<Session>,
    restored: bool,
}

impl LineGuard {
    fn restore(&mut self) -> Option<Session> {
        self.restored = true;
        let previous = self.previous.take();
        SESSION.with(|cell| {
            let mut slot = cell.borrow_mut();
            let current = std::mem::replace(&mut *slot, previous);
            sync_enabled(&slot);
            current
        })
    }
}

impl Drop for LineGuard {
    fn drop(&mut self) {
        if !self.restored {
            self.restore();
        }
    }
}

pub fn begin_line() -> LineGuard {
    let previous = SESSION.with(|cell| cell.replace(Some(Session::new())));
    ENABLED.set(true);
    LineGuard { previous, restored: false }
}

pub fn finish_line(mut guard: LineGuard, output: &mut Vec<String>) {
    if let Some(session) = guard.restore() {
        output.extend(session.into_records());
    }
}

pub fn split_line_slot(record: &str) -> Option<(&str, &str)> {
    record.starts_with(LINE_SLOT_HEAD).then(|| record.split_at(LINE_SLOT_HEAD.len()))
}

pub struct AttemptGuard {
    previous: Option<u32>,
    id: AttemptId,
}

impl AttemptGuard {
    pub fn id(&self) -> AttemptId {
        self.id
    }
}

impl Drop for AttemptGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.previous {
            with_session(|session| session.active_attempt = previous);
        }
    }
}

pub fn begin_attempt(kind: &str) -> AttemptGuard {
    if !enabled() {
        return AttemptGuard { previous: None, id: AttemptId::ROOT };
    }
    let opened = with_session(|session| {
        session.next_attempt += 1;
        let id = session.next_attempt;
        (std::mem::replace(&mut session.active_attempt, id), id)
    });
    let Some((previous, id)) = opened else {
        return AttemptGuard { previous: None, id: AttemptId::ROOT };
    };
    record(|record| {
        record
            .phase(Phase::Retry)
            .event("attempt")
            .text("kind", kind)
            .attempt("parent", AttemptId(previous));
    });
    AttemptGuard { previous: Some(previous), id: AttemptId(id) }
}

pub struct TokenScopeGuard {
    previous: Option<u32>,
}

impl Drop for TokenScopeGuard {
    fn drop(&mut self) {
        if let Some(previous) = self.previous {
            with_session(|session| session.active_scope = previous);
        }
    }
}

pub fn begin_token_scope(kind: &str) -> TokenScopeGuard {
    if !enabled() {
        return TokenScopeGuard { previous: None };
    }
    let opened = with_session(|session| {
        session.next_scope += 1;
        let id = session.next_scope;
        (std::mem::replace(&mut session.active_scope, id), id)
    });
    let Some((previous, _)) = opened else {
        return TokenScopeGuard { previous: None };
    };
    record(|record| {
        record
            .phase(Phase::Repair)
            .event("scope")
            .text("kind", kind)
            .number("parent", previous as usize);
    });
    TokenScopeGuard { previous: Some(previous) }
}

pub struct SuspendGuard {
    live: bool,
}

impl Drop for SuspendGuard {
    fn drop(&mut self) {
        if self.live {
            SESSION.with(|cell| {
                let mut slot = cell.borrow_mut();
                if let Some(session) = slot.as_mut() {
                    session.suspended -= 1;
                }
                sync_enabled(&slot);
            });
        }
    }
}

pub fn suspend() -> SuspendGuard {
    if !enabled() {
        return SuspendGuard { live: false };
    }
    SESSION.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(session) = slot.as_mut() {
            session.suspended += 1;
        }
        sync_enabled(&slot);
    });
    SuspendGuard { live: true }
}

pub fn settle_translation(attempt: AttemptId) {
    if enabled() {
        with_session(|session| session.translated = attempt.0);
    }
}

pub fn translated_attempt() -> AttemptId {
    if !enabled() {
        return AttemptId::ROOT;
    }
    AttemptId(with_session(|session| session.translated).unwrap_or_default())
}

pub fn retain_first_attempt() {
    if enabled() {
        with_session(|session| session.retained_attempts = vec![session.translated]);
    }
}

pub fn surviving_attempt() -> AttemptId {
    if !enabled() {
        return AttemptId::ROOT;
    }
    let surviving = with_session(|session| session.retained_attempts.last().copied());
    AttemptId(surviving.flatten().unwrap_or_default())
}

pub fn adopt_attempt(attempt: AttemptId) {
    if enabled() {
        with_session(|session| session.retained_attempts.push(attempt.0));
    }
}

pub fn revert_adoptions<'a>(adoptions_kept: usize, labels: impl Iterator<Item = &'a str>) {
    if !enabled() {
        return;
    }
    let dropped = with_session(|session| {
        let first_dropped = (adoptions_kept + 1).min(session.retained_attempts.len());
        session.retained_attempts.split_off(first_dropped)
    })
    .unwrap_or_default();
    let survivor = surviving_attempt();
    for (attempt, label) in dropped.into_iter().zip(labels) {
        record_retry(label, Outcome::Reverted, "adoption_reverted", survivor, AttemptId(attempt));
    }
}

pub fn record_retry(
    pass: &str,
    outcome: Outcome,
    reason: &str,
    first: AttemptId,
    second: AttemptId,
) {
    record(|record| {
        record
            .phase(Phase::Retry)
            .event("retry")
            .text("pass", pass)
            .result(outcome)
            .reason(reason)
            .attempt("first", first)
            .attempt("second", second);
    });
}

pub fn record(build: impl FnOnce(&mut Record)) {
    if !enabled() {
        return;
    }
    let Some(Some(slot)) = with_session(Session::next_slot) else {
        return;
    };
    let mut record = Record::new();
    build(&mut record);
    let rendered = record.render(&slot);
    with_session(|session| session.store(rendered));
}

pub struct Record {
    phase: Option<Phase>,
    event: String,
    fields: String,
}

struct Escaped<'a>(&'a mut String);

impl fmt::Write for Escaped<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for character in text.chars() {
            match character {
                '\\' => self.0.push_str("\\\\"),
                '\t' => self.0.push_str("\\t"),
                '\r' => self.0.push_str("\\r"),
                '\n' => self.0.push_str("\\n"),
                other => self.0.push(other),
            }
        }
        Ok(())
    }
}

impl Record {
    fn new() -> Self {
        Self { phase: None, event: String::new(), fields: String::new() }
    }

    fn render(&self, slot: &Slot) -> String {
        let phase = self.phase.map_or(UNAVAILABLE, <&str>::from);
        let event = if self.event.is_empty() { UNAVAILABLE } else { &self.event };
        let mut rendered = String::with_capacity(96 + self.event.len() + self.fields.len());
        let _ = write!(
            rendered,
            "{LINE_SLOT_HEAD}\tseq={}\tattempt={}\tscope={}\tphase={phase}\tevent=",
            slot.sequence, slot.attempt, slot.scope
        );
        rendered.push_str(event);
        rendered.push_str(&self.fields);
        rendered
    }

    fn key(&mut self, key: &str) {
        self.fields.push('\t');
        self.fields.push_str(key);
        self.fields.push('=');
    }

    pub fn phase(&mut self, phase: Phase) -> &mut Self {
        self.phase = Some(phase);
        self
    }

    pub fn event(&mut self, event: &str) -> &mut Self {
        self.event.clear();
        let _ = Escaped(&mut self.event).write_str(event);
        self
    }

    pub fn result(&mut self, outcome: Outcome) -> &mut Self {
        self.text("result", outcome.into())
    }

    pub fn reason(&mut self, reason: &str) -> &mut Self {
        self.text("reason", reason)
    }

    pub fn text(&mut self, key: &str, value: &str) -> &mut Self {
        self.display(key, value)
    }

    pub fn display(&mut self, key: &str, value: impl Display) -> &mut Self {
        self.key(key);
        let _ = write!(Escaped(&mut self.fields), "{value}");
        self
    }

    pub fn number(&mut self, key: &str, value: usize) -> &mut Self {
        self.key(key);
        let _ = write!(self.fields, "{value}");
        self
    }

    pub fn attempt(&mut self, key: &str, attempt: AttemptId) -> &mut Self {
        self.number(key, attempt.0 as usize)
    }

    pub fn unavailable(&mut self, key: &str) -> &mut Self {
        self.text(key, UNAVAILABLE)
    }

    pub fn interval(&mut self, key: &str, start: usize, end: usize) -> &mut Self {
        self.intervals(key, std::iter::once((start, end)))
    }

    pub fn intervals(
        &mut self,
        key: &str,
        ranges: impl IntoIterator<Item = (usize, usize)>,
    ) -> &mut Self {
        self.key(key);
        let mut any = false;
        for (start, end) in ranges {
            if any {
                self.fields.push(',');
            }
            any = true;
            let _ = write!(self.fields, "{start}..{end}");
        }
        if !any {
            self.fields.push_str(UNAVAILABLE);
        }
        self
    }
}
