pub mod columns;
pub mod facets;
pub mod handle;
pub mod resolved;
pub mod static_tables;
pub mod window;
pub mod word_gate;

pub use handle::{
    Admitted, CandidateTables, admit, candidate_rows, matching, requires_hold, rows, select,
    select_admitted, select_unconfirmed,
};
pub(crate) use handle::traced_row;

use std::cell::OnceCell;
use std::fmt::{self, Display};
use std::marker::PhantomData;

use super::cond_eval;
use super::generate_table::frame_matches;
use super::pattern_trace::{self, Outcome, Phase, Record};
use super::ir::Frame;
use super::rewrite_table::guards;
use super::rewrite_table::{class_cond_hit, contains_hit, field_hit, wlsp_code_hit};
use super::token_origins::Origins;
use crate::noun_facet;
use crate::symbol_table::untagged_of;
use crate::symbols::{SymbolId, symbol_of};
use crate::token::Token;
use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum, SegKind, SentenceCue, Truth};
use jk_trans_rules_ir::table_index_ir::fixed::KeySourceIR;
use jk_trans_rules_ir::table_ir::fixed::{
    AtomIR, CellIR, CellShape, CondIR, FrameElem, Key, Pat, PatMode, PositionIR, Quantifier, RowIR,
    SelectPolicy, TableIR, TestIR, TextKey,
};
use jk_trans_rules_ir::table_ref::Shape;
use columns::{AfterEnum, EnumRank, EnumTest, ProbeColumns};
use handle::{Row, TableRef, table_of};
pub use facets::check_facets;
pub use resolved::check_resolved;
use resolved::{ResolvedRows, ResolvedTable, indexed_table, row_allowed, row_position, set_contains};

enum RowIndices {
    All(std::ops::Range<usize>),
    Bucket(std::slice::Iter<'static, u16>),
    Union(std::vec::IntoIter<usize>),
}

impl Iterator for RowIndices {
    type Item = usize;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::All(rows) => rows.next(),
            Self::Bucket(rows) => rows.next().map(|row| usize::from(*row)),
            Self::Union(rows) => rows.next(),
        }
    }
}

fn token_sym(token: &Token, key: TextKey) -> SymbolId {
    match key {
        TextKey::Surface => token.surface_sym(),
        TextKey::Lemma => token.lemma_sym(),
        _ => unreachable!(),
    }
}

fn union_rows(index: &ResolvedRows, symbols: &[SymbolId]) -> RowIndices {
    let mut rows: Vec<usize> = index.always.iter().map(|row| usize::from(*row)).collect();
    for symbol in symbols {
        rows.extend(index.bucket(*symbol).iter().map(|row| usize::from(*row)));
    }
    rows.sort_unstable();
    rows.dedup();
    RowIndices::Union(rows.into_iter())
}

fn bucket_with(rows: &'static [u16], extras: &[&'static [u16]]) -> RowIndices {
    if extras.iter().all(|extra| extra.is_empty()) {
        return RowIndices::Bucket(rows.iter());
    }
    let mut merged: Vec<usize> =
        rows.iter().chain(extras.iter().copied().flatten()).map(|row| usize::from(*row)).collect();
    merged.sort_unstable();
    merged.dedup();
    RowIndices::Union(merged.into_iter())
}

fn untagged_tail_base(lemma: &str) -> Option<&str> {
    let base = untagged_of(lemma);
    (base.len() != lemma.len()).then_some(base)
}

fn token_buckets(index: &'static ResolvedRows, token: Option<&Token>, key: TextKey) -> [&'static [u16]; 4] {
    let none_or = |key| token.map_or(SymbolId::NONE, |token| token_sym(token, key));
    let untagged = |key| match (key, token) {
        (TextKey::Lemma, Some(token)) if token.lemma.untagged_sym() != token.lemma_sym() => {
            Some(token.lemma.untagged_sym())
        }
        _ => None,
    };
    let second = index.second.as_ref();
    [
        index.bucket(none_or(key)),
        untagged(key).map_or(&[][..], |sym| index.keyed(sym)),
        second.map_or(&[][..], |second| second.bucket(none_or(second.key))),
        second.and_then(|second| untagged(second.key).map(|sym| second.bucket(sym))).unwrap_or(&[]),
    ]
}

fn token_candidates(index: &'static ResolvedRows, token: Option<&Token>, key: TextKey) -> RowIndices {
    let [rows, extras @ ..] = token_buckets(index, token, key);
    bucket_with(rows, &extras)
}

fn lemma_candidates(index: &'static ResolvedRows, lemma: Option<&str>) -> RowIndices {
    let base_rows = lemma.and_then(untagged_tail_base).map_or(&[][..], |base| index.keyed(symbol_of(base)));
    bucket_with(index.bucket(lemma.map_or(SymbolId::NONE, symbol_of)), &[base_rows])
}

