use crate::token::pos;
use std::ops::Range;
use std::sync::Arc;

use jk_trans_rules_ir::class_ir::ForkSource;
use jk_trans_rules_ir::fork_ir::{
    AfterTerm, Cell, LemmaTerm, SurfaceTerm, TokenCells, after_sequences, exempt_ops, negates, token_sequence,
};

use crate::Token;
use crate::data_table::DataTable;
use crate::rules_data::baked_rules_data;
use crate::token::PosClass;
use crate::ja_form::FormSet;
use crate::semantic_class::{self, SemClass};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

const TRIGGER_FIELD: &str = "trigger";
const AFTER_FIELD: &str = "after";
const ALT_FIELD: &str = "alt";
const BEFORE_FIELD: &str = "before";
const NEGATES_FIELD: &str = "negates";
const EXEMPT_OPS_FIELD: &str = "exempt_ops";

struct TokenPattern {
    pos: Cell<PosClass>,
    form: Cell<FormSet>,
    surface: Cell<SurfaceTerm<'static>>,
    lemma: Cell<LemmaTerm<'static>>,
    sem_class: Cell<SemClass>,
}

fn known<T>(cell: Cell<&str>, find: impl Fn(&str) -> Option<T>, kind: &str) -> Result<Cell<T>, String> {
    let find = |name: &str| find(name).ok_or_else(|| format!("unknown {kind} `{name}`"));
    let alternatives = cell.alternatives.into_iter().map(find).collect::<Result<_, _>>()?;
    Ok(Cell { negated: cell.negated, alternatives })
}

impl TokenPattern {
    fn of(cells: TokenCells<'static>) -> Result<Self, String> {
        let forms = cells.form.alternatives.iter().map(|term| term.forms).collect();
        Ok(Self {
            pos: known(cells.pos, PosClass::of_prefix, "part of speech")?,
            form: Cell { negated: cells.form.negated, alternatives: forms },
            surface: cells.surface,
            lemma: cells.lemma,
            sem_class: known(cells.sem_class, SemClass::from_name, "semantic class")?,
        })
    }

    fn matches(&self, token: &Token, trigger_lemmas: &[Arc<str>]) -> bool {
        self.pos.accepts(|&class| token.is(class))
            && self.form.accepts(|&forms| token.form.is_in(forms))
            && self.surface.accepts(|term| surface_matches(term, &token.surface))
            && self.lemma.accepts(|term| lemma_matches(term, token.lemma.as_str(), trigger_lemmas))
            && self.sem_class.accepts(|&class| semantic_class::has_sym(token.lemma.sym(), class))
    }
}

fn surface_matches(term: &SurfaceTerm<'_>, surface: &str) -> bool {
    match term {
        SurfaceTerm::Whole(word) => surface == word.text,
        SurfaceTerm::Suffix(suffix) => surface.ends_with(&*suffix.text),
    }
}

fn lemma_matches(term: &LemmaTerm<'_>, lemma: &str, trigger_lemmas: &[Arc<str>]) -> bool {
    match term {
        LemmaTerm::Word(word) => word.text == lemma,
        LemmaTerm::Trigger { index, .. } => trigger_lemmas.get(*index).is_some_and(|trigger| trigger.as_ref() == lemma),
    }
}

fn sequence(field: &'static str) -> Result<Vec<TokenPattern>, String> {
    token_sequence(field).map_err(|fault| fault.message)?.into_iter().map(TokenPattern::of).collect()
}

enum AfterPattern {
    LineEnd,
    Token(TokenPattern),
}

impl AfterPattern {
    fn of(term: AfterTerm<'static>) -> Result<Self, String> {
        match term {
            AfterTerm::LineEnd => Ok(Self::LineEnd),
            AfterTerm::Token(cells) => TokenPattern::of(cells).map(Self::Token),
        }
    }

    fn accepts(&self, next: Option<&NormalizedToken>) -> bool {
        match self {
            Self::LineEnd => next.is_none_or(|following| following.token.is(pos::SUPPLEMENTARY_SYMBOL)),
            Self::Token(token) => next.is_some_and(|following| token.matches(&following.token, &[])),
        }
    }
}

fn after_patterns(field: &'static str) -> Result<Vec<Vec<AfterPattern>>, String> {
    let sequences = after_sequences(field).map_err(|fault| fault.message)?;
    sequences.into_iter().map(|terms| terms.into_iter().map(AfterPattern::of).collect()).collect()
}

pub struct ForkRow {
    pub id: &'static str,
    trigger: Vec<TokenPattern>,
    before: Vec<TokenPattern>,
    after: Vec<Vec<AfterPattern>>,
    alt: Vec<TokenPattern>,
    exempt_ops: Vec<&'static str>,
    negates: bool,
    opening_pos: Option<u128>,
}

fn opening_pos(trigger: &[TokenPattern]) -> Option<u128> {
    let cell = &trigger.first()?.pos;
    let listed = !cell.negated && !cell.alternatives.is_empty();
    listed.then(|| cell.alternatives.iter().fold(0, |mask, class| mask | class.bits()))
}

