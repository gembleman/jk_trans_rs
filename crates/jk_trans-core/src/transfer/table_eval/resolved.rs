use crate::symbols::{SymbolId, symbol_of};
use jk_trans_rules_ir::table_index_ir::fixed::{
    KeyBucketIR, KeySourceIR, RowIndexIR, SecondIndexIR, TableIndexIR, TextKey,
};
use crate::transfer::rules_loaded;
use jk_trans_rules_ir::generate_schema::EnumValue;
use jk_trans_rules_ir::table_ir::fixed::{
    CellIR, CellShape, ColumnRole, CondIR, Key, PatMode, RowIR, TableIR, TestIR,
};
use std::collections::HashMap;

const FILTER_BITS_PER_KEY: usize = 8;

struct SymbolBuckets {
    present: Box<[u64]>,
    entries: Box<[(SymbolId, u32, u32)]>,
}

impl SymbolBuckets {
    fn new(entries: Box<[(SymbolId, u32, u32)]>) -> Self {
        let words = (entries.len() * FILTER_BITS_PER_KEY / 64 + 1).next_power_of_two();
        let mut present = vec![0u64; words].into_boxed_slice();
        for &(symbol, ..) in entries.iter() {
            let raw = symbol.raw() as usize;
            present[(raw / 64) & (words - 1)] |= 1 << (raw % 64);
        }
        SymbolBuckets { present, entries }
    }

    fn may_hold(&self, key: SymbolId) -> bool {
        let raw = key.raw() as usize;
        (self.present[(raw / 64) & (self.present.len() - 1)] >> (raw % 64)) & 1 != 0
    }
}
pub type SymbolLookup<'a> = &'a dyn Fn(&str) -> SymbolId;

pub struct SecondRows {
    pub key: TextKey,
    buckets: SymbolBuckets,
    rows: &'static [u16],
}

pub struct ResolvedRows {
    pub column: usize,
    pub source: KeySourceIR,
    buckets: SymbolBuckets,
    rows: &'static [u16],
    pub always: &'static [u16],
    pub second: Option<SecondRows>,
}

pub struct EnumPartition {
    pub column: usize,
    by_value: Box<[(EnumValue, Box<[u64]>)]>,
    free: Box<[u64]>,
    candidates_by_value: Box<[Option<ResolvedRows>]>,
    candidates_free: Option<ResolvedRows>,
}

const MIN_BASE_KEYED_ROWS: usize = 16;

pub struct BaseIndex {
    pub column: usize,
    by_base: HashMap<&'static str, Box<[u64]>>,
    unkeyed: Box<[u64]>,
}

impl BaseIndex {
    pub fn rows_for(&self, base: &str) -> &[u64] {
        self.by_base.get(base).unwrap_or(&self.unkeyed)
    }
}

#[derive(Clone, Copy, Default)]
struct BoundColumns {
    selecting: u64,
    required: u64,
}

pub struct ResolvedTable {
    pub bases: Option<BaseIndex>,
    pub rows: Option<ResolvedRows>,
    pub partition: Option<EnumPartition>,
    pub unique: Box<[(SymbolId, u16)]>,
    pub unique_keys: &'static [(&'static str, u16)],
    columns: usize,
    bound: Box<[BoundColumns]>,
    sets: Box<[Box<[SymbolId]>]>,
}

fn bucket_rows(buckets: &SymbolBuckets, rows: &'static [u16], key: SymbolId) -> Option<&'static [u16]> {
    if !buckets.may_hold(key) {
        return None;
    }
    let at = buckets.entries.binary_search_by_key(&key, |bucket| bucket.0).ok()?;
    let (_, start, len) = buckets.entries[at];
    Some(&rows[start as usize..(start + len) as usize])
}

impl ResolvedRows {
    pub fn bucket(&self, key: SymbolId) -> &'static [u16] {
        bucket_rows(&self.buckets, self.rows, key).unwrap_or(self.always)
    }

    pub fn keyed(&self, key: SymbolId) -> &'static [u16] {
        bucket_rows(&self.buckets, self.rows, key).unwrap_or(&[])
    }
}

