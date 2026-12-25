use std::marker::PhantomData;
use std::ops::{Deref, RangeInclusive};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use jk_trans_rules_ir::fact_ir as fact;
use jk_trans_rules_ir::fact_ir::{Dir, MAX_LAZY_FACTS, NativeRead, OVERRIDE_VALUE_BIT, ScanResult, TokAll, TokTest};
use jk_trans_rules_ir::limits::MAX_WALK_RULES;

use super::symbol_mask::SymbolMask;
use super::*;
use crate::rules_data::baked_rules_data;
use crate::transfer::benefactive_frame::{MorauBinding, MorauVoice, morau_bindings};
use crate::transfer::rule_fault;
use crate::transfer::rules_loaded;
use crate::transfer::table_eval::cond_hit;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/context_facts.rs"));

const UNKNOWN: u8 = 0;
const CODE_BASE: u8 = 1;
const MAX_ENUM_ORDINAL: usize = jk_trans_rules_ir::fact_ir::MAX_ENUM_VARIANTS;
const MAX_CODE: u8 = MAX_ENUM_ORDINAL as u8 + CODE_BASE;
const IN_PROGRESS: u8 = u8::MAX;
const SEG_IN_PROGRESS: u32 = u32::MAX;
const NO_NATIVE: u32 = 0;
const BYPASS_TRIPPED: u32 = u32::MAX;
const _: () = assert!(MAX_CODE < IN_PROGRESS);
const _: () = assert!(MAX_WALK_RULES <= u64::BITS as usize);
const ABSENT_ORDINAL: u8 = 0;
const SEG_UNKNOWN: u32 = 0;
const SEG_NONE: u32 = 1;
const SEG_BASE: u32 = 2;
const LINE_INDEX: usize = 0;
const WALK_UNKNOWN: u32 = 0;
const WALK_STOPPED: u32 = 1;
const WALK_EXHAUSTED: u32 = 2;
const WALK_FOUND_BASE: u32 = 3;

pub trait FactEnum: Copy {
    fn from_ordinal(ordinal: u8) -> Self;
    fn ordinal(self) -> u8;
}

fn optional_ordinal<E: FactEnum>(value: Option<E>) -> u8 {
    value.map_or(ABSENT_ORDINAL, |value| value.ordinal() + 1)
}

fn optional_value<E: FactEnum>(ordinal: u8) -> Option<E> {
    ordinal.checked_sub(1).map(E::from_ordinal)
}

#[derive(Clone, Copy)]
pub(super) struct BoolFact(ContextFact);

#[derive(Clone, Copy)]
pub(super) struct SegFact(ContextFact);

#[derive(Clone, Copy)]
pub(super) struct EnumFact<E>(ContextFact, PhantomData<fn() -> E>);

#[derive(Clone, Copy)]
pub(super) struct OptFact<E>(ContextFact, PhantomData<fn() -> E>);

#[derive(Clone, Copy)]
pub(super) struct BoolScan(ContextScan);

#[derive(Clone, Copy)]
pub(super) struct SegScan(ContextScan);

impl BoolFact {
    const fn new(fact: ContextFact) -> Self {
        BoolFact(fact)
    }

    fn lowered(id: fact::FactId) -> Self {
        let handle = BoolFact(ContextFact::ALL[usize::from(id)]);
        debug_assert!(fact_def(handle.0).ty == fact::FactTy::Bool);
        handle
    }
}

impl SegFact {
    const fn new(fact: ContextFact) -> Self {
        SegFact(fact)
    }

    fn lowered(id: fact::FactId) -> Self {
        let handle = SegFact(ContextFact::ALL[usize::from(id)]);
        debug_assert!(fact_def(handle.0).ty == fact::FactTy::Seg);
        handle
    }
}

impl<E> EnumFact<E> {
    const fn new(fact: ContextFact) -> Self {
        EnumFact(fact, PhantomData)
    }
}

impl<E> OptFact<E> {
    const fn new(fact: ContextFact) -> Self {
        OptFact(fact, PhantomData)
    }
}

impl BoolScan {
    const fn new(scan: ContextScan) -> Self {
        BoolScan(scan)
    }

    fn lowered(id: fact::ScanId) -> Self {
        BoolScan(ContextScan::ALL[usize::from(id)])
    }
}

impl SegScan {
    const fn new(scan: ContextScan) -> Self {
        SegScan(scan)
    }

    fn lowered(id: fact::ScanId) -> Self {
        SegScan(ContextScan::ALL[usize::from(id)])
    }
}

fn fact_def(fact: ContextFact) -> &'static fact::FactDef<'static> {
    &rules_loaded::context_facts()[fact as usize]
}

fn scan_def(scan: ContextScan) -> &'static fact::ScanDef<'static> {
    &rules_loaded::context_scans()[scan as usize]
}

fn line_aware_index(scope: fact::Scope, index: usize) -> usize {
    if scope == fact::Scope::Line { LINE_INDEX } else { index }
}

#[derive(Clone, Copy)]
enum Walk {
    Found(usize),
    Stopped,
    Exhausted,
}

impl Walk {
    fn encode(self) -> u32 {
        match self {
            Walk::Found(target) => target as u32 + WALK_FOUND_BASE,
            Walk::Stopped => WALK_STOPPED,
            Walk::Exhausted => WALK_EXHAUSTED,
        }
    }

    fn decode(code: u32) -> Option<Self> {
        match code {
            WALK_UNKNOWN => None,
            WALK_STOPPED => Some(Walk::Stopped),
            WALK_EXHAUSTED => Some(Walk::Exhausted),
            found => Some(Walk::Found((found - WALK_FOUND_BASE) as usize)),
        }
    }
}

fn outcome_depends_on_candidate_only(
    def: &fact::ScanDef<'static>,
    rules: &[fact::WalkRule<'static>],
) -> bool {
    def.limit.is_none()
        && matches!(def.dir, Dir::Ahead | Dir::Back)
        && !rules.iter().any(|rule| matches!(rule, fact::WalkRule::Skip { once: true, .. }))
}

#[derive(Default)]
pub struct FactMemo {
    cells: OnceLock<Vec<AtomicU8>>,
    seg_cells: OnceLock<Vec<AtomicU32>>,
    walk_cells: OnceLock<Vec<OnceLock<Vec<AtomicU32>>>>,
    active_native: AtomicU32,
    bypass_depth: AtomicU32,
    morau_bindings: OnceLock<Box<[MorauBinding]>>,
}

#[derive(Clone, Copy)]
enum Owner {
    Fact(ContextFact),
    Scan(ContextScan),
}

impl Owner {
    fn name(self) -> &'static str {
        match self {
            Owner::Fact(fact) => fact_def(fact).name,
            Owner::Scan(scan) => scan_def(scan).name,
        }
    }
}

