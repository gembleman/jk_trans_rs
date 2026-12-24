use super::*;
use super::row_sieve::{LineSieve, RowSieve};
use super::scan_index::{RowVisit, TokenRows};
use crate::lemma::TailKind;
use crate::transfer::{pattern_trace, rules_loaded};
use std::cmp::Ordering;
use std::num::NonZeroUsize;

type AnchorRow = (u16, u8);

pub type Anchors = StrMap<Vec<AnchorRow>>;

const NO_ANCHOR_ROWS: &[AnchorRow] = &[];

fn anchor_rows<'a>(anchors: &'a Anchors, key: &str) -> &'a [AnchorRow] {
    anchors.get(key).map_or(NO_ANCHOR_ROWS, Vec::as_slice)
}

const SYMBOL_WORD_BITS: u32 = u64::BITS;

#[derive(Default)]
struct SymbolWord {
    bits: u64,
    before: u32,
}

#[derive(Default)]
struct SymbolRows {
    words: Vec<SymbolWord>,
    rows: Vec<Vec<AnchorRow>>,
    holds_unnamed: bool,
}

fn symbol_bit(id: SymbolId) -> (usize, u64) {
    ((id.raw() / SYMBOL_WORD_BITS) as usize, 1 << (id.raw() % SYMBOL_WORD_BITS))
}

impl SymbolRows {
    fn of(anchors: &Anchors, symbols: &dyn Fn(&str) -> SymbolId) -> Self {
        let mut found = Self::default();
        let mut named = Vec::with_capacity(anchors.len());
        for (key, rows) in anchors {
            let id = symbols(key);
            if id.is_none() {
                found.holds_unnamed = true;
            } else {
                named.push((id, rows));
            }
        }
        named.sort_unstable_by_key(|&(id, _)| id);
        for (before, (id, rows)) in (0u32..).zip(named) {
            let (at, bit) = symbol_bit(id);
            if at >= found.words.len() {
                found.words.resize_with(at + 1, SymbolWord::default);
            }
            let word = &mut found.words[at];
            if word.bits == 0 {
                word.before = before;
            }
            word.bits |= bit;
            found.rows.push(rows.clone());
        }
        found
    }

    fn rows<'a>(&'a self, anchors: &'a Anchors, (id, key): (SymbolId, &str)) -> &'a [AnchorRow] {
        if id.is_none() {
            return if self.holds_unnamed { anchor_rows(anchors, key) } else { NO_ANCHOR_ROWS };
        }
        let (at, bit) = symbol_bit(id);
        match self.words.get(at) {
            Some(word) if word.bits & bit != 0 => {
                &self.rows[(word.before + (word.bits & (bit - 1)).count_ones()) as usize]
            }
            _ => NO_ANCHOR_ROWS,
        }
    }
}

#[derive(Default)]
pub struct AnchorSymbols {
    surface: SymbolRows,
    lemma: SymbolRows,
}

impl AnchorSymbols {
    fn of(
        (by_surface, by_lemma): (&Anchors, &Anchors),
        symbols: &dyn Fn(&str) -> SymbolId,
    ) -> Self {
        let surface = SymbolRows::of(by_surface, symbols);
        Self { surface, lemma: SymbolRows::of(by_lemma, symbols) }
    }
}

pub struct AnchoredRows<'a> {
    surface: &'a [AnchorRow],
    full_lemma: &'a [AnchorRow],
    untagged_lemma: &'a [AnchorRow],
}

pub fn anchored_rows<'a>(
    (by_surface, by_lemma): (&'a Anchors, &'a Anchors),
    symbols: &'a AnchorSymbols,
    token: &Token,
) -> AnchoredRows<'a> {
    let surface = match surface_for_match(token) {
        Cow::Borrowed(text) => symbols.surface.rows(by_surface, (token.surface.sym(), text)),
        Cow::Owned(elongation_base) => anchor_rows(by_surface, &elongation_base),
    };
    let lemma = &token.lemma;
    let untagged_lemma = match lemma.tail_kind() {
        TailKind::None => NO_ANCHOR_ROWS,
        TailKind::Sense | TailKind::Composite => {
            symbols.lemma.rows(by_lemma, (lemma.untagged_sym(), lemma.untagged()))
        }
    };
    AnchoredRows {
        surface,
        full_lemma: symbols.lemma.rows(by_lemma, (lemma.text().sym(), lemma.as_str())),
        untagged_lemma,
    }
}

fn take_first(rows: &mut &[AnchorRow]) -> Option<AnchorRow> {
    let (&first, rest) = rows.split_first()?;
    *rows = rest;
    Some(first)
}

impl Iterator for AnchoredRows<'_> {
    type Item = AnchorRow;

    fn next(&mut self) -> Option<AnchorRow> {
        if let Some(row) = take_first(&mut self.surface) {
            return Some(row);
        }
        let full = self.full_lemma.first().copied();
        let untagged = self.untagged_lemma.first().copied();
        match (full, untagged) {
            (Some(full), Some(untagged)) => match untagged.0.cmp(&full.0) {
                Ordering::Less => take_first(&mut self.untagged_lemma),
                Ordering::Equal => {
                    take_first(&mut self.untagged_lemma);
                    take_first(&mut self.full_lemma)
                }
                Ordering::Greater => take_first(&mut self.full_lemma),
            },
            (Some(_), None) => take_first(&mut self.full_lemma),
            (None, _) => take_first(&mut self.untagged_lemma),
        }
    }
}