impl SecondRows {
    pub fn bucket(&self, key: SymbolId) -> &'static [u16] {
        bucket_rows(&self.buckets, self.rows, key).unwrap_or(&[])
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EmptyBuckets {
    Kept,
    Dropped,
}

fn restricted_buckets(
    buckets: &SymbolBuckets,
    rows: &[u16],
    allowed: &[u64],
    empty: EmptyBuckets,
) -> (SymbolBuckets, Vec<u16>) {
    let mut kept_rows = Vec::new();
    let mut kept_buckets = Vec::with_capacity(buckets.entries.len());
    for &(symbol, start, len) in buckets.entries.iter() {
        let before = kept_rows.len();
        let wanted = rows[start as usize..(start + len) as usize].iter().copied();
        kept_rows.extend(wanted.filter(|row| row_allowed(allowed, usize::from(*row))));
        if empty == EmptyBuckets::Kept || kept_rows.len() > before {
            kept_buckets.push((symbol, before as u32, (kept_rows.len() - before) as u32));
        }
    }
    (SymbolBuckets::new(kept_buckets.into_boxed_slice()), kept_rows)
}

impl SecondRows {
    fn restricted_to(&self, allowed: &[u64]) -> SecondRows {
        let (buckets, rows) = restricted_buckets(&self.buckets, self.rows, allowed, EmptyBuckets::Dropped);
        SecondRows { key: self.key, buckets, rows: Box::leak(rows.into_boxed_slice()) }
    }
}

impl ResolvedRows {
    fn restricted_to(&self, allowed: &[u64]) -> ResolvedRows {
        let always: Vec<u16> =
            self.always.iter().copied().filter(|row| row_allowed(allowed, usize::from(*row))).collect();
        let empty = if always.is_empty() { EmptyBuckets::Dropped } else { EmptyBuckets::Kept };
        let (buckets, rows) = restricted_buckets(&self.buckets, self.rows, allowed, empty);
        ResolvedRows {
            column: self.column,
            source: self.source,
            buckets,
            rows: Box::leak(rows.into_boxed_slice()),
            always: Box::leak(always.into_boxed_slice()),
            second: self.second.as_ref().map(|second| second.restricted_to(allowed)),
        }
    }
}

impl EnumPartition {
    pub fn candidates(&self, value: EnumValue) -> Option<&ResolvedRows> {
        match self.by_value.iter().position(|(candidate, _)| *candidate == value) {
            Some(at) => self.candidates_by_value.get(at)?.as_ref(),
            None => self.candidates_free.as_ref(),
        }
    }

    pub fn allowed_rows(&self, value: EnumValue) -> &[u64] {
        self.by_value.iter().find(|(candidate, _)| *candidate == value).map_or(&self.free, |(_, rows)| rows)
    }
}

pub fn row_allowed(allowed: &[u64], row: usize) -> bool {
    allowed[row / u64::BITS as usize] >> (row % u64::BITS as usize) & 1 == 1
}

fn allow_row(allowed: &mut [u64], row: usize) {
    allowed[row / u64::BITS as usize] |= 1 << (row % u64::BITS as usize);
}

fn resolve_partition(table: &TableIR) -> Option<EnumPartition> {
    let column = table
        .columns
        .iter()
        .position(|column| column.role != ColumnRole::Require && matches!(column.shape, CellShape::Enum(_)))?;
    let words = table.rows.len().div_ceil(u64::BITS as usize);
    let mut by_value: Vec<(EnumValue, Vec<u64>)> = Vec::new();
    for row in table.rows {
        if let CellIR::Enum(values) = row.cells[column] {
            for value in values {
                if !by_value.iter().any(|(candidate, _)| candidate == value) {
                    by_value.push((*value, vec![0; words]));
                }
            }
        }
    }
    let mut free = vec![0; words];
    for (at, row) in table.rows.iter().enumerate() {
        match row.cells[column] {
            CellIR::Free => {
                allow_row(&mut free, at);
                by_value.iter_mut().for_each(|(_, rows)| allow_row(rows, at));
            }
            CellIR::Enum(values) => {
                for value in values {
                    let rows = by_value.iter_mut().find(|(candidate, _)| candidate == value);
                    rows.into_iter().for_each(|(_, rows)| allow_row(rows, at));
                }
            }
            _ => {}
        }
    }
    let by_value = by_value.into_iter().map(|(value, rows)| (value, rows.into_boxed_slice())).collect();
    Some(EnumPartition {
        column,
        by_value,
        free: free.into_boxed_slice(),
        candidates_by_value: Box::new([]),
        candidates_free: None,
    })
}

fn restrict_candidates(partition: &mut EnumPartition, rows: &ResolvedRows) {
    partition.candidates_by_value =
        partition.by_value.iter().map(|(_, allowed)| Some(rows.restricted_to(allowed))).collect();
    partition.candidates_free = Some(rows.restricted_to(&partition.free));
}

impl ResolvedTable {
    pub fn surface_set(&self, row: usize, column: usize) -> &[SymbolId] {
        &self.sets[row * self.columns + column]
    }

