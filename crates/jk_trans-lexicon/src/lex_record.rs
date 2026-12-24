use std::cell::Cell;
use std::fmt::{self, Display};
use std::panic::Location;
use std::sync::Arc;

use crate::conjugate::LexVia;
use crate::dictionary::{DictSide, EntryRef, RowHandle};

thread_local! {
    static RECORDING: Cell<Recording> = const { Cell::new(Recording::Off) };
    static REWRITE_RULE: Cell<RewriteRule> = const { Cell::new(RewriteRule::UNLABELED) };
}

const RUST_SITE_STAGE: &str = "rust";

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum Recording {
    #[default]
    Off,
    Ranges,
    Full,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RewriteRule {
    pub stage: &'static str,
    pub label: &'static str,
    pub line: u32,
}

impl RewriteRule {
    pub const UNLABELED: Self = Self { stage: "", label: "", line: 0 };
    pub const DIRECT_WRITE: Self = Self { stage: "untracked", label: "direct_write", line: 0 };

    pub fn is_labeled(self) -> bool {
        !self.label.is_empty()
    }

    fn at_site(site: &'static Location<'static>) -> Self {
        Self { stage: RUST_SITE_STAGE, label: site.file(), line: site.line() }
    }
}

pub struct RewriteRuleScope {
    previous: RewriteRule,
}

impl RewriteRuleScope {
    pub fn enter(stage: &'static str, label: &'static str) -> Option<Self> {
        gloss_sites_recording()
            .then(|| Self { previous: REWRITE_RULE.with(|cell| cell.replace(RewriteRule { stage, label, line: 0 })) })
    }
}

impl Drop for RewriteRuleScope {
    fn drop(&mut self) {
        REWRITE_RULE.with(|cell| cell.set(self.previous));
    }
}

pub struct GlossSitesScope {
    previous: Recording,
}

impl GlossSitesScope {
    pub fn enter(recording: Recording) -> Self {
        Self { previous: RECORDING.with(|cell| cell.replace(recording)) }
    }
}

impl Drop for GlossSitesScope {
    fn drop(&mut self) {
        RECORDING.with(|cell| cell.set(self.previous));
    }
}

pub fn recording() -> Recording {
    RECORDING.with(Cell::get)
}

pub fn gloss_sites_recording() -> bool {
    recording() == Recording::Full
}

pub fn ranges_recording() -> bool {
    RECORDING.with(Cell::get) != Recording::Off
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::Display)]
#[repr(u8)]
pub enum SelectStage {
    #[strum(serialize = "nominal.word")]
    NominalWord,
    #[strum(serialize = "nominal.built")]
    NominalBuilt,
    #[strum(serialize = "predicate.stem")]
    PredicateStem,
    #[strum(serialize = "predicate.collocation")]
    Collocation,
    #[strum(serialize = "fallback.sino")]
    FallbackSino,
    #[strum(serialize = "fallback.kana")]
    FallbackKana,
    #[strum(serialize = "fallback.unknown")]
    FallbackUnknown,
    #[strum(serialize = "fallback.residual")]
    FallbackResidual,
    #[strum(serialize = "node.text")]
    NodeText,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LexRow {
    Main(RowHandle),
    Gap(RowHandle),
    None,
}

impl LexRow {
    pub fn handle(self) -> Option<RowHandle> {
        match self {
            Self::Main(row) | Self::Gap(row) => Some(row),
            Self::None => None,
        }
    }