pub struct Table {
    pub rows: Vec<Row>,
    sieve: RowSieve,
    pub by_surface: Anchors,
    pub by_lemma: Anchors,
    pub anchor_symbols: AnchorSymbols,
    pub scan: Vec<u16>,
    pub stretch_scan: Vec<u16>,
    pub scan_index: ScanIndex,
    pub bands: Vec<u32>,
}

fn first_slot_needs_stretch(slots: &[Slot]) -> bool {
    let is_stretch = |cond: &Cond| matches!(cond.kind, Kind::Stretch) && !cond.neg;
    let needs = |alt: &Vec<Cond>| alt.iter().any(is_stretch);
    slots.first().is_some_and(|slot| {
        slot.quant == Quant::One && !slot.alts.is_empty() && slot.alts.iter().all(needs)
    })
}

const STAGE_NAMES: [(Stage, &str); 4] = [
    (Stage::Lexical, "lexical"),
    (Stage::Analysis, "analysis"),
    (Stage::Grammar, "grammar"),
    (Stage::Branch, "branch"),
];

fn compile_active(stage: Stage) -> Result<Table, String> {
    rules_loaded::read_stage_once(stage, |pool, view| {
        ir_compile::compile_table_in(pool, view, band_plan::band_slots(stage), &symbol_of)
    })
}

#[track_caller]
fn compiled(stage: Stage) -> Result<&'static Table, &'static String> {
    rules_loaded::rewrite_table(stage, || compile_active(stage))
}

fn compiled_or_panic(stage: Stage) -> &'static Table {
    compiled(stage).unwrap_or_else(|error| panic!("{error}"))
}

pub fn table() -> &'static Table {
    compiled_or_panic(Stage::Lexical)
}

pub fn analysis_table() -> &'static Table {
    compiled_or_panic(Stage::Analysis)
}

pub fn grammar_table() -> &'static Table {
    compiled_or_panic(Stage::Grammar)
}

pub fn branch_table() -> &'static Table {
    compiled_or_panic(Stage::Branch)
}

pub fn check_tables() -> Result<(), String> {
    for (stage, name) in STAGE_NAMES {
        compiled(stage).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

pub fn dump_tables(kind: &str) -> Result<String, String> {
    if kind != "ir" {
        return Err(format!("the --rewrite-table-dump value is ir: {kind}"));
    }
    let mut out = String::new();
    for (stage, file) in [
        (Stage::Lexical, "lexical.rules"),
        (Stage::Analysis, "analysis.rules"),
        (Stage::Grammar, "grammar.rules"),
        (Stage::Branch, "branch.rules"),
    ] {
        let table = compile_active(stage).map_err(|error| format!("{file}: {error}"))?;
        out.push_str(&format!("== {file} ==\n"));
        out.push_str(&dump::dump(&table));
    }
    Ok(out)
}

pub fn rule_rows(stage: &str) -> Vec<&'static str> {
    let table = match stage {
        "lexical" => table(),
        "analysis" => analysis_table(),
        "branch" => branch_table(),
        _ => grammar_table(),
    };
    table.rows.iter().map(|row| row.id).collect()
}

pub fn log_rewrite(stage: &'static str, row: &Row, at: usize) {
    if rule_log::enabled() {
        rule_log::push(RuleEvent::Rewrite { stage, id: row.id, at: at as u32 });
    }
}

impl Table {
    pub fn token_rows(&self, token: &Token) -> TokenRows {
        self.scan_index.memoized_rows(token, |rows| {
            let anchors = (&self.by_surface, &self.by_lemma);
            rows.extend(anchored_rows(anchors, &self.anchor_symbols, token).map(|(row, slot)| RowVisit { row, slot }));
            self.scan_index.walk_candidates(token, |row| rows.push(RowVisit { row, slot: 0 }));
            rows.sort_by_key(|visit| self.band_of(visit));
        })
    }

    fn band_of(&self, visit: &RowVisit) -> usize {
        self.sieve.band_of(visit.row)
    }

    pub fn rows_from_band<'r>(&self, rows: &'r [RowVisit], from_band: usize) -> &'r [RowVisit] {
        &rows[rows.partition_point(|visit| self.band_of(visit) < from_band)..]
    }

    pub fn rows_in_band<'r>(&self, rows: &'r [RowVisit], band: usize) -> &'r [RowVisit] {
        let rows = self.rows_from_band(rows, band);
        &rows[..rows.partition_point(|visit| self.band_of(visit) == band)]
    }

    pub fn line_sieve<'t>(
        &self,
        tokens: impl DoubleEndedIterator<Item = &'t Token> + ExactSizeIterator + Clone,
    ) -> Option<LineSieve> {
        (!vacant_probe::armed() && !pattern_trace::enabled()).then(|| LineSieve::of(tokens))
    }

    pub fn sieve_admits(&self, row_no: u16, at: (&LineSieve, usize)) -> bool {
        self.sieve.admits(row_no, at)
    }
}