    pub fn bound_columns(&self, row: usize, required: bool) -> impl Iterator<Item = usize> + Clone {
        let bound = self.bound[row];
        let columns = if required { bound.required } else { bound.selecting };
        std::iter::successors(Some(columns), |rest| Some(rest & rest.wrapping_sub(1)))
            .take_while(|rest| *rest != 0)
            .map(|rest| rest.trailing_zeros() as usize)
    }

    pub fn unique_row(&self, key: SymbolId) -> Option<usize> {
        if key == SymbolId::NONE {
            return None;
        }
        let at = self.unique.binary_search_by_key(&key, |entry| entry.0).ok()?;
        Some(usize::from(self.unique[at].1))
    }
}

pub fn set_contains(set: &[SymbolId], symbol: SymbolId) -> bool {
    symbol != SymbolId::NONE && set.binary_search(&symbol).is_ok()
}

fn sorted_symbols<'a>(texts: impl Iterator<Item = &'a str>, lookup: SymbolLookup) -> Option<Vec<SymbolId>> {
    let mut symbols = Vec::new();
    for text in texts {
        let symbol = lookup(text);
        if symbol == SymbolId::NONE {
            return None;
        }
        symbols.push(symbol);
    }
    symbols.sort_unstable();
    symbols.dedup();
    Some(symbols)
}

fn resolve_buckets(buckets: &[KeyBucketIR], lookup: SymbolLookup) -> Option<SymbolBuckets> {
    let mut resolved = Vec::with_capacity(buckets.len());
    for bucket in buckets {
        let symbol = lookup(bucket.key);
        if symbol == SymbolId::NONE {
            return None;
        }
        resolved.push((symbol, bucket.start, bucket.len));
    }
    resolved.sort_unstable_by_key(|bucket| bucket.0);
    if resolved.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(SymbolBuckets::new(resolved.into_boxed_slice()))
}

fn resolve_second(second: &SecondIndexIR, lookup: SymbolLookup) -> Option<SecondRows> {
    Some(SecondRows { key: second.key, buckets: resolve_buckets(second.buckets, lookup)?, rows: second.rows })
}

fn resolve_rows(index: &RowIndexIR, lookup: SymbolLookup) -> Option<ResolvedRows> {
    let second = match &index.second {
        Some(second) => Some(resolve_second(second, lookup)?),
        None => None,
    };
    Some(ResolvedRows {
        column: usize::from(index.column),
        source: index.source,
        buckets: resolve_buckets(index.buckets, lookup)?,
        rows: index.rows,
        always: index.always,
        second,
    })
}

fn bound_columns(table: &TableIR, row: &RowIR) -> BoundColumns {
    let mut bound = BoundColumns::default();
    for (at, (cell, column)) in row.cells.iter().zip(table.columns).enumerate() {
        if !matches!(cell, CellIR::Free) {
            let columns =
                if column.role == ColumnRole::Require { &mut bound.required } else { &mut bound.selecting };
            *columns |= 1 << at;
        }
    }
    bound
}

fn resolve_sets(table: &TableIR, lookup: SymbolLookup) -> Option<Box<[Box<[SymbolId]>]>> {
    let mut sets = Vec::with_capacity(table.rows.len() * table.columns.len());
    for row in table.rows {
        for cell in row.cells {
            sets.push(match cell {
                CellIR::Surface(texts) => sorted_symbols(texts.iter().copied(), lookup)?.into_boxed_slice(),
                _ => Box::default(),
            });
        }
    }
    Some(sets.into_boxed_slice())
}

fn resolve_unique(index: &TableIndexIR, lookup: SymbolLookup) -> Option<Box<[(SymbolId, u16)]>> {
    let mut unique = Vec::with_capacity(index.unique.len());
    for (key, row) in index.unique {
        let symbol = lookup(key);
        if symbol == SymbolId::NONE {
            return None;
        }
        unique.push((symbol, *row));
    }
    unique.sort_unstable_by_key(|entry| entry.0);
    Some(unique.into_boxed_slice())
}