fn none_or_text(bucket: Option<&str>) -> SymbolId {
    bucket.map_or(SymbolId::NONE, symbol_of)
}

fn indexed_candidates(index: &'static ResolvedRows, input: &ColumnInput) -> Option<RowIndices> {
    let rows = match (index.source, input) {
        (KeySourceIR::SurfaceRun, ColumnInput::SurfaceRun { symbols, .. }) => match *symbols {
            [] => index.always,
            [symbol] => index.bucket(*symbol),
            _ => return Some(union_rows(index, symbols)),
        },
        (KeySourceIR::Token(key), ColumnInput::Token(token)) => return Some(token_candidates(index, *token, key)),
        (KeySourceIR::FirstToken(key), ColumnInput::Tokens { tokens, .. }) => {
            return Some(token_candidates(index, tokens.first(), key));
        }
        (KeySourceIR::FactsLemma, ColumnInput::Facts(facts)) => return Some(lemma_candidates(index, facts.lemma)),
        (KeySourceIR::Text(mode), ColumnInput::Text(text)) => index.bucket(none_or_text(mode.input_bucket(text))),
        _ => return None,
    };
    Some(RowIndices::Bucket(rows.iter()))
}

const TRACED_TABLES: [&str; 7] = [
    "construction_frame",
    "construction_merge",
    "host_form",
    "compound_particle",
    "particle_limit",
    "particle_emphasis",
    "particle_degree",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum RealizationFailure {
    NoIndexKey,
    NoCandidate,
    HostPos,
    HostForm,
    StemOnly,
    GuardFailed,
    RequireRejected,
    Boundary,
    ShapeUnavailable,
    StemUnavailable,
    TailUnconsumed,
    RealizationFailed,
}

impl RealizationFailure {
    pub fn record(self, phase: Phase, site: &str, detail: impl FnOnce(&mut Record)) {
        pattern_trace::record(|record| {
            record.phase(phase).event("fail").text("site", site).result(Outcome::Failed).reason(self.into());
            detail(record);
        });
    }
}

pub fn enum_name<E: SchemaEnum>(value: E) -> &'static str {
    EnumValue::of(value).name()
}

fn is_traced_table(table: &TableIR) -> bool {
    pattern_trace::enabled() && TRACED_TABLES.contains(&table.id)
}

#[derive(Clone, Copy)]
struct Eval {
    table: &'static TableIR,
    resolved: &'static ResolvedTable,
    trace: bool,
}

impl Eval {
    fn new(table: &'static TableIR) -> Self {
        Self { table, resolved: indexed_table(table), trace: is_traced_table(table) }
    }

    fn record_table(&self, event: &str, outcome: Outcome, detail: impl FnOnce(&mut Record)) {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Interpret)
                .event(event)
                .unavailable("g")
                .text("table", self.table.id)
                .result(outcome);
            detail(record);
        });
    }

    fn surface_set(&self, row: &RowIR, column: usize) -> &'static [SymbolId] {
        self.resolved.surface_set(row_position(self.table, row), column)
    }

    fn base_rows(&self, inputs: &[ColumnInput], columns: Option<&[usize]>) -> Option<&'static [u64]> {
        let index = self.resolved.bases.as_ref().filter(|_| !self.trace)?;
        if columns.is_some_and(|columns| !columns.contains(&index.column)) {
            return None;
        }
        let ColumnInput::Tokens { tokens, .. } = inputs.get(index.column)? else { return None };
        Some(index.rows_for(tokens.first()?.lemma_base()))
    }

    fn allowed_rows(&self, inputs: &[ColumnInput]) -> Option<&'static [u64]> {
        let partition = self.resolved.partition.as_ref()?;
        match inputs.get(partition.column)? {
            ColumnInput::Enum(value) => Some(partition.allowed_rows(*value)),
            _ => None,
        }
    }

    fn partition_rows(&self, column: usize, value: EnumValue) -> Option<&'static ResolvedRows> {
        let partition = self.resolved.partition.as_ref().filter(|partition| partition.column == column)?;
        partition.candidates(value)
    }

    fn partitioned_candidates(&self, inputs: &[ColumnInput]) -> Option<RowIndices> {
        let partition = self.resolved.partition.as_ref()?;
        let ColumnInput::Enum(value) = inputs.get(partition.column)? else { return None };
        let rows = partition.candidates(*value)?;
        indexed_candidates(rows, inputs.get(rows.column)?)
    }

    fn candidate_rows(&self, inputs: &[ColumnInput], columns: Option<&[usize]>) -> RowIndices {
        let found = self
            .resolved
            .rows
            .as_ref()
            .filter(|index| columns.is_none_or(|columns| columns.contains(&index.column)))
            .and_then(|index| inputs.get(index.column).and_then(|input| indexed_candidates(index, input)));
        found.unwrap_or(RowIndices::All(0..self.table.rows.len()))
    }
}