#[derive(Clone, Copy)]
struct BandEnds {
    first: usize,
    last: usize,
}

pub struct BandCandidates<C> {
    from_band: usize,
    ends: Vec<Option<BandEnds>>,
    chained: Vec<(C, Option<NonZeroUsize>)>,
}

impl<C: Copy> BandCandidates<C> {
    fn empty(band_count: usize, from_band: usize) -> Self {
        Self { from_band, ends: vec![None; band_count], chained: Vec::new() }
    }

    fn push(&mut self, band: usize, candidate: C) {
        let at = self.chained.len();
        self.chained.push((candidate, None));
        match &mut self.ends[band] {
            Some(ends) => {
                self.chained[ends.last].1 = NonZeroUsize::new(at);
                ends.last = at;
            }
            none => *none = Some(BandEnds { first: at, last: at }),
        }
    }

    pub fn holds(&self, band: usize) -> bool {
        debug_assert!(band >= self.from_band);
        self.ends[band].is_some()
    }

    pub fn band(&self, band: usize) -> impl Iterator<Item = C> + '_ {
        debug_assert!(band >= self.from_band);
        let first = self.ends[band].map(|ends| ends.first);
        std::iter::successors(first, |&at| self.chained[at].1.map(NonZeroUsize::get))
            .map(|at| self.chained[at].0)
    }
}

pub fn collect_candidates<T, C, TokenOf, MakeCandidate>(
    table: &Table,
    (tokens, token_rows, from_band): (&[T], &[TokenRows], usize),
    token_of: TokenOf,
    candidate: MakeCandidate,
) -> BandCandidates<C>
where
    C: Copy,
    TokenOf: Fn(&T) -> &Token,
    MakeCandidate: Fn(&Row, u16, usize) -> C,
{
    let from_band = if vacant_probe::armed() { 0 } else { from_band };
    let mut found = BandCandidates::empty(table.bands.len(), from_band);
    let token_at = |index: usize| token_of(&tokens[index]);
    let line = table.line_sieve(tokens.iter().map(&token_of));
    for (j, rows) in token_rows.iter().enumerate() {
        for &RowVisit { row: row_no, slot } in table.rows_from_band(rows, from_band) {
            let Some(start) = j.checked_sub(usize::from(slot)) else { continue };
            let admitted = match &line {
                Some(line) => table.sieve_admits(row_no, (line, start)),
                None => table.rows[usize::from(row_no)].pos_gate_passes_at(tokens.len(), start, &token_at),
            };
            if admitted {
                let row = &table.rows[usize::from(row_no)];
                found.push(row.band, candidate(row, row_no, start));
            }
        }
    }
    found
}

pub enum RowAnchor {
    Scan,
    Indexed { surface: bool, slot: u8, values: Vec<&'static str> },
}

pub struct TableBuilder {
    rows: Vec<Row>,
    sieve: RowSieve,
    by_surface: Anchors,
    by_lemma: Anchors,
    scan: Vec<u16>,
    stretch_scan: Vec<u16>,
    bands: Vec<u32>,
}

impl TableBuilder {
    pub fn new(band_count: usize, capacity: usize) -> Self {
        Self {
            rows: Vec::with_capacity(capacity),
            sieve: RowSieve::default(),
            by_surface: StrMap::default(),
            by_lemma: StrMap::default(),
            scan: Vec::new(),
            stretch_scan: Vec::new(),
            bands: vec![0u32; band_count],
        }
    }

    pub fn push(&mut self, row: Row, anchor: RowAnchor, neighbours: &[NeighbourGate]) {
        let row_no = u16::try_from(self.rows.len()).expect("row count exceeds u16");
        self.sieve.push(&row, &anchor, neighbours);
        match anchor {
            RowAnchor::Scan if first_slot_needs_stretch(&row.slots) => {
                self.stretch_scan.push(row_no)
            }
            RowAnchor::Scan => self.scan.push(row_no),
            RowAnchor::Indexed { surface, slot, values } => {
                let map = if surface { &mut self.by_surface } else { &mut self.by_lemma };
                for value in values {
                    let rows = map.entry(value).or_default();
                    if rows.last().is_none_or(|&(last, _)| last != row_no) {
                        rows.push((row_no, slot));
                    }
                }
            }
        }
        self.bands[row.band] += 1;
        self.rows.push(row);
    }

    pub fn finish(self, symbols: &dyn Fn(&str) -> SymbolId) -> Table {
        let scan_index = ScanIndex::build(&self.rows, &self.scan);
        let anchor_symbols = AnchorSymbols::of((&self.by_surface, &self.by_lemma), symbols);
        Table {
            anchor_symbols,
            rows: self.rows,
            sieve: self.sieve,
            by_surface: self.by_surface,
            by_lemma: self.by_lemma,
            scan: self.scan,
            stretch_scan: self.stretch_scan,
            scan_index,
            bands: self.bands,
        }
    }
}