fn required_bases(cond: &CondIR) -> Option<Vec<&'static str>> {
    let mut bases = Vec::new();
    for term in cond.terms {
        let texts = term.iter().find_map(|atom| match atom.test {
            TestIR::Field { key: Key::Text(TextKey::LemmaBase), patterns } if !atom.negated => patterns
                .iter()
                .map(|pat| matches!(pat.mode, PatMode::Equal | PatMode::Exact).then_some(pat.text))
                .collect::<Option<Vec<_>>>(),
            _ => None,
        })?;
        bases.extend(texts);
    }
    (!cond.terms.is_empty()).then_some(bases)
}

fn first_bases(cell: &CellIR) -> Option<Vec<&'static str>> {
    match cell {
        CellIR::Sequence(positions) => required_bases(&positions.first()?.cond),
        _ => None,
    }
}

fn column_base_index(table: &TableIR, column: usize) -> Option<BaseIndex> {
    let keys: Vec<_> = table.rows.iter().map(|row| first_bases(&row.cells[column])).collect();
    if keys.iter().flatten().count() < MIN_BASE_KEYED_ROWS {
        return None;
    }
    let words = table.rows.len().div_ceil(u64::BITS as usize);
    let mut unkeyed = vec![0; words];
    for (at, _) in keys.iter().enumerate().filter(|(_, key)| key.is_none()) {
        allow_row(&mut unkeyed, at);
    }
    let mut by_base: HashMap<&'static str, Box<[u64]>> = HashMap::new();
    for (at, key) in keys.iter().enumerate() {
        for base in key.iter().flatten() {
            let rows = by_base.entry(base).or_insert_with(|| unkeyed.clone().into_boxed_slice());
            allow_row(rows, at);
        }
    }
    Some(BaseIndex { column, by_base, unkeyed: unkeyed.into_boxed_slice() })
}

fn resolve_base_index(table: &TableIR) -> Option<BaseIndex> {
    table
        .columns
        .iter()
        .enumerate()
        .filter(|(_, definition)| definition.role != ColumnRole::Require)
        .find_map(|(column, _)| column_base_index(table, column))
}

fn resolve(table: &TableIR, index: &'static TableIndexIR, lookup: SymbolLookup) -> Option<ResolvedTable> {
    assert!(table.columns.len() <= u64::BITS as usize, "{}: more than 64 columns", table.id);
    let rows = match &index.rows {
        Some(rows) => Some(resolve_rows(rows, lookup)?),
        None => None,
    };
    let mut partition = resolve_partition(table);
    if let (Some(partition), Some(rows)) = (partition.as_mut(), rows.as_ref()) {
        restrict_candidates(partition, rows);
    }
    Some(ResolvedTable {
        bases: resolve_base_index(table),
        rows,
        partition,
        unique: resolve_unique(index, lookup)?,
        unique_keys: index.unique,
        columns: table.columns.len(),
        bound: table.rows.iter().map(|row| bound_columns(table, row)).collect(),
        sets: resolve_sets(table, lookup)?,
    })
}

pub fn row_position(table: &TableIR, row: &RowIR) -> usize {
    let at = (std::ptr::from_ref(row) as usize - table.rows.as_ptr() as usize) / std::mem::size_of::<RowIR>();
    debug_assert!(at < table.rows.len());
    at
}

#[track_caller]
fn resolved_table(table: &TableIR) -> Option<&'static ResolvedTable> {
    rules_loaded::resolved_table(table, |index| resolve(table, index, &symbol_of))
}

pub fn resolve_tables(
    tables: &'static [TableIR],
    indexes: &'static [TableIndexIR],
    lookup: SymbolLookup,
) -> Result<Vec<ResolvedTable>, String> {
    tables
        .iter()
        .zip(indexes)
        .map(|(table, index)| resolve(table, index, lookup).ok_or_else(|| unresolved_message(table)))
        .collect()
}

fn unresolved_message(table: &TableIR) -> String {
    format!("some index characters of lookup table `{}` are not in the symbol table", table.id)
}

pub fn indexed_table(table: &TableIR) -> &'static ResolvedTable {
    resolved_table(table).unwrap_or_else(|| panic!("table index resolved at load: {}", table.id))
}

pub fn check_resolved() -> Result<(), String> {
    match rules_loaded::lookup_tables().iter().find(|table| resolved_table(table).is_none()) {
        Some(table) => Err(unresolved_message(table)),
        None => Ok(()),
    }
}