pub trait ExactKeyed: Shape {}

pub struct UniqueIndex<S: ExactKeyed> {
    table: &'static TableIR,
    resolved: &'static ResolvedTable,
    shape: PhantomData<fn() -> S>,
}

impl<S: ExactKeyed> UniqueIndex<S> {
    pub fn of(handle: TableRef<S>) -> Self {
        let table = table_of(handle);
        UniqueIndex { table, resolved: indexed_table(table), shape: PhantomData }
    }

    pub fn get(&self, surface: &str) -> Option<Row<S>> {
        let at = self.resolved.unique_row(symbol_of(surface))?;
        Some(Row::in_table(self.table, &self.table.rows[at]))
    }

    pub fn keys(&self) -> impl Iterator<Item = &'static str> {
        self.resolved.unique_keys.iter().map(|(key, _)| *key)
    }
}

pub struct HeadAt<'a> {
    run: &'a [Token],
    head: &'a Token,
    before: usize,
    found: OnceCell<Option<usize>>,
}

impl<'a> HeadAt<'a> {
    pub fn new(run: &'a [Token], head: &'a Token, before: usize) -> Self {
        Self { run, head, before, found: OnceCell::new() }
    }

    pub fn head(&self) -> &'a Token {
        self.head
    }

    pub fn run(&self) -> &'a [Token] {
        self.run
    }

    pub fn index(&self) -> Option<usize> {
        *self.found.get_or_init(|| {
            let preceding = self.run.get(..self.before)?;
            preceding.iter().rposition(|token| std::ptr::eq(token, self.head))
        })
    }
}

#[derive(Clone, Copy)]
pub(in crate::transfer::table_eval) struct FactInput<'a> {
    pub lemma: Option<&'a str>,
    pub head: Option<&'a HeadAt<'a>>,
    pub fact: &'a dyn EnumTest,
    pub class: &'a dyn Fn(&str) -> bool,
}

#[derive(Clone, Copy, Default)]
pub struct Boundary {
    pub content_end: bool,
    pub segment_start: Option<SegKind>,
    pub segment_end: bool,
}

const ADJACENCY_WITHOUT_GAPS: &str =
    "adjacency asked without source gaps; the table lowering (undeclared caps) and demand_gaps rule this out";
const GAPS_TABLE_WITHOUT_GAPS: &str = "the table declares gaps but a caller supplies none";
const MARK_WITHOUT_MARKS: &str =
    "boundary or cue mark asked without providers; lowering demands `marks` and the input type supplies them";

#[derive(Clone, Copy)]
pub enum Gaps<'a> {
    Known { origins: Origins<'a>, base: usize },
    Unknown,
}

impl Gaps<'_> {
    pub fn gap_before(&self, index: usize) -> bool {
        match self {
            Gaps::Known { origins, base } => origins.gap_before(base + index),
            Gaps::Unknown => unreachable!("{ADJACENCY_WITHOUT_GAPS}"),
        }
    }

    pub fn allows(&self, adjacent: bool, index: usize) -> bool {
        !adjacent || !self.gap_before(index)
    }
}

#[derive(Clone, Copy)]
pub enum Marks<'a> {
    Known { boundary: &'a dyn Fn(usize) -> Boundary, cue: &'a dyn Fn(usize, SentenceCue) -> bool },
    Unknown,
}

impl Marks<'_> {
    pub fn boundary_at(&self, index: usize) -> Boundary {
        match self {
            Marks::Known { boundary, .. } => boundary(index),
            Marks::Unknown => unreachable!("{MARK_WITHOUT_MARKS}"),
        }
    }

    pub fn cue_before(&self, index: usize, cue: SentenceCue) -> bool {
        match self {
            Marks::Known { cue: holds, .. } => holds(index, cue),
            Marks::Unknown => unreachable!("{MARK_WITHOUT_MARKS}"),
        }
    }
}