fn bypass_depth_limit() -> u32 {
    let data = baked_rules_data();
    (data.context_facts.len() + data.context_scans.len()) as u32
}

fn seg_native_code(native: fact::NativeId) -> u32 {
    u32::from(native) + 1
}

fn value_native_code(native: fact::NativeId) -> u32 {
    ContextSegNative::ALL.len() as u32 + u32::from(native) + 1
}

#[derive(Clone, Copy)]
pub struct FactData<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: &'a [Bunsetsu],
    pub symbols: &'a [SymbolMask],
    pub kakari: &'a KakariTree,
    pub genitive_drops: &'a GenitiveDrops,
}

#[derive(Clone, Copy)]
pub struct FactEnv<'a> {
    data: FactData<'a>,
    pub memo: &'a FactMemo,
}

impl<'a> FactEnv<'a> {
    pub fn morau_bindings(&self) -> &[MorauBinding] {
        self.memo.morau_bindings.get_or_init(|| morau_bindings(&self.data))
    }
}

impl<'a> Deref for FactEnv<'a> {
    type Target = FactData<'a>;

    fn deref(&self) -> &FactData<'a> {
        &self.data
    }
}

pub(super) struct ReadCapability<'env, 'a, Set> {
    env: &'env FactEnv<'a>,
    set: PhantomData<fn() -> Set>,
}

impl<'env, 'a, Set> ReadCapability<'env, 'a, Set> {
    fn new(env: &'env FactEnv<'a>) -> Self {
        ReadCapability { env, set: PhantomData }
    }
}

impl<'a, Set> Deref for ReadCapability<'_, 'a, Set> {
    type Target = FactData<'a>;

    fn deref(&self) -> &FactData<'a> {
        self.env.data()
    }
}

fn kind_bit(kind: BunsetsuKind) -> u8 {
    match kind {
        BunsetsuKind::Nominal => 0,
        BunsetsuKind::Predicate => 1,
        BunsetsuKind::Adverbial => 2,
        BunsetsuKind::Independent => 3,
        BunsetsuKind::Symbol => 4,
    }
}

fn part_of(segment: &Bunsetsu, part: fact::Part) -> &NormalizedSpan {
    match part {
        fact::Part::Content => &segment.content,
        fact::Part::Function => &segment.function,
        fact::Part::Span => &segment.span,
    }
}

fn pick_index(pick: fact::Pick, start: usize, end: usize) -> Option<usize> {
    match pick {
        fact::Pick::First => (start < end).then_some(start),
        fact::Pick::Last => (start < end).then(|| end - 1),
        fact::Pick::At(n) => start.checked_add(usize::from(n)).filter(|at| *at < end),
        fact::Pick::FromEnd(n) => end.checked_sub(1 + usize::from(n)).filter(|at| *at >= start),
        fact::Pick::Before(n) => start.checked_sub(1 + usize::from(n)),
        fact::Pick::Back(n) => end.checked_sub(1 + usize::from(n)),
    }
}

impl<'a> FactEnv<'a> {
    pub(super) fn new(data: FactData<'a>, memo: &'a FactMemo) -> Self {
        FactEnv { data, memo }
    }

