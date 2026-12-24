use std::borrow::Cow;

use super::cursor::is_vacant_slot;
use super::matcher::surface_for_match;
use super::row::Row;
use super::table::RowAnchor;
use crate::rewrite_ir::Side as ContextSide;
use crate::symbols::{SymbolId, symbol_of};
use crate::token::Token;
use crate::transfer::rewrite_syntax::fixed::{Cond, Slot};
use crate::transfer::rewrite_syntax::token_cond::{Key, Kind, LemmaTest, PatMode};
use crate::transfer::rewrite_syntax::{Col, Quant};

const WORD_BITS: u32 = u64::BITS;
const LINE_WORDS: usize = 64;
const LINE_BITS: u32 = LINE_WORDS as u32 * WORD_BITS;

struct LineWords([u64; LINE_WORDS]);

impl LineWords {
    fn add_token(&mut self, token: &Token) {
        let surface = match surface_for_match(token) {
            Cow::Owned(base) => symbol_of(&base),
            Cow::Borrowed(_) => token.surface.sym(),
        };
        self.add(surface);
        self.add(token.lemma.text().sym());
        self.add(token.lemma.untagged_sym());
    }

    fn add(&mut self, id: SymbolId) {
        let bit = id.raw() % LINE_BITS;
        self.0[(bit / WORD_BITS) as usize] |= 1 << (bit % WORD_BITS);
    }

    fn may_hold(&self, symbol: u32) -> bool {
        let bit = symbol % LINE_BITS;
        self.0[(bit / WORD_BITS) as usize] & (1 << (bit % WORD_BITS)) != 0
    }
}

fn extend_all(symbols: &mut Vec<u32>, mut found: impl Iterator<Item = Option<u32>>) -> bool {
    let start = symbols.len();
    let every = found.all(|symbol| symbol.map(|symbol| symbols.push(symbol)).is_some());
    if !every {
        symbols.truncate(start);
    }
    every
}

fn add_symbols_of(cond: &Cond, symbols: &mut Vec<u32>) -> bool {
    if cond.neg {
        return false;
    }
    match &cond.kind {
        Kind::Field(Key::Text(Col::Surface | Col::Lemma), pats) => {
            let found = pats.iter().map(|pat| {
                let whole = matches!(pat.mode, PatMode::Equal | PatMode::Exact);
                (whole && pat.has_symbol()).then_some(pat.sym)
            });
            extend_all(symbols, found)
        }
        Kind::Lemma(pats) => {
            let found = pats.iter().map(|lemma| {
                let whole = matches!(lemma.test, LemmaTest::Whole | LemmaTest::Headword);
                (whole && lemma.pat.has_symbol()).then_some(lemma.pat.sym)
            });
            extend_all(symbols, found)
        }
        _ => false,
    }
}

fn clause_of(alts: &[Vec<Cond>]) -> Option<Vec<u32>> {
    let mut symbols = Vec::new();
    let every = alts.iter().all(|alt| alt.iter().any(|cond| add_symbols_of(cond, &mut symbols)));
    (every && !alts.is_empty()).then_some(symbols)
}

fn required(slots: &[Slot]) -> impl Iterator<Item = &Slot> {
    slots.iter().filter(|slot| slot.quant == Quant::One)
}

fn needed_words(row: &Row, anchor_slot: usize) -> Vec<Vec<u32>> {
    let own = row.slots.iter().enumerate()
        .filter(|&(at, slot)| slot.quant == Quant::One && at != anchor_slot)
        .map(|(_, slot)| &slot.alts);
    let around = row.ctx.iter().flat_map(|ctx| {
        let also = ctx.also.iter().flat_map(|(_, items)| required(items));
        required(&ctx.left).chain(required(&ctx.right)).chain(also).map(|slot| &slot.alts)
    });
    own.chain([&row.left.alts, &row.right]).chain(around).filter_map(|alts| clause_of(alts)).collect()
}

pub struct NeighbourGate {
    pub side: ContextSide,
    pub sees_vacant: bool,
    pub alts: Vec<u128>,
}

#[derive(Clone, Copy)]
enum GatePlace {
    LiveBefore,
    Cell(u8),
    LiveFrom(u8),
}

fn cell_offset(offset: usize) -> u8 {
    u8::try_from(offset).expect("rule cell number exceeds u8")
}

fn neighbour_place(gate: &NeighbourGate, row: &Row) -> Option<GatePlace> {
    let fixed_width = row.slots.iter().all(|slot| slot.quant == Quant::One).then_some(row.slots.len());
    match (gate.side, gate.sees_vacant) {
        (ContextSide::Left, true) => Some(GatePlace::Cell(0)),
        (ContextSide::Left, false) => Some(GatePlace::LiveBefore),
        (ContextSide::Right, true) => fixed_width.map(|width| GatePlace::Cell(cell_offset(width + 1))),
        (ContextSide::Right, false) => fixed_width.map(|width| GatePlace::LiveFrom(cell_offset(width))),
    }
}

struct ClassGate {
    place: GatePlace,
    alts_end: u32,
}

const LEAD_SYMBOLS: usize = 2;

struct RowEntry {
    lead_required: u128,
    lead_place: GatePlace,
    lead_symbols: Option<[u32; LEAD_SYMBOLS]>,
    band: u32,
    gates_end: u32,
    clauses_end: u32,
}

#[derive(Default)]
pub struct RowSieve {
    rows: Vec<RowEntry>,
    gates: Vec<ClassGate>,
    gate_alts: Vec<u128>,
    clause_ends: Vec<u32>,
    symbols: Vec<u32>,
}