pub(in crate::transfer::table_eval) enum ColumnInput<'a> {
    Facts(FactInput<'a>),
    Tokens {
        tokens: &'a [Token],
        gaps: Gaps<'a>,
        marks: Marks<'a>,
    },
    SurfaceRun { tokens: &'a [Token], symbols: &'a [SymbolId] },
    Text(&'a str),
    Token(Option<&'a Token>),
    Chain(&'a [Token]),
    Frames(&'a [Frame]),
    Enum(EnumValue),
    EnumAfter(&'a dyn AfterEnum),
    EnumFits(&'a dyn EnumTest),
    EnumOrder(&'a dyn EnumRank),
    Derived,
}

pub fn truth(holds: bool) -> Truth {
    if holds { Truth::Holds } else { Truth::Fails }
}

#[derive(Clone, Copy, Default)]
struct Derived<'a> {
    token: Option<&'a Token>,
    consumed: usize,
}

pub struct Selection {
    pub row: &'static RowIR,
    pub consumed: usize,
}

pub enum Lookup {
    Selected(Selection),
    NoCandidate,
    RequireRejected,
}

pub fn lemma_key_hit(pat: &Pat, key: &str) -> bool {
    pat.text == key || (pat.mode == PatMode::Equal && pat.text == untagged_of(key))
}

#[inline]
fn test_hit(test: &TestIR, token: &Token) -> bool {
    match test {
        TestIR::Field { key: Key::Extern, patterns } => {
            patterns.iter().any(|pat| guards::table_guard_by_name(pat.text, token))
        }
        TestIR::Field { key, patterns } => run_field_hit(*key, patterns, token, 0),
        TestIR::Contains { key, texts } => contains_hit(*key, texts, token),
        TestIR::Form(set) => token.form.is_in(*set),
        TestIR::Class { key, mask, set, min, max, span } => class_cond_hit(*key, *mask, set, *min, *max, *span, token),
        TestIR::NoToken | TestIR::Fact(_) => false,
    }
}

#[inline]
pub fn atom_hit(atom: &AtomIR, token: Option<&Token>) -> bool {
    cond_eval::atom_on(token, matches!(atom.test, TestIR::NoToken), atom.negated, |token| test_hit(&atom.test, token))
}

#[inline]
pub fn cond_hit(cond: &CondIR, token: Option<&Token>) -> bool {
    cond_eval::dnf(cond.terms, |atom| atom_hit(atom, token))
}

fn run_field_hit(
    key: Key,
    patterns: &[Pat],
    run: &(impl noun_facet::TokenRun + ?Sized),
    index: usize,
) -> bool {
    match key {
        Key::NounFacet => noun_facet::token_has_noun_facet(run, index, &facets::lowered(patterns)),
        Key::WlspCode => wlsp_code_hit(patterns, run, index),
        _ => field_hit(key, patterns, run.token_at(index)),
    }
}

fn head_field_hit(key: Key, patterns: &[Pat], head: &HeadAt) -> bool {
    head.index().is_some_and(|index| run_field_hit(key, patterns, head.run(), index))
}

fn fact_field_hit(key: Key, patterns: &[Pat], input: &FactInput) -> bool {
    match (key, input.lemma) {
        (Key::SemClass, _) => patterns.iter().any(|pat| (input.class)(pat.text)),
        (Key::Text(TextKey::Lemma), Some(lemma)) => patterns.iter().any(|pat| lemma_key_hit(pat, lemma)),
        _ => input.head.is_some_and(|head| head_field_hit(key, patterns, head)),
    }
}

fn fact_atom_hit(atom: &AtomIR, input: &FactInput) -> bool {
    let holds = match atom.test {
        TestIR::Fact(value) => input.fact.fits(value),
        TestIR::Field { key, patterns } => fact_field_hit(key, patterns, input),
        TestIR::Contains { .. } | TestIR::Form(_) | TestIR::Class { .. } | TestIR::NoToken => false,
    };
    holds != atom.negated
}

type FactMisses = Vec<(usize, &'static AtomIR)>;

fn facts_hit(cond: &CondIR, input: &FactInput, mut misses: Option<&mut FactMisses>) -> bool {
    cond.terms.is_empty()
        || cond.terms.iter().enumerate().any(|(group, term)| {
            let missed = term.iter().find(|atom| !fact_atom_hit(atom, input));
            if let (Some(atom), Some(misses)) = (missed, misses.as_deref_mut()) {
                misses.push((group, atom));
            }
            missed.is_none()
        })
}

struct AtomText<'a>(&'a AtomIR);

impl Display for AtomText<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.negated {
            formatter.write_str("!")?;
        }
        match self.0.test {
            TestIR::Fact(value) => write!(formatter, "{}.{}", value.kind.name(), value.name()),
            test => write!(formatter, "{test:?}"),
        }
    }
}

struct MissText<'a>(&'a FactMisses);

impl Display for MissText<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (place, (group, atom)) in self.0.iter().enumerate() {
            if place > 0 {
                formatter.write_str("|")?;
            }
            write!(formatter, "{group}:{}", AtomText(atom))?;
        }
        Ok(())
    }
}

fn cell_kind(cell: &CellIR) -> &'static str {
    match cell {
        CellIR::Free => "free",
        CellIR::Surface(_) => "surface",
        CellIR::Sequence(_) => "sequence",
        CellIR::Window(_) => "window",
        CellIR::Token(_) => "token",
        CellIR::Chain(..) => "chain",
        CellIR::Frames(_) => "frames",
        CellIR::Enum(_) => "enum",
        CellIR::Facts(_) => "facts",
    }
}

