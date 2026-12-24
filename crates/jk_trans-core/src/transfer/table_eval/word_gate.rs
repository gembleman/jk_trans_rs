use std::borrow::Cow;

use super::handle::{Row, ShapeColumn, TableRef, table_of};
use crate::semantic_class;
use crate::symbol_table::sense_tag_base;
use crate::symbols::{SymbolId, symbol_of};
use crate::token::Token;
use crate::transfer::rewrite_table::matcher::surface_for_match;
use jk_trans_rules_ir::table_ir::fixed::{AtomIR, CellIR, CondIR, JoinMode, Key, Pat, PatMode, StepIR, TestIR, TextKey};
use jk_trans_rules_ir::table_ref::{Shape, col};

#[derive(Default, PartialEq)]
struct Clause {
    surfaces: Vec<u32>,
    lemmas: Vec<u32>,
}

type Postings = Vec<(u32, u32)>;

const MAX_CLASS_MEMBERS: usize = 64;

#[derive(Default)]
pub struct WordGateBuilder {
    clauses: Vec<Clause>,
}

pub struct WordGate {
    by_surface: Postings,
    by_lemma: Postings,
    clauses: usize,
}

pub struct RowNeeds(Vec<Box<[u32]>>);

pub struct PresentWords(Box<[u32]>);

pub struct LemmaGate(Option<Box<[u32]>>);

fn required_symbols(term: &[AtomIR], wanted: TextKey) -> Option<Vec<u32>> {
    term.iter().find_map(|atom| match atom.test {
        TestIR::Field { key: Key::Text(key), patterns } if !atom.negated && key == wanted => patterns
            .iter()
            .map(|pat| (matches!(pat.mode, PatMode::Equal | PatMode::Exact) && pat.has_symbol()).then_some(pat.sym))
            .collect(),
        _ => None,
    })
}

fn required_words(term: &[AtomIR]) -> Option<Clause> {
    if let Some(lemmas) = required_symbols(term, TextKey::Lemma) {
        return Some(Clause { lemmas, ..Clause::default() });
    }
    required_symbols(term, TextKey::Surface).map(|surfaces| Clause { surfaces, ..Clause::default() })
}

fn class_members(patterns: &[Pat]) -> Option<Vec<u32>> {
    let classes = patterns.iter().filter_map(|pat| semantic_class::class_by_name(pat.text));
    let members: Vec<u32> =
        classes.flat_map(semantic_class::members).map(|member| symbol_of(member).raw()).collect();
    (members.len() <= MAX_CLASS_MEMBERS).then_some(members)
}

fn required_words_or_class(term: &[AtomIR]) -> Option<Clause> {
    required_words(term).or_else(|| {
        term.iter().filter(|atom| !atom.negated).find_map(|atom| match atom.test {
            TestIR::Field { key: Key::SemClass, patterns } => {
                class_members(patterns).map(|lemmas| Clause { lemmas, ..Clause::default() })
            }
            TestIR::Field { key: Key::SemClassSurface, patterns } => {
                class_members(patterns).map(|surfaces| Clause { surfaces, ..Clause::default() })
            }
            _ => None,
        })
    })
}

type TermWords = fn(&[AtomIR]) -> Option<Clause>;

fn clause_of(cond: &CondIR, term_words: TermWords) -> Option<Clause> {
    if cond.terms.is_empty() {
        return None;
    }
    let mut clause = Clause::default();
    for term in cond.terms {
        let words = term_words(term)?;
        clause.lemmas.extend(words.lemmas);
        clause.surfaces.extend(words.surfaces);
    }
    Some(clause)
}

fn required_lemmas(cell: &CellIR) -> Option<Vec<u32>> {
    let CellIR::Token(ref cond) = *cell else { return None };
    clause_of(cond, required_words).filter(|clause| clause.surfaces.is_empty()).map(|clause| clause.lemmas)
}

fn takes_token(step: &StepIR) -> bool {
    let until = step.join.is_some_and(|join| join.mode == JoinMode::Until);
    step.mark.is_none() && !step.peek && !until && step.min > 0
}

fn token_conditions(cell: &CellIR) -> Vec<CondIR> {
    match *cell {
        CellIR::Window(steps) => steps.iter().filter(|step| takes_token(step)).map(|step| step.cond).collect(),
        CellIR::Sequence(positions) => positions.iter().map(|position| position.cond).collect(),
        _ => Vec::new(),
    }
}

fn required_clauses(cell: &CellIR) -> Vec<Clause> {
    let conditions = token_conditions(cell);
    let clauses = |term_words: TermWords| -> Vec<Clause> {
        conditions.iter().filter_map(|cond| clause_of(cond, term_words)).collect()
    };
    let by_word = clauses(required_words);
    if by_word.is_empty() { clauses(required_words_or_class) } else { by_word }
}

fn sorted_postings(clauses: &[Clause], symbols: fn(&Clause) -> &[u32]) -> Postings {
    let mut postings: Postings = clauses
        .iter()
        .enumerate()
        .flat_map(|(at, clause)| symbols(clause).iter().map(move |&symbol| (symbol, at as u32)))
        .collect();
    postings.sort_unstable();
    postings.dedup();
    postings
}

