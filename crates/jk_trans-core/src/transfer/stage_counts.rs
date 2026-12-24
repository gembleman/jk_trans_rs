use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::mem::size_of;
use std::sync::Mutex;

use crate::analysis::RetryRewrites;
use crate::effects::{self, Effect, boundary};
use crate::token::Token;
use crate::transfer::bunsetsu::Bunsetsu;
use crate::transfer::normalize::NormalizedToken;

pub const NOMINAL_MEMBER: &str = "nominal_member";
pub const NOMINAL_GUARD_REJECT: &str = "nominal_guard_reject";
pub const PRED_VISIT: &str = "pred_visit";
pub const PRED_RUN: &str = "pred_run";
pub const PRED_NO_GUARD: &str = "pred_no_guard";
pub const CHAIN_SITE: &str = "chain_site";
pub const FIXED_PHRASE_RUN: &str = "fixed_phrase_run";
pub const FIXED_PHRASE_SKIP_HIT: &str = "fixed_phrase_skip_hit";
pub const PLANNER_MEMBER: &str = "planner_member";
pub const GENERATE_ROW: &str = "generate_row";
pub const GENERATE_COMMIT: &str = "generate_commit";
pub const GENERATE_LEFT: &str = "generate_left";

const LINE_COUNT_KINDS: usize = 8;
const HEAD_CHARS: usize = 16;

#[derive(Clone, Copy)]
pub enum LineCount {
    BranchTreeBuild,
    SegmentRun,
    ThroughHost,
    SegmentCopied,
    TranslateDocument,
    PlanDocument,
    RebuildDocument,
    RebuildSameRewrites,
}

impl LineCount {
    const ALL: [LineCount; LINE_COUNT_KINDS] = [
        LineCount::BranchTreeBuild,
        LineCount::SegmentRun,
        LineCount::ThroughHost,
        LineCount::SegmentCopied,
        LineCount::TranslateDocument,
        LineCount::PlanDocument,
        LineCount::RebuildDocument,
        LineCount::RebuildSameRewrites,
    ];

    fn name(self) -> &'static str {
        match self {
            LineCount::BranchTreeBuild => "branch_tree_build",
            LineCount::SegmentRun => "segment_run",
            LineCount::ThroughHost => "through_host",
            LineCount::SegmentCopied => "segment_copied",
            LineCount::TranslateDocument => "translate_document",
            LineCount::PlanDocument => "plan_document",
            LineCount::RebuildDocument => "rebuild_document",
            LineCount::RebuildSameRewrites => "rebuild_same_rewrites",
        }
    }
}

thread_local! {
    static LINE_COUNTS: Cell<[u64; LINE_COUNT_KINDS]> = const { Cell::new([0; LINE_COUNT_KINDS]) };
    static LINE_REWRITES: RefCell<Vec<RetryRewrites>> = const { RefCell::new(Vec::new()) };
}

#[derive(Default)]
struct LineTotal {
    lines: u64,
    head: String,
    counts: [u64; LINE_COUNT_KINDS],
}

static LINE_TOTALS: Mutex<BTreeMap<(usize, u64), LineTotal>> = Mutex::new(BTreeMap::new());

#[inline]
pub fn enabled() -> bool {
    crate::runtime_env::stage_counts()
}

#[inline(always)]
pub fn record(kind: &'static str, name: impl FnOnce() -> String, hit: bool) {
    if enabled() {
        tally(kind, name, hit);
    }
}

#[cold]
#[inline(never)]
fn tally(kind: &'static str, name: impl FnOnce() -> String, hit: bool) {
    effects::emit(Effect::StageTally { kind, name: name().into_boxed_str(), hit });
}

pub fn begin_line() {
    if enabled() {
        LINE_COUNTS.with(|counts| counts.set([0; LINE_COUNT_KINDS]));
        LINE_REWRITES.with(|seen| seen.borrow_mut().clear());
    }
}

pub fn count(kind: LineCount, amount: usize) {
    if enabled() {
        LINE_COUNTS.with(|counts| {
            let mut values = counts.get();
            values[kind as usize] += amount as u64;
            counts.set(values);
        });
    }
}

pub fn count_rebuild(rewrites: RetryRewrites) {
    if !enabled() {
        return;
    }
    count(LineCount::RebuildDocument, 1);
    LINE_REWRITES.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.contains(&rewrites) {
            count(LineCount::RebuildSameRewrites, 1);
        } else {
            seen.push(rewrites);
        }
    });
}

pub fn line_counts() -> Option<[u64; LINE_COUNT_KINDS]> {
    enabled().then(|| LINE_COUNTS.with(Cell::get))
}

pub fn line_count_names() -> Vec<&'static str> {
    LineCount::ALL.iter().map(|kind| kind.name()).collect()
}

pub fn end_line(source: &str) {
    if !enabled() {
        return;
    }
    let counts = LINE_COUNTS.with(Cell::get);
    let mut totals = LINE_TOTALS.lock().expect("the stage_counts total is not poisoned");
    let total = totals.entry((source.chars().count(), source_hash(source))).or_insert_with(|| {
        let head: String = source.chars().take(HEAD_CHARS).collect();
        LineTotal { lines: 0, head: format!("{head:?}"), counts: [0; LINE_COUNT_KINDS] }
    });
    total.lines += 1;
    for (sum, value) in total.counts.iter_mut().zip(counts) {
        *sum += value;
    }
}

fn source_hash(source: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    source.hash(&mut hasher);
    hasher.finish()
}

pub fn report() {
    if !enabled() {
        return;
    }
    boundary::read_stage_tally(|tally| {
        eprintln!("kind\tname\ttries\thits");
        for ((kind, name), (tries, hits)) in tally.iter() {
            eprintln!("{kind}\t{name}\t{tries}\t{hits}");
        }
    });
    report_lines();
    eprintln!("size\tToken\t{}", size_of::<Token>());
    eprintln!("size\tBunsetsu\t{}", size_of::<Bunsetsu>());
    eprintln!("size\tNormalizedToken\t{}", size_of::<NormalizedToken>());
}

fn report_lines() {
    let totals = LINE_TOTALS.lock().expect("the stage_counts total is not poisoned");
    let names = line_count_names();
    eprintln!("line\tchars\thash\tlines\thead\t{}", names.join("\t"));
    for ((chars, hash), total) in totals.iter() {
        let values: Vec<String> = total.counts.iter().map(u64::to_string).collect();
        eprintln!(
            "line\t{chars}\t{hash:016x}\t{}\t{}\t{}",
            total.lines,
            total.head,
            values.join("\t")
        );
    }
}