fn quantified_hit(quantifier: Quantifier, cond: &CondIR, chain: &[Token]) -> bool {
    let hit = |token: &Token| cond_hit(cond, Some(token));
    match quantifier {
        Quantifier::Any => chain.iter().any(hit),
        Quantifier::All => chain.iter().all(hit),
        Quantifier::NoneOf => !chain.iter().any(hit),
    }
}

fn sequence_hit(positions: &[PositionIR], tokens: &[Token], gaps: &Gaps) -> bool {
    let Some(window) = tokens.get(..positions.len()) else { return false };
    positions.iter().zip(window).enumerate().all(|(offset, (position, token))| {
        cond_hit(&position.cond, Some(token)) && gaps.allows(position.adjacent, offset)
    })
}

fn frames_hit(elems: &[FrameElem], frames: &[Frame]) -> bool {
    elems.len() == frames.len() && elems.iter().zip(frames).all(|(elem, frame)| frame_matches(frame, elem))
}

fn surface_hit(set: &[SymbolId], symbols: &[SymbolId]) -> bool {
    symbols.iter().any(|symbol| set_contains(set, *symbol))
}

fn surface_last_hit(set: &[SymbolId], symbols: &[SymbolId]) -> Option<usize> {
    symbols.iter().rposition(|symbol| set_contains(set, *symbol))
}

fn cell_hit(
    cell: &CellIR,
    shape: CellShape,
    input: &ColumnInput,
    derived: Derived,
    set: &[SymbolId],
    misses: Option<&mut FactMisses>,
) -> bool {
    match (cell, input) {
        (CellIR::Free, _) => true,
        (CellIR::Sequence(positions), ColumnInput::Tokens { tokens, gaps, .. }) => {
            let whole = shape != CellShape::WholeTokens || positions.len() == tokens.len();
            whole && sequence_hit(positions, tokens, gaps)
        }
        (CellIR::Window(steps), ColumnInput::Tokens { tokens, gaps, marks }) => {
            window::window_len(steps, tokens, gaps, marks).is_some()
        }
        (CellIR::Surface(_), ColumnInput::SurfaceRun { symbols, .. }) => surface_hit(set, symbols),
        (CellIR::Surface(texts), ColumnInput::Text(text)) => match shape {
            CellShape::TextKey(mode) => texts.iter().any(|key| mode.accepts(key, text)),
            _ => false,
        },
        (CellIR::Token(cond), ColumnInput::Token(token)) => cond_hit(cond, *token),
        (CellIR::Token(cond), ColumnInput::Derived) => cond_hit(cond, derived.token),
        (CellIR::Enum(values), ColumnInput::EnumAfter(after)) => values.contains(&after.value_after(derived.consumed)),
        (CellIR::Enum(values), ColumnInput::EnumFits(test)) => values.iter().any(|value| test.fits(*value)),
        (CellIR::Enum(values), ColumnInput::EnumOrder(order)) => values.iter().any(|value| order.rank(*value).is_some()),
        (CellIR::Chain(quantifier, cond), ColumnInput::Chain(chain)) => quantified_hit(*quantifier, cond, chain),
        (CellIR::Frames(elems), ColumnInput::Frames(frames)) => frames_hit(elems, frames),
        (CellIR::Enum(values), ColumnInput::Enum(value)) => values.contains(value),
        (CellIR::Facts(cond), ColumnInput::Facts(input)) => facts_hit(cond, input, misses),
        _ => false,
    }
}

fn consumed_of(eval: &Eval, row: &RowIR, column: usize, input: &ColumnInput) -> usize {
    match (row.cells[column], input) {
        (CellIR::Sequence(positions), _) => positions.len(),
        (CellIR::Window(steps), ColumnInput::Tokens { tokens, gaps, marks }) => {
            window::window_len(steps, tokens, gaps, marks).unwrap_or(0)
        }
        (CellIR::Surface(_), ColumnInput::SurfaceRun { symbols, .. }) => {
            surface_last_hit(eval.surface_set(row, column), symbols).map_or(0, |at| at + 1)
        }
        (CellIR::Surface(texts), ColumnInput::Text(text)) => match eval.table.columns[column].shape {
            CellShape::TextKey(mode) => texts.iter().filter_map(|key| mode.matched_chars(key, text)).max().unwrap_or(0),
            _ => 0,
        },
        _ => 0,
    }
}