    pub fn data(&self) -> &FactData<'a> {
        &self.data
    }

    pub(super) fn fact(&self, fact: BoolFact, index: usize) -> bool {
        let read = NativeRead::Fact(fact.0 as fact::FactId);
        self.read_allowed(read) && self.evaluate_fact(fact, index)
    }

    fn evaluate_fact(&self, fact: BoolFact, index: usize) -> bool {
        let id = fact.0 as usize;
        self.memoized(Owner::Fact(fact.0), id, index, || self.eval(&fact_def(fact.0).expr, index))
    }

    pub(super) fn enum_fact<E: FactEnum>(&self, fact: EnumFact<E>, index: usize) -> E {
        if self.read_allowed(NativeRead::Fact(fact.0 as fact::FactId)) {
            self.evaluate_enum_fact(fact, index)
        } else {
            E::from_ordinal(ABSENT_ORDINAL)
        }
    }

    fn evaluate_enum_fact<E: FactEnum>(&self, fact: EnumFact<E>, index: usize) -> E {
        E::from_ordinal(self.evaluate_ordinal(fact.0, index))
    }

    pub(super) fn optional_fact<E: FactEnum>(&self, fact: OptFact<E>, index: usize) -> Option<E> {
        if self.read_allowed(NativeRead::Fact(fact.0 as fact::FactId)) {
            self.evaluate_optional_fact(fact, index)
        } else {
            optional_value(ABSENT_ORDINAL)
        }
    }

    fn evaluate_optional_fact<E: FactEnum>(&self, fact: OptFact<E>, index: usize) -> Option<E> {
        optional_value(self.evaluate_ordinal(fact.0, index))
    }

    fn evaluate_ordinal(&self, fact: ContextFact, index: usize) -> u8 {
        let id = fact as usize;
        self.memoized_ordinal(Owner::Fact(fact), id, index, || self.eval_ordinal(&fact_def(fact).expr, index))
    }

    pub(super) fn seg_fact(&self, fact: SegFact, index: usize) -> Option<usize> {
        if self.read_allowed(NativeRead::Fact(fact.0 as fact::FactId)) {
            self.evaluate_seg_fact(fact, index)
        } else {
            None
        }
    }

    fn evaluate_seg_fact(&self, fact: SegFact, index: usize) -> Option<usize> {
        let id = fact.0 as usize;
        self.memoized_seg(Owner::Fact(fact.0), baked_rules_data().context_seg_fact_slots[id], index, || {
            self.eval_seg(&fact_def(fact.0).expr, index)
        })
    }

    pub(super) fn seg_scan(&self, scan: SegScan, base: usize) -> Option<usize> {
        if self.read_allowed(NativeRead::Scan(scan.0 as fact::ScanId)) {
            self.evaluate_seg_scan(scan, base)
        } else {
            None
        }
    }

    fn evaluate_seg_scan(&self, scan: SegScan, base: usize) -> Option<usize> {
        let id = scan.0 as usize;
        self.memoized_seg(Owner::Scan(scan.0), baked_rules_data().context_seg_scan_slots[id], base, || {
            self.walk_target(scan.0, base)
        })
    }

    pub(super) fn scan(&self, scan: BoolScan, base: usize) -> bool {
        let read = NativeRead::Scan(scan.0 as fact::ScanId);
        self.read_allowed(read) && self.evaluate_scan(scan, base)
    }

    fn evaluate_scan(&self, scan: BoolScan, base: usize) -> bool {
        let id = scan.0 as usize;
        self.memoized(Owner::Scan(scan.0), baked_rules_data().context_facts.len() + id, base, || {
            self.run_scan(scan.0, base)
        })
    }

    #[inline]
    fn read_allowed(&self, read: NativeRead) -> bool {
        let active = self.memo.active_native.load(Ordering::Relaxed);
        active == NO_NATIVE || Self::declares_read(active, read)
    }

    #[cold]
    fn declares_read(active: u32, read: NativeRead) -> bool {
        let declared = &CONTEXT_NATIVE_READS[(active - 1) as usize];
        let declares = declared.reads.contains(&read);
        if !declares {
            rule_fault::record(declared.name);
        }
        declares
    }

    fn in_native<R>(&self, code: u32, run: impl FnOnce() -> R) -> R {
        let outer = self.memo.active_native.load(Ordering::Relaxed);
        self.memo.active_native.store(code, Ordering::Relaxed);
        let result = run();
        self.memo.active_native.store(outer, Ordering::Relaxed);
        result
    }

    fn unmemoized<T>(&self, owner: Owner, fallback: T, compute: impl FnOnce() -> T) -> T {
        let depth = &self.memo.bypass_depth;
        let outer = depth.load(Ordering::Relaxed);
        if outer == BYPASS_TRIPPED {
            return fallback;
        }
        if outer >= bypass_depth_limit() {
            rule_fault::record(owner.name());
            depth.store(BYPASS_TRIPPED, Ordering::Relaxed);
            return fallback;
        }
        depth.store(outer + 1, Ordering::Relaxed);
        let value = compute();
        let tripped = depth.load(Ordering::Relaxed) == BYPASS_TRIPPED;
        depth.store(if tripped && outer != 0 { BYPASS_TRIPPED } else { outer }, Ordering::Relaxed);
        value
    }

    fn memoized(&self, owner: Owner, slot: usize, index: usize, compute: impl FnOnce() -> bool) -> bool {
        self.memoized_ordinal(owner, slot, index, || u8::from(compute())) != 0
    }

    fn memoized_ordinal(&self, owner: Owner, slot: usize, index: usize, compute: impl FnOnce() -> u8) -> u8 {
        let stride = self.segments.len() + 1;
        if index >= stride {
            return self.unmemoized(owner, ABSENT_ORDINAL, compute);
        }
        let cells = self.memo.cells.get_or_init(|| {
            let data = baked_rules_data();
            let slots = data.context_facts.len() + data.context_scans.len();
            (0..slots * stride).map(|_| AtomicU8::new(UNKNOWN)).collect()
        });
        let cell = &cells[slot * stride + index];
        match cell.load(Ordering::Relaxed) {
            code @ CODE_BASE..=MAX_CODE => code - CODE_BASE,
            UNKNOWN => {
                cell.store(IN_PROGRESS, Ordering::Relaxed);
                let ordinal = compute();
                debug_assert!(usize::from(ordinal) <= MAX_ENUM_ORDINAL);
                cell.store(ordinal + CODE_BASE, Ordering::Relaxed);
                ordinal
            }
            _ => {
                rule_fault::record(owner.name());
                ABSENT_ORDINAL
            }
        }
    }

    fn memoized_seg(&self, owner: Owner, slot: u16, index: usize, compute: impl FnOnce() -> Option<usize>) -> Option<usize> {
        debug_assert!(slot != CONTEXT_NO_SEG_SLOT);
        let stride = self.segments.len() + 1;
        if index >= stride {
            return self.unmemoized(owner, None, compute);
        }
        let cells = self.memo.seg_cells.get_or_init(|| {
            (0..baked_rules_data().context_seg_slot_count * stride).map(|_| AtomicU32::new(SEG_UNKNOWN)).collect()
        });
        let cell = &cells[usize::from(slot) * stride + index];
        match cell.load(Ordering::Relaxed) {
            SEG_UNKNOWN => {
                cell.store(SEG_IN_PROGRESS, Ordering::Relaxed);
                let target = compute();
                cell.store(target.map_or(SEG_NONE, |at| at as u32 + SEG_BASE), Ordering::Relaxed);
                target
            }
            SEG_NONE => None,
            SEG_IN_PROGRESS => {
                rule_fault::record(owner.name());
                None
            }
            code => Some((code - SEG_BASE) as usize),
        }
    }

    fn eval_seg(&self, expr: &fact::Expr<'static>, index: usize) -> Option<usize> {
        match *expr {
            fact::Expr::SegOf(rel) => self.segment_index(rel, index),
            fact::Expr::SegNone => None,
            fact::Expr::SegIf { cond, then, other } => {
                if self.eval(cond, index) {
                    self.eval_seg(then, index)
                } else {
                    self.eval_seg(other, index)
                }
            }
            _ => unreachable!("bool or enum expression in a seg fact"),
        }
    }

    fn segment_index(&self, rel: fact::Rel, index: usize) -> Option<usize> {
        match rel {
            fact::Rel::Ref(id) => self.evaluate_seg_fact(SegFact::lowered(id), index),
            fact::Rel::Scan(id) => self.evaluate_seg_scan(SegScan::lowered(id), index),
            fixed => {
                let target = usize::try_from(index as isize + fixed.offset()?).ok()?;
                (target < self.segments.len()).then_some(target)
            }
        }
    }

    fn segment(&self, rel: fact::Rel, index: usize) -> Option<&'a Bunsetsu> {
        self.segment_index(rel, index).map(|target| &self.segments[target])
    }

    fn anchor_token(&self, anchor: fact::Anchor, index: usize) -> Option<&'a Token> {
        let segment = self.segment(anchor.rel, index)?;
        let range = part_of(segment, anchor.part);
        let at = pick_index(anchor.pick, range.start, range.end)?;
        self.tokens.get(at)
    }

    fn part_tokens(&self, rel: fact::Rel, part: fact::Part, index: usize) -> Option<&'a [Token]> {
        let segment = self.segment(rel, index)?;
        let range = part_of(segment, part);
        Some(&self.tokens[range.start..range.end])
    }

    fn eval_ordinal(&self, expr: &fact::Expr<'static>, index: usize) -> u8 {
        match *expr {
            fact::Expr::EnumNative { rel, native } => self.segment_index(rel, index).map_or(ABSENT_ORDINAL, |target| {
                self.in_native(value_native_code(native), || {
                    super::facts_native::enum_native(ContextEnumNative::ALL[usize::from(native)], self, target)
                })
            }),
            _ => u8::from(self.eval(expr, index)),
        }
    }

    fn eval(&self, expr: &fact::Expr<'static>, index: usize) -> bool {
        match *expr {
            fact::Expr::Const(value) => value,
            fact::Expr::Fact(id) => {
                let target = BoolFact::lowered(id);
                self.evaluate_fact(target, line_aware_index(fact_def(target.0).scope, index))
            }
            fact::Expr::Exists(rel) => self.segment(rel, index).is_some(),
            fact::Expr::Kind { rel, mask } => {
                self.segment(rel, index).is_some_and(|segment| mask.contains_bit(kind_bit(segment.kind)))
            }
            fact::Expr::Empty { rel, part, empty } => {
                self.segment(rel, index).is_some_and(|segment| part_of(segment, part).is_empty() == empty)
            }
            fact::Expr::Tok { anchor, cond } => {
                self.anchor_token(anchor, index).is_some_and(|token| cond_hit(&cond, Some(token)))
            }
            fact::Expr::TokGuard { anchor, guard } => self
                .anchor_token(anchor, index)
                .is_some_and(|token| super::facts_native::token_guard(ContextTokGuard::ALL[usize::from(guard)], token)),
            fact::Expr::Seq { rel, part, mode, conds, optional } => self
                .part_tokens(rel, part, index)
                .is_some_and(|tokens| sequence_hit(mode, conds, optional, tokens)),
            fact::Expr::Any { rel, part, cond } => self
                .part_tokens(rel, part, index)
                .is_some_and(|tokens| tokens.iter().any(|token| cond_hit(&cond, Some(token)))),
            fact::Expr::SegNative { rel, native } => self.segment_index(rel, index).is_some_and(|target| {
                self.in_native(seg_native_code(native), || {
                    super::facts_native::segment_native(ContextSegNative::ALL[usize::from(native)], self, target)
                })
            }),
            fact::Expr::EnumNative { .. }
            | fact::Expr::SegOf(_)
            | fact::Expr::SegNone
            | fact::Expr::SegIf { .. } => unreachable!("value expression in a bool fact"),
            fact::Expr::Scan { scan } => {
                let target = BoolScan::lowered(scan);
                self.evaluate_scan(target, line_aware_index(scan_def(target.0).scope, index))
            }
            fact::Expr::Not(inner) => !self.eval(inner, index),
            fact::Expr::And(items) => items.iter().all(|item| self.eval(item, index)),
            fact::Expr::Or(items) => items.iter().any(|item| self.eval(item, index)),
        }
    }

    fn run_scan(&self, scan: ContextScan, base: usize) -> bool {
        let def = scan_def(scan);
        match def.result {
            ScanResult::First { rules, end } => self.walk(scan, rules, end, base),
            ScanResult::Latest { .. } => self.latest(scan, base).is_some(),
            ScanResult::Target { .. } => unreachable!("seg scan read as bool"),
        }
    }

    fn walk(
        &self,
        scan: ContextScan,
        rules: &[fact::WalkRule<'static>],
        end: bool,
        base: usize,
    ) -> bool {
        match self.walk_rules(scan, rules, false, base) {
            Walk::Found(_) => true,
            Walk::Stopped => false,
            Walk::Exhausted => end,
        }
    }

    fn walk_target(&self, scan: ContextScan, base: usize) -> Option<usize> {
        let ScanResult::Target { rules } = scan_def(scan).result else { return None };
        match self.walk_rules(scan, rules, true, base) {
            Walk::Found(target) => Some(target),
            Walk::Stopped | Walk::Exhausted => None,
        }
    }

    fn walk_cells(&self, scan: ContextScan) -> &OnceLock<Vec<AtomicU32>> {
        let scans = self.memo.walk_cells.get_or_init(|| {
            (0..baked_rules_data().context_scans.len()).map(|_| OnceLock::new()).collect()
        });
        &scans[scan as usize]
    }

    fn known_walk(&self, scan: ContextScan, position: usize) -> Option<Walk> {
        let cells = self.memo.walk_cells.get()?[scan as usize].get()?;
        Walk::decode(cells.get(position)?.load(Ordering::Relaxed))
    }

    fn remember_walk(&self, scan: ContextScan, positions: RangeInclusive<usize>, walk: Walk) {
        let stride = self.segments.len().max(self.tokens.len()) + 1;
        let cells = self
            .walk_cells(scan)
            .get_or_init(|| (0..stride).map(|_| AtomicU32::new(WALK_UNKNOWN)).collect());
        for position in positions {
            if let Some(cell) = cells.get(position) {
                cell.store(walk.encode(), Ordering::Relaxed);
            }
        }
    }

    fn walk_rules(
        &self,
        scan: ContextScan,
        rules: &[fact::WalkRule<'static>],
        target: bool,
        base: usize,
    ) -> Walk {
        let def = scan_def(scan);
        let Some(start) = self.segment_index(def.from, base) else { return Walk::Exhausted };
        let shared = outcome_depends_on_candidate_only(def, rules);
        let mut next = self.first_candidate(def.dir, start);
        let mut last = start;
        let mut examined = 0u16;
        let mut spent = 0u64;
        let walk = 'walk: loop {
            if def.limit.is_some_and(|limit| examined >= limit) {
                break Walk::Exhausted;
            }
            let Some(candidate) = next.filter(|candidate| *candidate < self.segments.len()) else {
                break Walk::Exhausted;
            };
            last = candidate;
            if shared
                && candidate != start
                && let Some(known) = self.known_walk(scan, candidate)
            {
                break known;
            }
            let mut skipped = false;
            for (position, rule) in rules.iter().enumerate() {
                match *rule {
                    fact::WalkRule::Stop(expr) => {
                        if self.eval(&expr, candidate) {
                            break 'walk Walk::Stopped;
                        }
                    }
                    fact::WalkRule::Find(expr) => {
                        if self.eval(&expr, candidate) {
                            break 'walk Walk::Found(candidate);
                        }
                    }
                    fact::WalkRule::Skip { when, once } => {
                        let available = !(once && spent >> position & 1 != 0);
                        if available && self.eval(&when, candidate) {
                            if once {
                                spent |= 1 << position;
                            }
                            skipped = true;
                            break;
                        }
                    }
                }
            }
            if target && !skipped {
                break Walk::Found(candidate);
            }
            examined += 1;
            next = self.next_candidate(def.dir, start, candidate);
        };
        if shared && last != start {
            self.remember_walk(scan, start.min(last)..=start.max(last), walk);
        }
        walk
    }

    fn first_candidate(&self, dir: Dir, start: usize) -> Option<usize> {
        match dir {
            Dir::Ahead | Dir::Back => Some(start),
            Dir::Head => self.kakari.head(start),
            Dir::Deps => self.kakari.dependents(start).next(),
        }
    }

    fn next_candidate(&self, dir: Dir, start: usize, current: usize) -> Option<usize> {
        match dir {
            Dir::Ahead => Some(current + 1),
            Dir::Back => current.checked_sub(1),
            Dir::Head => self.kakari.head(current),
            Dir::Deps => self.kakari.dependents(start).find(|&dependent| dependent < current),
        }
    }

    fn anchor_start(&self, def: &fact::ScanDef<'static>, base: usize) -> Option<usize> {
        self.segment(def.from, base).map(|segment| segment.span.start)
    }

    fn token_passes(&self, all: TokAll<'static>, token: &Token) -> bool {
        all.iter().all(|test| match *test {
            TokTest::Cond(cond) => cond_hit(&cond, Some(token)),
            TokTest::Guard(guard) => super::facts_native::token_guard(ContextTokGuard::ALL[usize::from(guard)], token),
            TokTest::NotGuard(guard) => !super::facts_native::token_guard(ContextTokGuard::ALL[usize::from(guard)], token),
        })
    }

    fn sequence_passes(&self, elems: &[TokAll<'static>], tokens: &[Token]) -> bool {
        elems.iter().zip(tokens).all(|(all, token)| self.token_passes(all, token))
    }

    fn sequence_at(&self, hit: &fact::HitSeq<'static>, position: usize, start: usize) -> bool {
        let Some(first) = position.checked_sub(usize::from(hit.anchor)) else { return false };
        let end = first + hit.elems.len();
        end <= start && self.sequence_passes(hit.elems, &self.tokens[first..end])
    }

    fn latest(&self, scan: ContextScan, base: usize) -> Option<usize> {
        let def = scan_def(scan);
        let ScanResult::Latest { hits, stop } = def.result else { return None };
        let start = self.anchor_start(def, base)?;
        let floor = def.limit.map_or(0, |limit| start.saturating_sub(usize::from(limit)));
        let reach_past_anchor = hits
            .iter()
            .chain(stop)
            .map(|hit| hit.elems.len().saturating_sub(usize::from(hit.anchor)))
            .max()
            .unwrap_or(0);
        let settled_below = match def.limit {
            Some(_) => floor,
            None => (start + 1).saturating_sub(reach_past_anchor.max(1)),
        };
        for position in (settled_below..start).rev() {
            if let Some(walk) = self.latest_at(hits, stop, position, start) {
                return found_position(walk);
            }
        }
        if settled_below <= floor {
            return None;
        }
        let mut lowest = settled_below;
        let walk = loop {
            let Some(position) = lowest.checked_sub(1) else { break Walk::Exhausted };
            lowest = position;
            let known = self.known_walk(scan, position);
            if let Some(walk) = known.or_else(|| self.latest_at(hits, stop, position, start)) {
                break walk;
            }
        };
        self.remember_walk(scan, lowest..=settled_below - 1, walk);
        found_position(walk)
    }

    fn latest_at(
        &self,
        hits: &[fact::HitSeq<'static>],
        stop: &[fact::HitSeq<'static>],
        position: usize,
        start: usize,
    ) -> Option<Walk> {
        if stop.iter().any(|hit| self.sequence_at(hit, position, start)) {
            return Some(Walk::Stopped);
        }
        let hit = hits.iter().any(|hit| self.sequence_at(hit, position, start));
        hit.then_some(Walk::Found(position + 1))
    }
}

fn found_position(walk: Walk) -> Option<usize> {
    match walk {
        Walk::Found(position) => Some(position),
        Walk::Stopped | Walk::Exhausted => None,
    }
}

fn starts_with_optional(
    conds: &[jk_trans_rules_ir::table_ir::CondIR<'static>],
    optional: u32,
    tokens: &[Token],
) -> bool {
    let mut reachable = 1u64;
    for (index, cond) in conds.iter().enumerate() {
        let mut next = if (optional >> index) & 1 != 0 { reachable } else { 0 };
        for (position, token) in tokens.iter().enumerate().take(index + 1) {
            if (reachable >> position) & 1 != 0 && cond_hit(cond, Some(token)) {
                next |= 1 << (position + 1);
            }
        }
        reachable = next;
    }
    reachable >> 1 != 0
}

fn sequence_hit(
    mode: fact::SeqMode,
    conds: &[jk_trans_rules_ir::table_ir::CondIR<'static>],
    optional: u32,
    tokens: &[Token],
) -> bool {
    if optional != 0 {
        return starts_with_optional(conds, optional, tokens);
    }
    let window = match mode {
        fact::SeqMode::Exact if tokens.len() == conds.len() => tokens,
        fact::SeqMode::Starts if tokens.len() >= conds.len() => &tokens[..conds.len()],
        fact::SeqMode::Ends if tokens.len() >= conds.len() => &tokens[tokens.len() - conds.len()..],
        _ => return false,
    };
    conds.iter().zip(window).all(|(cond, token)| cond_hit(cond, Some(token)))
}

const MAX_OVERRIDES: usize = 16;

#[derive(Clone, Copy, Default)]
pub struct LazyFacts<'a> {
    env: Option<FactEnv<'a>>,
    index: usize,
    next_index: usize,
    overrides: [u16; MAX_OVERRIDES],
    override_count: u8,
}

impl<'a> LazyFacts<'a> {
    pub fn anchored(env: FactEnv<'a>, index: usize, next_index: usize) -> Self {
        debug_assert!(baked_rules_data().context_facts.len() <= MAX_LAZY_FACTS);
        LazyFacts { env: Some(env), index, next_index, overrides: [0; MAX_OVERRIDES], override_count: 0 }
    }

    pub fn env(&self) -> Option<FactEnv<'a>> {
        self.env
    }

    pub fn reanchored(self, index: usize) -> Self {
        self.env.map_or(self, |env| Self::anchored(env, index, index + 1))
    }

    pub fn dependent_spans(&self) -> Vec<NormalizedSpan> {
        let Some((env, index)) = self.env_and_index() else {
            return Vec::new();
        };
        env.kakari
            .dependents(index)
            .filter_map(|dependent| env.segments.get(dependent))
            .map(|segment| segment.span.clone())
            .collect()
    }

    pub fn segments_ahead(&self) -> impl Iterator<Item = (&'a [Token], &'a Bunsetsu)> {
        let ahead = self.env.and_then(|env| Some((env.tokens, env.segments.get(self.next_index..)?)));
        ahead.into_iter().flat_map(|(tokens, segments)| segments.iter().map(move |segment| (tokens, segment)))
    }

    pub fn env_and_index(&self) -> Option<(FactEnv<'a>, usize)> {
        self.env.map(|env| (env, self.index))
    }

    fn index_of(&self, scope: fact::Scope) -> usize {
        match scope {
            fact::Scope::Seg => self.index,
            fact::Scope::Next => self.next_index,
            fact::Scope::Line => LINE_INDEX,
        }
    }

    fn fact_index(&self, fact: ContextFact) -> usize {
        self.index_of(fact_def(fact).scope)
    }

    fn overridden(&self, fact: BoolFact) -> Option<bool> {
        let id = fact.0 as u16;
        self.overrides[..usize::from(self.override_count)]
            .iter()
            .find(|entry| **entry & !OVERRIDE_VALUE_BIT == id)
            .map(|entry| entry & OVERRIDE_VALUE_BIT != 0)
    }

    pub(super) fn get(&self, fact: BoolFact) -> bool {
        if let Some(value) = self.overridden(fact) {
            return value;
        }
        self.env.is_some_and(|env| env.fact(fact, self.fact_index(fact.0)))
    }

    pub(crate) fn get_lowered_bool(&self, id: fact::FactId) -> bool {
        self.get(BoolFact::lowered(id))
    }

    pub(super) fn get_enum<E: FactEnum>(&self, fact: EnumFact<E>) -> E {
        match self.env {
            Some(env) => env.enum_fact(fact, self.fact_index(fact.0)),
            None => E::from_ordinal(ABSENT_ORDINAL),
        }
    }

    pub(super) fn get_optional<E: FactEnum>(&self, fact: OptFact<E>) -> Option<E> {
        self.env.and_then(|env| env.optional_fact(fact, self.fact_index(fact.0)))
    }

    pub(super) fn get_seg(&self, fact: SegFact) -> Option<usize> {
        self.env.and_then(|env| env.seg_fact(fact, self.fact_index(fact.0)))
    }

    pub(super) fn scan(&self, scan: BoolScan) -> bool {
        let base = self.index_of(scan_def(scan.0).scope);
        self.env.is_some_and(|env| env.scan(scan, base))
    }

    pub(super) fn scan_target(&self, scan: SegScan) -> Option<usize> {
        let base = self.index_of(scan_def(scan.0).scope);
        self.env.and_then(|env| env.seg_scan(scan, base))
    }

    fn no_case_argument_before(&self) -> bool {
        let Some(env) = self.env else { return false };
        let previous = self.index.checked_sub(1).and_then(|before| env.segments.get(before));
        let after_renyou_predicate = previous.is_some_and(|previous| {
            matches!(previous.kind, BunsetsuKind::Predicate | BunsetsuKind::Adverbial)
                && !previous.content.is_empty()
                && env.tokens[previous.content.end - 1].form.is(JaForm::Continuative)
        });
        !after_renyou_predicate && !self.scan(BoolScan::NO_CASE_BEFORE)
    }

    pub(super) fn force(&mut self, fact: BoolFact, value: bool) {
        let id = fact.0 as u16;
        let entry = if value { id | OVERRIDE_VALUE_BIT } else { id };
        let count = usize::from(self.override_count);
        if let Some(slot) = self.overrides[..count].iter_mut().find(|slot| **slot & !OVERRIDE_VALUE_BIT == id) {
            *slot = entry;
            return;
        }
        assert!(count < MAX_OVERRIDES, "more than {MAX_OVERRIDES} forced facts");
        self.overrides[count] = entry;
        self.override_count += 1;
    }

    pub(super) fn copy_fact(&mut self, fact: BoolFact, from: &LazyFacts<'_>) {
        let value = from.get(fact);
        self.force(fact, value);
    }
}

const FIRST_CHUNK_FACTS: [BoolFact; 8] = [
    BoolFact::PREVIOUS_IS_SAME_VERB_WITH_BA,
    BoolFact::PREVIOUS_OPENS_EITHER_PAIR,
    BoolFact::PREVIOUS_OPENS_WHETHER_PAIR,
    BoolFact::PREVIOUS_NOMINAL_BARE_NO,
    BoolFact::PREVIOUS_ENDS_CONDITIONAL,
    BoolFact::PREVIOUS_ENDS_VOLITIONAL_GA,
    BoolFact::PREVIOUS_POTENTIAL_TARI,
    BoolFact::PREVIOUS_KI_WO,
];

macro_rules! lazy_readers {
    ($($owner:ty {
        scan { $($scan_reader:ident => $scan:ident),* $(,)? }
        fact { $($fact_reader:ident => $fact:ident),* $(,)? }
    })+) => {
        $(impl $owner {
            $(pub fn $scan_reader(&self) -> bool {
                self.lazy.scan(BoolScan::$scan)
            })*
            $(pub fn $fact_reader(&self) -> bool {
                self.lazy.get(BoolFact::$fact)
            })*
        })+
    };
}

lazy_readers! {
    grammar::PairRoles<'_> {
        scan {}
        fact {
            object_ga => OBJECT_GA,
            reported_koto => REPORTED_KOTO,
            ga_no_subject => GA_NO_SUBJECT,
            drop_genitive => DROP_GENITIVE,
            topic_contrast_de => TOPIC_CONTRAST_DE,
            nyan_tail => NYAN_TAIL,
            hou_next => HOU_NEXT,
            previous_hou_comma => PREVIOUS_HOU_COMMA,
            quote_predicative => QUOTE_PREDICATIVE,
        }
    }
    grammar::NextContext<'_> {
        scan {
            ni_ahead => NI_NOMINAL,
            mo_follows => MO_FOLLOWS,
            volitional_main_follows => VOLITIONAL_MAIN_FOLLOWS,
            wh_follows => WH_FOLLOWS,
            say_verb_ahead => SAY_VERB_AHEAD,
            feeling_ahead => FEELING_AHEAD,
            hodo_negated_ahead => HODO_NEGATED_AHEAD,
            adverb_head_verbal_negated => ADVERB_HEAD_VERBAL_NEGATED,
            adverb_head_negated => ADVERB_HEAD_NEGATED,
            adverb_head_verbal_affirmative => ADVERB_HEAD_VERBAL_AFFIRMATIVE,
            adverb_head_affirmative => ADVERB_HEAD_AFFIRMATIVE,
            adverb_head_degree_growth => ADVERB_HEAD_DEGREE_GROWTH,
            time_topic_head_present => TIME_TOPIC_HEAD_PRESENT,
            time_topic_head_acts => TIME_TOPIC_HEAD_ACTS,
            time_topic_head_states => TIME_TOPIC_HEAD_STATES,
            time_topic_head_measures => TIME_TOPIC_HEAD_MEASURES,
            adverb_head_potential_negated => ADVERB_HEAD_POTENTIAL_NEGATED,
            next_predicate_depends => YORU_DEPENDS_AHEAD,
            next_predicate_has_passive => NEXT_PREDICATE_HAS_PASSIVE,
            later_predicate_is_move_verb => MOVE_VERB_AHEAD,
            destination_ends_clause => DESTINATION_ENDS,
            morau_listener => MORAU_LISTENER_AHEAD,
            main_clause_directive => MAIN_CLAUSE_DIRECTIVE,
            habit_follows => HABIT_FOLLOWS,
            plan_follows => PLAN_FOLLOWS,
            event_cue_after => EVENT_CUE_AFTER,
            sentence_asks => SENTENCE_ASKS,
            quote_after_comma_or_bracket => QUOTE_AFTER_COMMA_OR_BRACKET,
        }
        fact {
            main_predicate_unmet => MAIN_PREDICATE_UNMET,
            time_word_stays_bare => TIME_WORD_STAYS_BARE,
            te_wa_repeats => TE_WA_REPEATS,
            main_predicate_directs => MAIN_PREDICATE_DIRECTS,
            main_predicate_passive => MAIN_PREDICATE_PASSIVE,
            main_predicate_addressed => MAIN_PREDICATE_ADDRESSED,
            next_is_yokatta => NEXT_IS_YOKATTA,
            next_is_zu_copula => NEXT_IS_ZU_COPULA,
            next_is_frequency_verb => NEXT_IS_FREQUENCY_VERB,
            next_is_te_ageru => NEXT_IS_TE_AGERU,
            next_is_te_hoshii => NEXT_IS_TE_HOSHII,
            next_te_state_link => NEXT_TE_STATE_LINK,
            asks_after_pause => ASKS_AFTER_PAUSE,
            exclaim_first_in_run => EXCLAIM_FIRST_IN_RUN,
            lengthened_next => AT_LENGTHENED,
            next_mo_closed => NEXT_MO_CLOSED,
            kara_order => KARA_ORDER,
            nante_ask => NANTE_ASK,
            next_koto_nai => NEXT_KOTO_NAI,
            next_next_content_nonempty => AFTER_CONTENT_PRESENT,
            next_next_is_comma => AFTER_COMMA_PRESENT,
            genitive_chain_starts_renyou_noun => AT_RENYOU_NOUN,
            orphan_no_is_chain => ORPHAN_NO_IS_CHAIN,
            darou_guess => SENTENCE_DAROU_GUESS,
            darou_assessment => SENTENCE_DAROU_ASSESSMENT,
            comma_before_shift_tail => COMMA_BEFORE_SHIFT_TAIL,
            symbols_to_end => SYMBOLS_TO_END,
            indefinite_head_affirmative => INDEFINITE_HEAD_AFFIRMATIVE,
            cause_by_subject => CAUSE_BY_SUBJECT,
            cause_by_head => CAUSE_BY_HEAD,
            made_ni_extent => MADE_NI_EXTENT,
            result_head => RESULT_HEAD,
            toka_follows => TOKA_FOLLOWS,
            noun_phrase_follows => NOUN_PHRASE_FOLLOWS,
            quoted_nominal_follows => QUOTED_NOMINAL_FOLLOWS,
            next_is_te_morau => NEXT_IS_TE_MORAU,
            te_morau_causative => TE_MORAU_CAUSATIVE,
            te_morau_receive => TE_MORAU_RECEIVE,
        }
    }
    grammar::PreviousCues<'_> {
        scan {
            koto_frequency_before => KOTO_FREQUENCY_BEFORE,
            koto_habitual_before => KOTO_HABITUAL_BEFORE,
            koto_object_before => KOTO_OBJECT_BEFORE,
            koto_filled_before => KOTO_FILLED_BEFORE,
            koto_sometimes_before => KOTO_SOMETIMES_BEFORE,
            koto_neg_adverb_before => KOTO_NEG_ADVERB_BEFORE,
            forced_manner_before => FORCED_MANNER_BEFORE,
            negative_polar_before => NEGATIVE_POLAR_BEFORE,
            duration_before => DURATION_BEFORE,
        }
        fact {
            previous_is_same_verb_with_ba => PREVIOUS_IS_SAME_VERB_WITH_BA,
            previous_ends_conditional => PREVIOUS_ENDS_CONDITIONAL,
            previous_ends_volitional_ga => PREVIOUS_ENDS_VOLITIONAL_GA,
            previous_potential_tari => PREVIOUS_POTENTIAL_TARI,
            previous_ki_wo => PREVIOUS_KI_WO,
            previous_ki_ni => PREVIOUS_KI_NI,
            previous_nominal_bare_no => PREVIOUS_NOMINAL_BARE_NO,
            previous_nominal_ni_mo => PREVIOUS_NOMINAL_NI_MO,
            previous_nominal_to => PREVIOUS_NOMINAL_TO,
            previous_nominal_mo => PREVIOUS_NOMINAL_MO,
            previous_nominal_koso => PREVIOUS_NOMINAL_KOSO,
            previous_tari_to => PREVIOUS_TARI_TO,
            previous_to_after_action_verb => PREVIOUS_TO_AFTER_ACTION_VERB,
            previous_ni_modified => PREVIOUS_NI_MODIFIED,
            previous_nominal_de => PREVIOUS_NOMINAL_DE,
            previous_copula_de_stay => PREVIOUS_COPULA_DE_STAY,
            previous_mo_closed => PREVIOUS_MO_CLOSED,
            previous_ends_ni => PREVIOUS_ENDS_NI,
            previous_ends_you_ni => PREVIOUS_ENDS_YOU_NI,
            previous_ends_zu_parallel => PREVIOUS_ENDS_ZU_PARALLEL,
            previous_ends_te => PREVIOUS_ENDS_TE,
            negated_suru_bunsetsu => NEGATED_SURU_BUNSETSU,
            mo_pair_near => MO_PAIR_NEAR,
            previous_degree_demo => PREVIOUS_DEGREE_DEMO,
        }
    }
    grammar::BeforeCues<'_> {
        scan {
            object => BEFORE_OBJECT,
            thing_marked => BEFORE_THING_MARKED,
            thing_ga_mo => BEFORE_THING_GA_MO,
            thing_ga => BEFORE_THING_GA,
            thing_marked_across_comma => BEFORE_THING_MARKED_ACROSS_COMMA,
            thing_ni => BEFORE_THING_NI,
            directed_object => BEFORE_DIRECTED_OBJECT,
            path_source => BEFORE_PATH_SOURCE,
            person_de => BEFORE_PERSON_DE,
            blame_object => BEFORE_BLAME_OBJECT,
            hito_topic => BEFORE_HITO_TOPIC,
            simile_adverb => BEFORE_SIMILE_ADVERB,
            who => BEFORE_WHO,
            agent_near => BEFORE_AGENT_NEAR,
            potential_frame_sentence => BEFORE_POTENTIAL_FRAME_SENTENCE,
            colloquial_quote_near => BEFORE_COLLOQUIAL_QUOTE_NEAR,
            demonstrative => BEFORE_DEMONSTRATIVE,
            honored_subject => BEFORE_HONORED_SUBJECT,
            first_person_ga => BEFORE_FIRST_PERSON_GA,
            first_person_ga_in_clause => BEFORE_FIRST_PERSON_GA_IN_CLAUSE,
            uninvitable_subject => BEFORE_UNINVITABLE_SUBJECT,
            speaker_cue => BEFORE_SPEAKER_CUE,
            future_cue => BEFORE_FUTURE_CUE,
            guess_cue => BEFORE_GUESS_CUE,
            invitation_cue => BEFORE_INVITATION_CUE,
            joint_action => BEFORE_JOINT_ACTION,
            second_person_receiver => BEFORE_SECOND_PERSON_RECEIVER,
            person_subject => BEFORE_PERSON_SUBJECT,
            also_marked => BEFORE_ALSO_MARKED,
            beneficiary_subject => BEFORE_BENEFICIARY_SUBJECT,
        }
        fact {
            belittle_agent => BEFORE_BELITTLE_AGENT,
            thing_marked_sentence => BEFORE_THING_MARKED_SENTENCE,
            agent_then_object => BEFORE_AGENT_THEN_OBJECT,
            achievement => BEFORE_ACHIEVEMENT,
            after_ba => BEFORE_AFTER_BA,
            view_object => BEFORE_VIEW_OBJECT,
            meiwaku_before => BEFORE_MEIWAKU,
            third_person_subject => BEFORE_THIRD_PERSON_SUBJECT,
            third_person_topic => BEFORE_THIRD_PERSON_TOPIC,
            second_person_argument => BEFORE_SECOND_PERSON_ARGUMENT,
            other_knower => BEFORE_OTHER_KNOWER,
            other_subject => BEFORE_OTHER_SUBJECT,
            first_person_subject => BEFORE_FIRST_PERSON_SUBJECT,
            condition_cue => BEFORE_CONDITION_CUE,
            habitual => BEFORE_HABITUAL,
            iterative_or_gradual => BEFORE_ITERATIVE_OR_GRADUAL,
            habitual_in_clause => BEFORE_HABITUAL_IN_CLAUSE,
            iterative_or_gradual_in_clause => BEFORE_ITERATIVE_OR_GRADUAL_IN_CLAUSE,
            not_yet_in_clause => BEFORE_NOT_YET_IN_CLAUSE,
            habitual_in_comma_clause => BEFORE_HABITUAL_IN_COMMA_CLAUSE,
            completed_in_clause => BEFORE_COMPLETED_IN_CLAUSE,
            counted_experience_in_clause => BEFORE_COUNTED_EXPERIENCE_IN_CLAUSE,
        }
    }
    grammar::AfterSoftBreak<'_> {
        scan {
        }
        fact {
            has_comma => SOFT_BREAK_HAS_COMMA,
            fresh_utterance => SOFT_BREAK_FRESH_UTTERANCE,
        }
    }
    grammar::ScopeCues<'_> {
        scan {
            literary_line => LITERARY_LINE,
        }
        fact {
            written_line => WRITTEN_LINE,
            invocation_in_line => INVOCATION_IN_LINE,
        }
    }
}