fn at_end<T>(list: &[T]) -> u32 {
    u32::try_from(list.len()).expect("rule sieve cell exceeds u32")
}

impl RowSieve {
    pub fn push(&mut self, row: &Row, anchor: &RowAnchor, neighbours: &[NeighbourGate]) {
        let (anchor_slot, checked_by_scan) = match anchor {
            RowAnchor::Indexed { slot, .. } => (usize::from(*slot), false),
            RowAnchor::Scan => (0, true),
        };
        let own = row.pos_gate.iter()
            .filter(|gate| !(checked_by_scan && gate.slot == 0))
            .map(|gate| (GatePlace::Cell(gate.slot + 1), &*gate.alts));
        let around = neighbours.iter()
            .filter_map(|gate| neighbour_place(gate, row).map(|place| (place, &*gate.alts)));
        let mut gates: Vec<(GatePlace, &[u128])> = around.chain(own).collect();
        let lead = gates.iter().position(|(_, alts)| alts.len() == 1).map(|at| gates.remove(at));
        let (lead_place, lead_required) = lead.map_or((GatePlace::Cell(0), NO_CLASS), |(place, alts)| (place, alts[0]));
        for (place, alts) in gates {
            self.push_gate(place, alts);
        }
        let mut clauses = needed_words(row, anchor_slot);
        let short = clauses.iter().position(|clause| (1..=LEAD_SYMBOLS).contains(&clause.len()));
        let lead_symbols = short.map(|at| clauses.swap_remove(at)).map(|clause| [clause[0], clause[clause.len() - 1]]);
        for clause in clauses {
            self.symbols.extend(clause);
            self.clause_ends.push(at_end(&self.symbols));
        }
        self.rows.push(RowEntry {
            lead_required,
            lead_place,
            lead_symbols,
            band: u32::try_from(row.band).expect("band number exceeds u32"),
            gates_end: at_end(&self.gates),
            clauses_end: at_end(&self.clause_ends),
        });
    }

    fn push_gate(&mut self, place: GatePlace, alts: &[u128]) {
        self.gate_alts.extend_from_slice(alts);
        self.gates.push(ClassGate { place, alts_end: at_end(&self.gate_alts) });
    }

    pub fn band_of(&self, row_no: u16) -> usize {
        self.rows[usize::from(row_no)].band as usize
    }

    pub fn admits(&self, row_no: u16, (line, start): (&LineSieve, usize)) -> bool {
        let at = usize::from(row_no);
        let entry = &self.rows[at];
        if line.class_at(entry.lead_place, start) & entry.lead_required != entry.lead_required {
            return false;
        }
        if entry.lead_symbols.is_some_and(|symbols| !symbols.iter().any(|&symbol| line.words.may_hold(symbol))) {
            return false;
        }
        let (gates_from, clauses_from) = match at.checked_sub(1) {
            Some(before) => (self.rows[before].gates_end as usize, self.rows[before].clauses_end as usize),
            None => (0, 0),
        };
        (gates_from..entry.gates_end as usize).all(|gate| self.gate_passes(gate, line, start))
            && (clauses_from..entry.clauses_end as usize).all(|clause| self.clause_found(clause, &line.words))
    }

    fn gate_passes(&self, at: usize, line: &LineSieve, start: usize) -> bool {
        let gate = &self.gates[at];
        let from = at.checked_sub(1).map_or(0, |before| self.gates[before].alts_end as usize);
        let class = line.class_at(gate.place, start);
        self.gate_alts[from..gate.alts_end as usize].iter().any(|&required| class & required == required)
    }

    fn clause_found(&self, at: usize, words: &LineWords) -> bool {
        let from = at.checked_sub(1).map_or(0, |before| self.clause_ends[before] as usize);
        self.symbols[from..self.clause_ends[at] as usize].iter().any(|&symbol| words.may_hold(symbol))
    }
}

const NO_CLASS: u128 = 0;

pub struct LineSieve {
    words: LineWords,
    classes: Vec<u128>,
    live_before: Vec<u128>,
    live_from: Vec<u128>,
}

impl LineSieve {
    pub fn of<'t>(tokens: impl DoubleEndedIterator<Item = &'t Token> + ExactSizeIterator + Clone) -> Self {
        let len = tokens.len();
        let mut line = Self {
            words: LineWords([0; LINE_WORDS]),
            classes: Vec::with_capacity(len + 1),
            live_before: Vec::with_capacity(len + 1),
            live_from: vec![NO_CLASS; len + 1],
        };
        line.classes.push(NO_CLASS);
        line.live_before.push(NO_CLASS);
        let mut live = NO_CLASS;
        for token in tokens.clone() {
            line.words.add_token(token);
            let class = token.pos.class();
            line.classes.push(class);
            if !is_vacant_slot(token) {
                live = class;
            }
            line.live_before.push(live);
        }
        live = NO_CLASS;
        for (at, token) in tokens.enumerate().rev() {
            if !is_vacant_slot(token) {
                live = token.pos.class();
            }
            line.live_from[at] = live;
        }
        line
    }

    fn class_at(&self, place: GatePlace, start: usize) -> u128 {
        let (classes, at) = match place {
            GatePlace::LiveBefore => (&self.live_before, start),
            GatePlace::Cell(offset) => (&self.classes, start + usize::from(offset)),
            GatePlace::LiveFrom(offset) => (&self.live_from, start + usize::from(offset)),
        };
        classes.get(at).copied().unwrap_or(NO_CLASS)
    }
}