fn mark_present(postings: &Postings, symbol: u32, end: u32, present: &mut [u32]) {
    let from = postings.partition_point(|posting| posting.0 < symbol);
    for &(_, clause) in postings[from..].iter().take_while(|posting| posting.0 == symbol) {
        present[clause as usize] = end;
    }
}

fn shortened_surface_symbol(base: &str) -> SymbolId {
    let symbol = symbol_of(base);
    if symbol.is_none() { sense_tag_base(base).map_or(symbol, symbol_of) } else { symbol }
}

impl WordGateBuilder {
    pub fn needs<S: Shape>(&mut self, table: TableRef<S>, run: ShapeColumn<S, col::PrefixTokens>) -> RowNeeds {
        let rows = table_of(table).rows.iter();
        RowNeeds(rows.map(|row| self.numbered(required_clauses(&row.cells[run.index()]))).collect())
    }

    fn numbered(&mut self, needed: Vec<Clause>) -> Box<[u32]> {
        needed
            .into_iter()
            .map(|clause| {
                let known = self.clauses.iter().position(|known| *known == clause);
                known.unwrap_or_else(|| {
                    self.clauses.push(clause);
                    self.clauses.len() - 1
                }) as u32
            })
            .collect()
    }

    pub fn finish(self) -> WordGate {
        WordGate {
            by_surface: sorted_postings(&self.clauses, |clause| &clause.surfaces),
            by_lemma: sorted_postings(&self.clauses, |clause| &clause.lemmas),
            clauses: self.clauses.len(),
        }
    }
}

impl WordGate {
    pub fn clause_count(&self) -> usize {
        self.clauses
    }

    pub fn present(&self, tokens: &[Token]) -> PresentWords {
        let mut present = vec![0; self.clauses].into_boxed_slice();
        for (end, token) in (1..).zip(tokens) {
            let surface = match surface_for_match(token) {
                Cow::Owned(base) => shortened_surface_symbol(&base),
                Cow::Borrowed(_) => token.surface_sym(),
            };
            mark_present(&self.by_surface, surface.raw(), end, &mut present);
            mark_present(&self.by_lemma, token.lemma_sym().raw(), end, &mut present);
            mark_present(&self.by_lemma, token.lemma.untagged_sym().raw(), end, &mut present);
        }
        PresentWords(present)
    }
}

impl PresentWords {
    pub fn found_clauses(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().filter(|&(_, &end)| end != 0).map(|(clause, _)| clause)
    }
}

impl RowNeeds {
    pub fn first_clause(&self, row: usize) -> Option<usize> {
        self.0[row].first().map(|&clause| clause as usize)
    }

    fn asks_no_more(&self, row: usize, than: usize) -> bool {
        self.0[row].iter().all(|clause| self.0[than].contains(clause))
    }

    pub fn least_demanding(&self, rows: impl IntoIterator<Item = usize>) -> Vec<usize> {
        let mut kept: Vec<usize> = Vec::new();
        for row in rows {
            if !kept.iter().any(|&known| self.asks_no_more(known, row)) {
                kept.retain(|&known| !self.asks_no_more(row, known));
                kept.push(row);
            }
        }
        kept
    }

    pub fn max_start_limit(&self, rows: &[usize], present: &PresentWords) -> u32 {
        rows.iter().map(|&row| self.start_limit(row, present)).max().unwrap_or(0)
    }

    pub fn start_limit(&self, row: usize, present: &PresentWords) -> u32 {
        let mut limit = u32::MAX;
        for &clause in &self.0[row] {
            limit = limit.min(present.0[clause as usize]);
            if limit == 0 {
                break;
            }
        }
        limit
    }

    pub fn possible_from(&self, row: usize, present: &PresentWords, from: usize) -> bool {
        self.0[row].iter().all(|&clause| present.0[clause as usize] as usize > from)
    }
}

impl LemmaGate {
    pub fn of_rows<S: Shape>(
        table: TableRef<S>,
        column: ShapeColumn<S, col::Token>,
        selected: impl Fn(Row<S>) -> bool,
    ) -> LemmaGate {
        let table = table_of(table);
        let rows = table.rows.iter().filter(|raw| selected(Row::in_table(table, raw)));
        let needed: Option<Vec<Vec<u32>>> = rows.map(|raw| required_lemmas(&raw.cells[column.index()])).collect();
        LemmaGate(needed.map(|lemmas| {
            let mut lemmas = lemmas.concat();
            lemmas.sort_unstable();
            lemmas.dedup();
            lemmas.into_boxed_slice()
        }))
    }

    pub fn admits(&self, token: &Token) -> bool {
        let spellings = [token.lemma_sym(), token.lemma.untagged_sym()];
        self.0.as_ref().is_none_or(|lemmas| spellings.iter().any(|sym| lemmas.binary_search(&sym.raw()).is_ok()))
    }
}