impl<'a> grammar::PreviousCues<'a> {
    pub fn previous_tari_to_head(&self) -> Option<&'a Token> {
        let (env, index) = self.lazy.env_and_index()?;
        let previous = &env.segments[index.checked_sub(1)?];
        self.previous_tari_to().then(|| &env.tokens[previous.content.end - 1])
    }

    pub fn ha_mo_suru_kind(&self) -> Option<crate::conjugate::PredKind> {
        self.previous_verb_ha_mo.map(|_| {
            if self.previous_ha_mo_stative {
                crate::conjugate::PredKind::Descriptive
            } else {
                crate::conjugate::PredKind::Action
            }
        })
    }
}

impl grammar::NextContext<'_> {
    pub fn te_morau_receiver(&self) -> bool {
        self.next_is_te_morau()
            && !self.te_morau_causative()
            && self.lazy.scan(BoolScan::TE_MORAU_RECEIVER_AHEAD)
    }

    pub fn topic_receives_at(&self, morau: &Token) -> bool {
        self.lazy.env().is_some_and(|env| {
            env.morau_bindings().iter().any(|binding| {
                binding.voice == MorauVoice::TopicReceives
                    && std::ptr::eq(&env.tokens[binding.morau], morau)
            })
        })
    }

    pub fn omou_discovery(&self) -> bool {
        self.thought_follow() == Some(grammar::ThoughtFollow::Tara) && self.lazy.get(BoolFact::OMOU_DISCOVERY)
    }
}

impl grammar::PreviousCues<'_> {
    pub fn no_case_argument_before(&self) -> bool {
        self.lazy.no_case_argument_before()
    }

    pub fn suppress_ends_conditional(&mut self) {
        self.lazy.force(BoolFact::PREVIOUS_ENDS_CONDITIONAL, false);
    }

    pub fn suppress_same_verb_with_ba(&mut self) {
        self.lazy.force(BoolFact::PREVIOUS_IS_SAME_VERB_WITH_BA, false);
    }

    pub fn inherit_first_chunk_facts(&mut self, outer: &grammar::PreviousCues<'_>) {
        for fact in FIRST_CHUNK_FACTS {
            self.lazy.copy_fact(fact, &outer.lazy);
        }
    }
}