fn outranks(eval: &Eval, challenger: &RowIR, holder: &RowIR, inputs: &[ColumnInput]) -> bool {
    let policies = eval.table.policies;
    for policy in policies {
        match policy {
            SelectPolicy::LongestTokens { column } => {
                let column = usize::from(*column);
                let (new, old) = (consumed_of(eval, challenger, column, &inputs[column]), consumed_of(eval, holder, column, &inputs[column]));
                if new != old {
                    return new > old;
                }
            }
            SelectPolicy::Sections { order } => {
                let (new, old) = (section_position(challenger, order), section_position(holder, order));
                if new != old {
                    return new < old;
                }
            }
            SelectPolicy::GroupOrder => {
                if challenger.group != holder.group {
                    return challenger.group < holder.group;
                }
            }
            SelectPolicy::HostOrder { column } => {
                let column = usize::from(*column);
                let (new, old) = (host_rank(challenger, column, &inputs[column]), host_rank(holder, column, &inputs[column]));
                if new != old {
                    return new < old;
                }
            }
            SelectPolicy::FileOrder | SelectPolicy::Unique => return false,
        }
    }
    false
}

fn host_rank(row: &RowIR, column: usize, input: &ColumnInput) -> usize {
    match (row.cells[column], input) {
        (CellIR::Enum(values), ColumnInput::EnumOrder(order)) => {
            values.iter().filter_map(|value| order.rank(*value)).min().unwrap_or(order.absent_rank())
        }
        (_, ColumnInput::EnumOrder(order)) => order.absent_rank(),
        _ => 0,
    }
}

fn section_position(row: &RowIR, order: &[u8]) -> usize {
    order.iter().position(|section| Some(*section) == row.result.section()).unwrap_or(order.len())
}

fn derived_of<'a>(eval: &Eval, shape: CellShape, row: &RowIR, inputs: &'a [ColumnInput]) -> Derived<'a> {
    let (CellShape::OptionalToken { after } | CellShape::DerivedEnum { after, .. }) = shape else {
        return Derived::default();
    };
    let consumed = consumed_of(eval, row, usize::from(after), &inputs[usize::from(after)]);
    let token = match &inputs[usize::from(after)] {
        ColumnInput::Tokens { tokens, .. } | ColumnInput::SurfaceRun { tokens, .. } => tokens.get(consumed),
        _ => None,
    };
    Derived { token, consumed }
}

fn record_column_failure(eval: &Eval, row: &RowIR, index: usize, misses: &FactMisses) {
    let column = &eval.table.columns[index];
    eval.record_table("guard", Outcome::Failed, |record| {
        record
            .text("row", row.id)
            .text("column", column.name)
            .text("role", column.role.keyword())
            .text("cell", cell_kind(&row.cells[index]));
        if !misses.is_empty() {
            record.display("missed", MissText(misses));
        }
    });
}

fn column_hit(eval: &Eval, row: &RowIR, index: usize, inputs: &[ColumnInput]) -> bool {
    if matches!(row.cells[index], CellIR::Free) {
        return true;
    }
    let shape = eval.table.columns[index].shape;
    let set: &[SymbolId] =
        if matches!(row.cells[index], CellIR::Surface(_)) { eval.surface_set(row, index) } else { &[] };
    let derived = derived_of(eval, shape, row, inputs);
    if !eval.trace {
        return cell_hit(&row.cells[index], shape, &inputs[index], derived, set, None);
    }
    let mut misses = FactMisses::new();
    let hit = cell_hit(&row.cells[index], shape, &inputs[index], derived, set, Some(&mut misses));
    if !hit {
        record_column_failure(eval, row, index, &misses);
    }
    hit
}

fn role_hit(eval: &Eval, row: &RowIR, inputs: &[ColumnInput], required: bool) -> bool {
    let columns = eval.resolved.bound_columns(row_position(eval.table, row), required);
    columns_hit(eval, row, columns, inputs)
}

fn columns_hit(
    eval: &Eval,
    row: &RowIR,
    columns: impl Iterator<Item = usize> + Clone,
    inputs: &[ColumnInput],
) -> bool {
    if eval.trace {
        return columns.clone().all(|index| column_hit(eval, row, index, inputs));
    }
    let single = |index: &usize| matches!(inputs[*index], ColumnInput::Enum(_) | ColumnInput::Token(_));
    columns.clone().filter(single).all(|index| column_hit(eval, row, index, inputs))
        && columns.filter(|index| !single(index)).all(|index| column_hit(eval, row, index, inputs))
}

fn is_run_key(shape: CellShape) -> bool {
    matches!(shape, CellShape::PrefixTokens | CellShape::SurfaceRun | CellShape::TextKey(_))
}

