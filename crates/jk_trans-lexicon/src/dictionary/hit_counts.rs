use std::cell::RefCell;
use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::DictSide;
use super::hit_fault;

pub(super) const SIDE_ORDER: [DictSide; 2] = [DictSide::Main, DictSide::Gap];
pub(super) const KIND_LABELS: [&str; 5] =
    ["hits", "probes", "key_probes_base", "key_probes_overlay", "collocations"];
const LINE_COUNT_COLUMNS: usize = SIDE_ORDER.len() * KIND_LABELS.len();
const GAP_REPORTED_KEY_LAYER: KeyLayer = KeyLayer::Overlay;

thread_local! {
    static LINE_ORDERS: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
    static LINE_COUNTS: RefCell<[u32; LINE_COUNT_COLUMNS]> =
        const { RefCell::new([0; LINE_COUNT_COLUMNS]) };
    static HIT_FRAMES: RefCell<Vec<Vec<HitRecord>>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HitKind {
    Row { order: u32, usage: RowUse },
    KeyProbe { layer: KeyLayer, index: u32 },
    Collocation { source: u32 },
}

impl HitKind {
    fn label_index(self) -> usize {
        match self {
            Self::Row { usage: RowUse::Hit, .. } => 0,
            Self::Row { usage: RowUse::Probe, .. } => 1,
            Self::KeyProbe { layer: KeyLayer::Base, .. } => 2,
            Self::KeyProbe { layer: KeyLayer::Overlay, .. } => 3,
            Self::Collocation { .. } => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct HitRecord {
    side: DictSide,
    kind: HitKind,
}

impl fmt::Display for HitRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = self.side.label();
        match self.kind {
            HitKind::Row { order, usage } => write!(formatter, "{}:{side}:{order}", usage.label()),
            HitKind::KeyProbe { layer, index } => {
                write!(formatter, "key:{side}:{}:{index}", layer.label())
            }
            HitKind::Collocation { source } => write!(formatter, "coll:{side}:{source}"),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct HitLog(Box<[HitRecord]>);

impl HitLog {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Display for HitLog {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (position, record) in self.0.iter().enumerate() {
            if position > 0 {
                formatter.write_str(",")?;
            }
            write!(formatter, "{record}")?;
        }
        Ok(())
    }
}

pub(super) struct HitFrame {
    depth: usize,
}

impl HitFrame {
    pub(super) fn open() -> Self {
        let depth = HIT_FRAMES.with_borrow_mut(|frames| {
            frames.push(Vec::new());
            frames.len() - 1
        });
        Self { depth }
    }

    pub(super) fn close(self) -> HitLog {
        let closed = HIT_FRAMES.with_borrow_mut(|frames| {
            frames.truncate(self.depth + 1);
            let closed = frames.pop().unwrap_or_default();
            if let Some(parent) = frames.last_mut() {
                parent.extend_from_slice(&closed);
            }
            closed
        });
        HitLog(closed.into_boxed_slice())
    }
}

impl Drop for HitFrame {
    fn drop(&mut self) {
        let _ = HIT_FRAMES.try_with(|frames| {
            if let Ok(mut frames) = frames.try_borrow_mut() {
                frames.truncate(self.depth);
            }
        });
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum RowUse {
    Hit,
    Probe,
}

impl RowUse {
    fn label(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Probe => "probe",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum KeyLayer {
    Base,
    Overlay,
}

impl KeyLayer {
    fn label(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Overlay => "overlay",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CounterShape {
    pub(super) rows: u32,
    pub(super) base_keys: usize,
    pub(super) overlay_keys: usize,
    pub(super) collocation_sources: usize,
}

#[derive(Debug, Default)]
struct RowCounter {
    hits: AtomicU64,
    probes: AtomicU64,
}

#[derive(Debug)]
struct Counters {
    side: DictSide,
    rows: Box<[RowCounter]>,
    base_keys: Box<[AtomicU64]>,
    overlay_keys: Box<[AtomicU64]>,
    collocations: Box<[AtomicU64]>,
    line_counts: AtomicBool,
}

fn zeroed(count: usize) -> Box<[AtomicU64]> {
    (0..count).map(|_| AtomicU64::new(0)).collect()
}

fn counter_at<'a, T>(counters: &'a [T], index: usize, what: &str) -> &'a T {
    counters.get(index).unwrap_or_else(|| {
        panic!("{what} {index} is outside the {} counted by --dict-stats", counters.len())
    })
}

impl Counters {
    fn zeroed(shape: CounterShape, side: DictSide) -> Self {
        Self {
            side,
            rows: (0..shape.rows).map(|_| RowCounter::default()).collect(),
            base_keys: zeroed(shape.base_keys),
            overlay_keys: zeroed(shape.overlay_keys),
            collocations: zeroed(shape.collocation_sources),
            line_counts: AtomicBool::new(false),
        }
    }

    fn keys(&self, layer: KeyLayer) -> &[AtomicU64] {
        match layer {
            KeyLayer::Base => &self.base_keys,
            KeyLayer::Overlay => &self.overlay_keys,
        }
    }

    fn reported_key_layer(&self, stored: KeyLayer) -> KeyLayer {
        match self.side {
            DictSide::Main => stored,
            DictSide::Gap => GAP_REPORTED_KEY_LAYER,
        }
    }

    fn count_in_line(&self, kind: HitKind) {
        if self.line_counts.load(Ordering::Relaxed) {
            let column = self.side as usize * KIND_LABELS.len() + kind.label_index();
            LINE_COUNTS.with_borrow_mut(|counts| counts[column] = counts[column].saturating_add(1));
        }
    }

    fn emit(&self, kind: HitKind, write: impl FnOnce()) {
        let recording = HIT_FRAMES.with_borrow(|frames| !frames.is_empty());
        let dropped = recording && hit_fault::drops();
        if !dropped {
            write();
            self.count_in_line(kind);
        }
        if recording {
            let record = HitRecord { side: self.side, kind };
            HIT_FRAMES.with_borrow_mut(|frames| {
                if let Some(innermost) = frames.last_mut() {
                    innermost.push(record);
                }
            });
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct HitStore {
    counters: OnceLock<Counters>,
    line_scope: AtomicBool,
}

impl Clone for HitStore {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl HitStore {
    pub(super) fn enable(&self, shape: CounterShape, side: DictSide) {
        self.counters.get_or_init(|| Counters::zeroed(shape, side));
    }

    pub(super) fn enable_line_scope(&self, shape: CounterShape) {
        self.enable(shape, DictSide::Main);
        self.line_scope.store(true, Ordering::Relaxed);
    }

    pub(super) fn enable_line_counts(&self, shape: CounterShape, side: DictSide) {
        self.enable(shape, side);
        if let Some(counters) = self.counters.get() {
            counters.line_counts.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn is_enabled(&self) -> bool {
        self.counters.get().is_some()
    }

    fn counts_lines(&self) -> bool {
        self.counters.get().is_some_and(|counters| counters.line_counts.load(Ordering::Relaxed))
    }

    #[inline]
    pub(super) fn record(&self, order: u32, usage: RowUse) {
        let Some(counters) = self.counters.get() else {
            return;
        };
        counters.emit(HitKind::Row { order, usage }, || {
            let row = counter_at(&counters.rows, order as usize, "dictionary row order");
            match usage {
                RowUse::Probe => {
                    row.probes.fetch_add(1, Ordering::Relaxed);
                }
                RowUse::Hit => {
                    row.hits.fetch_add(1, Ordering::Relaxed);
                    if self.line_scope.load(Ordering::Relaxed) {
                        LINE_ORDERS.with_borrow_mut(|orders| orders.push(order));
                    }
                }
            }
        });
    }

    #[inline]
    pub(super) fn record_key_probe(&self, layer: KeyLayer, index: u32) {
        if let Some(counters) = self.counters.get() {
            let reported = counters.reported_key_layer(layer);
            counters.emit(HitKind::KeyProbe { layer: reported, index }, || {
                let counter = counter_at(counters.keys(layer), index as usize, "dictionary key index");
                counter.fetch_add(1, Ordering::Relaxed);
            });
        }
    }

    #[inline]
    pub(super) fn record_collocation(&self, source: u32) {
        if let Some(counters) = self.counters.get() {
            counters.emit(HitKind::Collocation { source }, || {
                let counter = counter_at(&counters.collocations, source as usize, "collocation row id");
                counter.fetch_add(1, Ordering::Relaxed);
            });
        }
    }

    pub(super) fn begin_line(&self) {
        if self.line_scope.load(Ordering::Relaxed) {
            LINE_ORDERS.with_borrow_mut(Vec::clear);
        }
        if self.counts_lines() {
            LINE_COUNTS.with_borrow_mut(|counts| *counts = [0; LINE_COUNT_COLUMNS]);
        }
    }

    pub(super) fn finish_line_counts(&self, consume: impl FnOnce(&[u32])) {
        if self.counts_lines() {
            LINE_COUNTS.with_borrow_mut(|counts| {
                consume(counts);
                *counts = [0; LINE_COUNT_COLUMNS];
            });
        }
    }

    pub(super) fn finish_line(&self, consume: impl FnOnce(&[u32])) {
        if self.line_scope.load(Ordering::Relaxed) {
            LINE_ORDERS.with_borrow_mut(|orders| {
                orders.sort_unstable();
                orders.dedup();
                consume(orders);
                orders.clear();
            });
        }
    }

    fn row_counter(&self, order: u32) -> Option<&RowCounter> {
        self.counters.get().map(|counters| counter_at(&counters.rows, order as usize, "row order"))
    }

    pub(super) fn hits(&self, order: u32) -> u64 {
        self.row_counter(order).map_or(0, |row| row.hits.load(Ordering::Relaxed))
    }

    pub(super) fn probes(&self, order: u32) -> u64 {
        self.row_counter(order).map_or(0, |row| row.probes.load(Ordering::Relaxed))
    }

    pub(super) fn key_probes(&self, layer: KeyLayer, index: u32) -> u64 {
        self.counters.get().map_or(0, |counters| {
            counter_at(counters.keys(layer), index as usize, "key index").load(Ordering::Relaxed)
        })
    }

    pub(super) fn collocation_hits(&self, source: u32) -> u64 {
        self.counters.get().map_or(0, |counters| {
            counter_at(&counters.collocations, source as usize, "collocation row id")
                .load(Ordering::Relaxed)
        })
    }
}