    pub fn of_entry(row: Option<RowHandle>) -> Self {
        match row {
            Some(row) if row.side() == DictSide::Gap => Self::Gap(row),
            Some(row) => Self::Main(row),
            None => Self::None,
        }
    }
}

impl Display for LexRow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Main(row) | Self::Gap(row) => {
                write!(formatter, "{}:{}:{}", row.side().label(), row.layer().label(), row.order())
            }
            Self::None => formatter.write_str("-"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TraceCoord {
    Chars { start: u32, end: u32 },
    Ambiguous,
    Discontinuous,
    Grammar { start: u32, end: u32 },
    Unlocated,
}

impl Display for TraceCoord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Chars { start, end } => write!(formatter, "{start}..{end}"),
            Self::Ambiguous => formatter.write_str("amb"),
            Self::Discontinuous => formatter.write_str("disc"),
            Self::Grammar { start, end } => write!(formatter, "g{start}..{end}"),
            Self::Unlocated => formatter.write_str("-"),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupRole {
    Kept,
    Split,
    Merged,
}

impl GroupRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Kept => "kept",
            Self::Split => "split",
            Self::Merged => "merged",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GroupRef {
    pub id: u32,
    pub role: GroupRole,
}

impl GroupRef {
    pub fn merged(id: u32) -> Self {
        Self { id, role: GroupRole::Merged }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GlossOrigin {
    pub rule: &'static str,
    pub lemma: Option<Arc<str>>,
    pub via: Option<LexVia>,
    pub text_origin: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlossRewrite {
    pub rule: RewriteRule,
    pub gloss: Arc<str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LexRecord {
    pub stage: SelectStage,
    pub row: LexRow,
    pub gloss: Arc<str>,
    pub base_gloss: Option<Arc<str>>,
    pub run: TraceCoord,
    pub owner: TraceCoord,
    pub group: Option<GroupRef>,
    pub origin: GlossOrigin,
    pub rewrites: Vec<GlossRewrite>,
}

impl LexRecord {
    pub fn of_entry(
        stage: SelectStage,
        entry: &EntryRef<'_>,
        gloss: &str,
        group: Option<GroupRef>,
    ) -> Self {
        Self {
            stage,
            row: LexRow::of_entry(entry.row),
            gloss: gloss.into(),
            base_gloss: (entry.korean != gloss).then(|| entry.korean.into()),
            run: TraceCoord::Unlocated,
            owner: TraceCoord::Unlocated,
            group,
            origin: GlossOrigin::default(),
            rewrites: Vec::new(),
        }
    }

    pub fn of_row(stage: SelectStage, row: Option<RowHandle>, gloss: &str) -> Self {
        Self { row: LexRow::of_entry(row), ..Self::synthesized(stage, gloss) }
    }

    pub fn synthesized(stage: SelectStage, gloss: &str) -> Self {
        Self {
            stage,
            row: LexRow::None,
            gloss: gloss.into(),
            base_gloss: None,
            run: TraceCoord::Unlocated,
            owner: TraceCoord::Unlocated,
            group: None,
            origin: GlossOrigin::default(),
            rewrites: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LexTrace {
    pub records: Vec<LexRecord>,
    pub rewrites: Vec<GlossRewrite>,
    pub read: Option<Arc<str>>,
}

pub struct BornRecord {
    pub origin: GlossOrigin,
    pub synthesized: LexRecord,
    pub final_gloss: Option<Arc<str>>,
}

impl LexTrace {
    pub fn into_records(self, born: BornRecord) -> Vec<LexRecord> {
        let BornRecord { origin, synthesized, final_gloss } = born;
        let Self { mut records, rewrites, .. } = self;
        if records.is_empty() {
            records.push(synthesized);
        }
        for record in &mut records {
            record.origin.clone_from(&origin);
            record.rewrites.clone_from(&rewrites);
            if let Some(gloss) = final_gloss.as_ref().filter(|gloss| **gloss != record.gloss) {
                let previous = std::mem::replace(&mut record.gloss, gloss.clone());
                record.base_gloss.get_or_insert(previous);
                record.rewrites.push(GlossRewrite { rule: RewriteRule::DIRECT_WRITE, gloss: gloss.clone() });
            }
        }
        records
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[allow(clippy::box_collection, reason = "the carrier field is one pointer wide while recording is off")]
pub struct LexRecords(Option<Box<LexTrace>>);

impl LexRecords {
    pub fn push(&mut self, record: impl FnOnce() -> LexRecord) {
        if gloss_sites_recording() {
            let trace = self.0.get_or_insert_with(Box::default);
            trace.records.push(record());
        }
    }

    pub fn take(&mut self) -> LexTrace {
        self.0.as_deref_mut().map_or_else(LexTrace::default, |trace| LexTrace {
            records: std::mem::take(&mut trace.records),
            rewrites: std::mem::take(&mut trace.rewrites),
            read: None,
        })
    }

    pub fn note_read(&mut self, read: impl FnOnce() -> Arc<str>) {
        if ranges_recording() {
            self.0.get_or_insert_with(Box::default).read = Some(read());
        }
    }

    pub fn extend_read<'a>(&mut self, more: impl FnOnce() -> std::borrow::Cow<'a, str>) {
        if ranges_recording()
            && let Some(read) = self.0.as_mut().and_then(|record| record.read.as_mut())
        {
            *read = [read.as_ref(), more().as_ref()].concat().into();
        }
    }

    pub fn read(&self) -> Option<&Arc<str>> {
        self.0.as_deref()?.read.as_ref()
    }

    #[track_caller]
    pub fn rewrite_gloss(&mut self, gloss: &str) {
        if !gloss_sites_recording() {
            return;
        }
        let scoped = REWRITE_RULE.with(Cell::get);
        let rule = if scoped.is_labeled() { scoped } else { RewriteRule::at_site(Location::caller()) };
        let trace = self.0.get_or_insert_with(Box::default);
        trace.rewrites.push(GlossRewrite { rule, gloss: gloss.into() });
        if let [only] = trace.records.as_mut_slice() {
            let previous = std::mem::replace(&mut only.gloss, gloss.into());
            only.base_gloss.get_or_insert(previous);
        }
    }
}