fn consumed_in(eval: &Eval, row: &RowIR, inputs: &[ColumnInput]) -> usize {
    let table = eval.table;
    let measured = table.policies.iter().find_map(|policy| match policy {
        SelectPolicy::LongestTokens { column } => Some(usize::from(*column)),
        SelectPolicy::Sections { .. }
        | SelectPolicy::GroupOrder
        | SelectPolicy::HostOrder { .. }
        | SelectPolicy::FileOrder
        | SelectPolicy::Unique => None,
    });
    let run_key = || table.columns.iter().position(|column| is_run_key(column.shape));
    measured.or_else(run_key).map_or(0, |column| consumed_of(eval, row, column, &inputs[column]))
}

fn demand_gaps(table: &TableIR, inputs: &[ColumnInput]) {
    let unknown = |input: &ColumnInput| matches!(input, ColumnInput::Tokens { gaps: Gaps::Unknown, .. });
    assert!(!table.caps.gaps || !inputs.iter().any(unknown), "{}: {GAPS_TABLE_WITHOUT_GAPS}", table.id);
}

pub(in crate::transfer::table_eval) struct MatchingRows<'p, S: Shape, const N: usize> {
    eval: Eval,
    candidates: RowIndices,
    probe: ProbeColumns<'p, S, N>,
}

impl<S: Shape, const N: usize> Iterator for MatchingRows<'_, S, N> {
    type Item = &'static RowIR;

    fn next(&mut self) -> Option<&'static RowIR> {
        let found = next_matching(&self.eval, &mut self.candidates, self.probe.inputs(), self.probe.requested());
        if self.eval.trace {
            record_yield(&self.eval, found);
        }
        found
    }
}

fn record_yield(eval: &Eval, found: Option<&RowIR>) {
    match found {
        Some(row) => eval.record_table("matching", Outcome::Hit, |record| {
            record.text("row", row.id);
        }),
        None => eval.record_table("matching", Outcome::Miss, |record| {
            record.reason(RealizationFailure::NoCandidate.into());
        }),
    }
}

fn next_matching(
    eval: &Eval,
    candidates: &mut RowIndices,
    inputs: &[ColumnInput],
    columns: &[usize],
) -> Option<&'static RowIR> {
    let table = eval.table;
    let bases = eval.base_rows(inputs, Some(columns));
    candidates
        .filter(|at| bases.is_none_or(|bases| row_allowed(bases, *at)))
        .map(|at| &table.rows[at])
        .find(|row| columns_hit(eval, row, columns.iter().copied(), inputs))
}

pub(in crate::transfer::table_eval) fn matching_rows<'p, S: Shape, const N: usize>(
    table: &'static TableIR,
    probe: ProbeColumns<'p, S, N>,
) -> MatchingRows<'p, S, N> {
    demand_gaps(table, probe.inputs());
    let eval = Eval::new(table);
    let candidates = eval.candidate_rows(probe.inputs(), Some(probe.requested()));
    MatchingRows { eval, candidates, probe }
}

fn choose_row(eval: &Eval, inputs: &[ColumnInput], admits: impl Fn(usize) -> bool) -> Option<&'static RowIR> {
    let table = eval.table;
    demand_gaps(table, inputs);
    let mut chosen: Option<&'static RowIR> = None;
    let partitioned = eval.partitioned_candidates(inputs);
    let allowed = if partitioned.is_some() { None } else { eval.allowed_rows(inputs) };
    let candidates = partitioned.unwrap_or_else(|| eval.candidate_rows(inputs, None));
    let bases = eval.base_rows(inputs, None);
    let top = table.policies.first();
    let first_wins = matches!(top, None | Some(SelectPolicy::FileOrder | SelectPolicy::Unique));
    for at in candidates {
        if allowed.is_some_and(|allowed| !row_allowed(allowed, at)) {
            continue;
        }
        if !admits(at) || bases.is_some_and(|bases| !row_allowed(bases, at)) {
            continue;
        }
        let row = &table.rows[at];
        let outranking = chosen.is_none_or(|holder| outranks(eval, row, holder, inputs));
        if outranking && role_hit(eval, row, inputs, false) {
            if eval.trace {
                record_choice(eval, row, chosen);
            }
            chosen = Some(row);
            if first_wins {
                break;
            }
        }
    }
    chosen
}

fn record_choice(eval: &Eval, row: &RowIR, displaced: Option<&RowIR>) {
    eval.record_table("choose", Outcome::Selected, |record| {
        record.text("row", row.id);
        match displaced {
            Some(holder) => record.text("displaced", holder.id),
            None => record.unavailable("displaced"),
        };
    });
}