impl ForkRow {
    fn parse(source: &ForkSource) -> Result<Self, String> {
        let located = |field: &'static str| move |reason: String| format!("fork {} ({field}): {reason}", source.id);
        let trigger = sequence(source.trigger).map_err(located(TRIGGER_FIELD))?;
        let before = match source.before {
            Some(cell) => sequence(cell).map_err(located(BEFORE_FIELD))?,
            None => Vec::new(),
        };
        let after = after_patterns(source.after).map_err(located(AFTER_FIELD))?;
        let alt = sequence(source.alt).map_err(located(ALT_FIELD))?;
        let exempt_ops = source.exempt_ops.map_or(Ok(Vec::new()), |cell| exempt_ops(cell).map_err(|fault| fault.message));
        let exempt_ops = exempt_ops.map_err(located(EXEMPT_OPS_FIELD))?;
        let negates = source.negates.map_or(Ok(false), |cell| negates(cell).map_err(|fault| fault.message));
        let negates = negates.map_err(located(NEGATES_FIELD))?;
        let opening_pos = opening_pos(&trigger);
        Ok(Self { id: source.id, trigger, before, after, alt, exempt_ops, negates, opening_pos })
    }

    fn may_open(&self, pos_classes: u128) -> bool {
        self.opening_pos.is_none_or(|opening| opening & pos_classes != 0)
    }

    fn follows(&self, tokens: &[NormalizedToken], from: usize) -> bool {
        self.after.iter().any(|sequence| {
            sequence.iter().enumerate().all(|(offset, pattern)| pattern.accepts(tokens.get(from + offset)))
        })
    }

    fn preceded(&self, tokens: &[NormalizedToken], start: usize) -> bool {
        start.checked_sub(self.before.len()).is_some_and(|from| {
            tokens[from..start].iter().zip(&self.before).all(|(normalized, pattern)| pattern.matches(&normalized.token, &[]))
        })
    }

    fn triggers_at(&self, row: usize, tokens: &[NormalizedToken], start: usize) -> Option<ForkHit> {
        let window = tokens.get(start..start + self.trigger.len())?;
        let matched = window
            .iter()
            .zip(&self.trigger)
            .all(|(normalized, pattern)| pattern.matches(&normalized.token, &[]));
        let source = window.first()?.source_range.start..window.last()?.source_range.end;
        (matched && self.preceded(tokens, start) && self.follows(tokens, start + self.trigger.len())).then(|| {
            let lemmas = window.iter().map(|normalized| normalized.token.lemma.arc()).collect();
            ForkHit { row, source, lemmas }
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForkHit {
    pub row: usize,
    source: Range<usize>,
    lemmas: Vec<Arc<str>>,
}

pub type ForkTable = Vec<ForkRow>;

fn load_table() -> Result<ForkTable, String> {
    baked_rules_data().fork_sources.iter().map(ForkRow::parse).collect()
}

pub static TABLE: DataTable<ForkTable> = DataTable::new(load_table);

pub fn fork_row(index: usize) -> &'static ForkRow {
    &TABLE.get()[index]
}

impl ForkRow {
    pub fn exempt_ops(&self) -> &[&'static str] {
        &self.exempt_ops
    }

    pub fn negates(&self) -> bool {
        self.negates
    }

    fn reads_as_alt(&self, hit: &ForkHit, document: &NormalizedDocument) -> bool {
        let source = &hit.source;
        let inside: Vec<&NormalizedToken> = document
            .tokens
            .iter()
            .filter(|normalized| normalized.source_range.start >= source.start && normalized.source_range.end <= source.end)
            .collect();
        let covers = inside.first().zip(inside.last()).is_some_and(|(first, last)| {
            first.source_range.start == source.start && last.source_range.end == source.end
        });
        covers
            && inside.len() == self.alt.len()
            && inside
                .iter()
                .zip(&self.alt)
                .all(|(normalized, pattern)| pattern.matches(&normalized.token, &hit.lemmas))
    }
}

pub fn find_forks(document: &NormalizedDocument) -> Vec<ForkHit> {
    let mut hits = Vec::new();
    let in_line = document.tokens.iter().fold(0, |mask, found| mask | found.token.pos.class());
    for (index, fork) in TABLE.get().iter().enumerate().filter(|(_, fork)| fork.may_open(in_line)) {
        hits.extend(row_hits(index, fork, document));
    }
    hits
}

fn row_hits(index: usize, fork: &ForkRow, document: &NormalizedDocument) -> impl Iterator<Item = ForkHit> {
    let tokens = &document.tokens;
    (0..tokens.len())
        .filter(move |&start| fork.may_open(tokens[start].token.pos.class()))
        .filter_map(move |start| fork.triggers_at(index, tokens, start))
}

impl ForkHit {
    pub fn reads_as_alt(&self, document: &NormalizedDocument) -> bool {
        fork_row(self.row).reads_as_alt(self, document)
    }

    pub fn present_in(&self, document: &NormalizedDocument) -> bool {
        row_hits(self.row, fork_row(self.row), document).any(|hit| hit == *self)
    }
}