fn record_lookup(eval: &Eval, mode: &str, outcome: Outcome, found: Option<(&RowIR, usize)>) {
    eval.record_table("lookup", outcome, |record| {
        record.text("mode", mode);
        match (outcome, found) {
            (Outcome::Selected, Some((row, consumed))) => {
                record.text("row", row.id).number("consumed", consumed);
            }
            (_, Some((row, _))) => {
                record.text("row", row.id).reason(RealizationFailure::RequireRejected.into());
            }
            (_, None) => {
                record.reason(RealizationFailure::NoCandidate.into());
            }
        }
    });
}

fn unconfirmed_selection(
    table: &'static TableIR,
    inputs: &[ColumnInput],
    admits: impl Fn(usize) -> bool,
) -> Option<Selection> {
    let eval = Eval::new(table);
    let Some(row) = choose_row(&eval, inputs, admits) else {
        if eval.trace {
            record_lookup(&eval, "unconfirmed", Outcome::Miss, None);
        }
        return None;
    };
    let consumed = consumed_in(&eval, row, inputs);
    if eval.trace {
        record_lookup(&eval, "unconfirmed", Outcome::Selected, Some((row, consumed)));
    }
    Some(Selection { row, consumed })
}

fn row_requires_hold(table: &'static TableIR, row: &RowIR, inputs: &[ColumnInput]) -> bool {
    let eval = Eval::new(table);
    let holds = role_hit(&eval, row, inputs, true);
    if eval.trace {
        let outcome = if holds { Outcome::Confirmed } else { Outcome::Rejected };
        eval.record_table("require", outcome, |record| {
            record.text("row", row.id);
            if !holds {
                record.reason(RealizationFailure::RequireRejected.into());
            }
        });
    }
    holds
}

fn lookup_with(eval: &Eval, inputs: &[ColumnInput], mode: &str, admits: impl Fn(usize) -> bool) -> Lookup {
    let Some(row) = choose_row(eval, inputs, admits) else {
        if eval.trace {
            record_lookup(eval, mode, Outcome::Miss, None);
        }
        return Lookup::NoCandidate;
    };
    if role_hit(eval, row, inputs, true) {
        let consumed = consumed_in(eval, row, inputs);
        if eval.trace {
            record_lookup(eval, mode, Outcome::Selected, Some((row, consumed)));
        }
        Lookup::Selected(Selection { row, consumed })
    } else {
        if eval.trace {
            record_lookup(eval, mode, Outcome::Rejected, Some((row, 0)));
        }
        Lookup::RequireRejected
    }
}

const UNBOUNDED_RUN: usize = usize::MAX;

fn longest_run(cell: &CellIR) -> usize {
    match cell {
        CellIR::Sequence(positions) => positions.len(),
        CellIR::Window(steps) => steps
            .iter()
            .map(|step| match (step.peek, step.mark) {
                (true, _) => 1,
                (false, Some(_)) => 0,
                (false, None) => usize::from(step.max),
            })
            .sum(),
        _ => UNBOUNDED_RUN,
    }
}

fn first_token_rows<'a>(
    table: &'static TableIR,
    partition: (usize, EnumValue),
    key_column: usize,
    tokens: &[Token],
    admits: impl Fn(usize) -> bool + 'a,
) -> Option<impl Iterator<Item = usize> + 'a> {
    let rows = Eval::new(table).partition_rows(partition.0, partition.1)?;
    let KeySourceIR::FirstToken(key) = rows.source else { return None };
    if rows.column != key_column {
        return None;
    }
    let buckets = token_buckets(rows, tokens.first(), key);
    Some(buckets.into_iter().flatten().map(|row| usize::from(*row)).filter(move |row| admits(*row)))
}

pub fn first_token_candidate_exists(
    table: &'static TableIR,
    partition: (usize, EnumValue),
    key_column: usize,
    tokens: &[Token],
    admits: impl Fn(usize) -> bool,
) -> bool {
    first_token_rows(table, partition, key_column, tokens, admits)
        .is_none_or(|mut rows| rows.next().is_some())
}

pub fn first_token_run_reach(
    table: &'static TableIR,
    partition: (usize, EnumValue),
    key_column: usize,
    tokens: &[Token],
    admits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let Some(rows) = first_token_rows(table, partition, key_column, tokens, admits) else {
        return Some(UNBOUNDED_RUN);
    };
    rows.map(|row| longest_run(&table.rows[row].cells[key_column])).max()
}

pub(in crate::transfer::table_eval) fn lookup(table: &'static TableIR, inputs: &[ColumnInput]) -> Lookup {
    lookup_with(&Eval::new(table), inputs, "full", |_| true)
}

pub(in crate::transfer::table_eval) fn lookup_admitted(
    table: &'static TableIR,
    inputs: &[ColumnInput],
    admits: impl Fn(usize) -> bool,
) -> Lookup {
    lookup_with(&Eval::new(table), inputs, "admitted", admits)
}
