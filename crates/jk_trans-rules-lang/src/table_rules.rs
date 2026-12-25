use jk_trans_rules_ir::bindings::TableBinding;
pub(crate) use jk_trans_rules_ir::bindings::{FIXED_TAIL_CATEGORY_COLUMN, FIXED_TAIL_FORM_COLUMN};
use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_rules_ir::limits::{MAX_CLOSE_FRAMES, MAX_TABLE_ROWS};
use jk_trans_rules_ir::value_text::whole;
use crate::cell_parse::Lists;
use crate::census;
use crate::cond_grammar;
use crate::cond_parse::{Names, SINGLE_TERM_MESSAGE, dnf_of_alts};
use crate::cond_profile::TABLE;
use crate::cst::SourceSpan;
use crate::repeated_values::repeated_message;
use crate::rewrite_syntax::token_cond::{Cond, Key, Kind, PatMode, TextKey};
use crate::syntax::{self, SyntaxError, SyntaxErrors};
use jk_trans_rules_ir::reader::{Phase, Reader};
use crate::diag::{Diagnostic, IdColumns};
use crate::rust_ident::{self, EmittedNames};
use crate::sources::{SourceGraph, SourceTree, Step, load_graph};
use crate::table_check::{Blame, Fault, RowChecker};
use crate::table_emit;
use crate::table_lint;
use crate::table_parse::{
    self, BodyInput, CellInput, GroupInput, Piece, ResolvedShape, RowInput, ShapeInput, Spot, TableHeader, TableInput,
    error_at,
};
use crate::table_run::{self, RowVariant, RowVariants};
use crate::unified::{TableFile, lower_tables_source};
use crate::uses::{self, Registry};
use crate::generate_parse;
use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum};
use jk_trans_rules_ir::lexicon_rules::{CollocationConj, CollocationEntry, CollocationMark, CompoundKind, CompoundWord};
use jk_trans_rules_ir::op_names::OP_NAMES;
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_data::{FollowRun, LoanGloss, NounHead, NounLink, TailNeed};
use jk_trans_rules_ir::table_ir::{
    Absorption, AtomIR, BaseRole, BoundaryMark, CapUse, CaseResult, CaseRole, CellIR, CellShape, ChainFinish, ChainTail, CondIR, ConstructionFrame, KeyMode,
    ConstructionMerge, ConstructionRecord, CoverForm, DeDefault, DeFinish, DeKind, DeSense, DetachedTail, EnumKind, FallbackEnding, FallbackTail, FixedPhrase, FixedTail, FrameElem, FrameLayer, FromSense, FunctionJosa,
    CompoundGate, GenitiveDrop, GenitivePair, JoinIR, JoinMode, JosaChain, LayerName, MergeRecord, NominalEmit, NominalWord, OpId, Origin, Particle, ParticleMood, ParticleSense, ParticleSenseKind, PhraseEmit, Polarity,
    PolarityPolicy, PositionIR, Politeness, PredKind, PredicateRole, Quantifier, QuoteForm, QuoteJosa, Realization,
    RelationName, ResultIR, ResultType, RowIR, ScopeJoin, SegKind, SelectPolicy, SentenceCue, StepIR, TableIR, TailAux, TailEnding, TailForms,
    TailJoin, TailRealization, Tense, TestIR, ThanMode, Truth, TypedFlag, VerbRealize,
};
use jk_trans_rules_ir::table_ir::{DeMoHeadKind, KotoHead, KotoOutcome, KotoWord, OrphanOutcome, PoliteFlags, PoliteTail, TameRole};
use jk_trans_rules_ir::table_ir::{NoChainAsk, NoChainForms, PoliteCloseForm};
use jk_trans_rules_ir::table_ir::{ClauseRel, CloseEnding, FrameName, FrameOutcome, PayloadPat};
use jk_trans_rules_ir::table_ir::{
    CauseKind, CausePoliteness, CauseSense, Connective, HostForm, ResultCausation, SchemaParticle,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;

mod affix_results;
mod bake_results;
mod compound_results;
mod data_results;

const FREE_CELL: &str = "_";
const SURFACE_CELL_SHAPE: &str = "a Surface cell is a quoted string (empty text \"\" only in a Whole key cell), and several can be joined with `|`";
const NO_OPS: &str = "e";
const NO_SOURCE: &str = "none";
const FRAME_REGULAR: &str = "regular";
const FRAME_PLAIN: &str = "plain";
const FRAME_LAYER_RESULT: &str = "Frame";
const FRAME_CLOSE_RESULT: &str = "Close";
const FRAME_LAYER_ARGS: usize = 3;
const FRAME_LAYER_WITH_ARGS: usize = 4;
const FRAME_PAST_FOLDED: &str = "past_folded";
const FRAME_DATES_PAST: &str = "dates_past";
const CLOSE_RELATION: &str = "Relation";
const WITH_ARG: &str = "with=";
const CLOSE_WITH_TENSE: &str = "tense";
const CLOSE_WITH_FOLD_TENSE: &str = "fold_tense";
const CLOSE_PLAIN_ARGS: usize = 2;
const CLOSE_WITH_ARGS: usize = 3;
const SOUND_FORM: &str = "Sound";
const ABSORBED_FORM: &str = "Absorbed";
const DEFER_OUTCOME: &str = "Defer";
const NO_TEXT: &str = "-";

pub(crate) const PEEK_PREFIX: &str = "peek ";
pub(crate) const ADJACENT_PREFIX: &str = "adj ";
const JOIN_WORDS: [(&str, JoinMode); 4] =
    [("joined", JoinMode::Run), ("until", JoinMode::Until), ("has", JoinMode::Has), ("ends", JoinMode::Ends)];
const REPEAT_SHAPE: &str = "repetition is `{n}` or `{n,m}` (0~255, m is 1 or more, n is m or less)";
const WINDOW_ORDER: &str = "a peek step comes only at the end and cannot have `{n,m}`, `joined` or `until`";
const UNTIL_SINGLE: &str = "`until` is used only once in a window, on a non-peek step";
const ADJACENT_STEP: &str = "the `adj` tag is used only on steps that consume a token (not on peek steps or boundary marks). write a boundary as `@adj` or `!@adj`";
const ADJACENT_CONDITION: &str = "a table condition does not use the condition word `adj`: write the `adj ` tag before a window step or the boundary mark `@adj` or `!@adj`";
const MARK_ALTERNATIVE_STEP: &str = "a `condition | boundary mark` alternative is used only on a peek step (on a token-consuming step the consumed width is undefined when the mark matches)";
const MARK_ALTERNATIVE_LAST: &str = "a `peek condition | boundary mark` alternative is used only on the last step of the window (if the mark matches, where the next peek looks is undefined)";
const WHOLE_STEPS: &str = "steps of a Tokens(whole) cell are one token each (no quantifier, joining or peek)";
const OR_WORD: &str = "|";
const NEGATION: char = '!';
const FIELD_SEPARATOR: char = '=';
const HEAD_TOKEN_ATOMS: &str = "l=·lx=·p=·sc=·scs=·nc=·nf=·wc=";
const OPEN_FORM_MARK: char = '@';
const MARK_CONTENT_END: &str = "@fn";
const MARK_INSIDE_FUNCTION: &str = "!@fn";
const MARK_SEGMENT: &str = "@seg";
const MARK_SEGMENT_OPEN: &str = "@seg(";
const MARK_CUE_OPEN: &str = "@cue(";
const MARK_ADJACENT: &str = "@adj";
const MARK_SEPARATED: &str = "!@adj";
const MARK_SHAPE: &str = "boundary marks are `@fn`, `!@fn`, `@seg`, `@seg(eojeol kind)`, `@cue(sentence cue)`, `!@cue(sentence cue)`, `@adj`, `!@adj`";

pub struct TableProgram<'s> {
    pub root: String,
    pub tables: Vec<TableIR<'s>>,
    pub shapes: Vec<String>,
    pub texts: Vec<(String, String)>,
    pub id_sites: HashMap<String, (String, usize)>,
    pub id_columns: IdColumns,
    pub guards: Vec<String>,
}

fn is_table_key(key: Key) -> bool {
    matches!(
        key,
        Key::Text(_)
            | Key::SemClass
            | Key::SemClassSurface
            | Key::NounClass
            | Key::NounFacet
            | Key::Mark
            | Key::FormKind
            | Key::WlspCode
            | Key::Extern
    )
}

fn is_head_token_key(key: Key) -> bool {
    matches!(
        key,
        Key::Text(TextKey::Lemma | TextKey::Pos)
            | Key::SemClass
            | Key::SemClassSuffix
            | Key::NounClass
            | Key::NounFacet
            | Key::WlspCode
    )
}

struct GuardedNames<'l, 's> {
    lists: &'l Lists<'s>,
    guards: &'l [String],
}

impl<'s> Names<'s> for GuardedNames<'_, 's> {
    fn words(&self, name: &str) -> Option<Vec<&'s str>> {
        self.lists.words(name)
    }
    fn cond(&self, name: &str) -> Option<&Vec<Vec<Cond<'s>>>> {
        self.lists.cond(name)
    }
    fn is_pattern(&self, name: &str) -> bool {
        self.lists.is_pattern(name)
    }
    fn is_class(&self, name: &str) -> bool {
        self.lists.is_class(name)
    }
    fn extern_guard(&self, name: &str) -> bool {
        self.guards.iter().any(|declared| declared == name)
    }
}

struct Resolver<'a, 's> {
    store: Store<'s>,
    lists: &'a Lists<'s>,
    guards: Vec<String>,
    file_names: HashMap<String, &'s str>,
    table_ids: HashMap<String, (String, usize)>,
    row_ids: HashMap<String, (String, usize)>,
    id_columns: IdColumns,
    emitted: EmittedNames,
    shape_owners: HashMap<String, TableBinding>,
    next_group: u32,
}

#[derive(Clone, Copy)]
enum IdSpace {
    RowsAndGroups,
    Tables,
}

fn named_under_group(row: &str, group: &str) -> bool {
    row.strip_prefix(group).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

struct GroupFrame<'c> {
    id: &'c str,
    alternatives: Vec<Vec<Piece<'c>>>,
    index: u32,
}

const FORK_SEPARATOR: char = '/';
const FORK_WIDTH: &str = "cells split with `/` must all have the same number of alternatives";
const FORK_RESULT: &str = "the results of a row split with `/` must be one or as many as the alternatives";
const FORK_SUFFIX: &str = "alternatives of the first cell split with `/` must be [A-Za-z0-9_] words (they become row ID tails)";

struct RowFork<'c> {
    suffix: Option<String>,
    cells: Vec<Piece<'c>>,
    result: Piece<'c>,
}

struct PlannedRow<'c> {
    parts: Vec<Piece<'c>>,
    result: Piece<'c>,
    numbered: String,
    variants: RowVariants<'c>,
}

struct ExpandedRow<'a> {
    parts: &'a [Piece<'a>],
    result: Piece<'a>,
    group: u32,
    id: &'a str,
    variant: &'a RowVariant<'a>,
    tag: Option<&'a str>,
}

fn row_forks<'c>(file: &'c str, row: &'c RowInput) -> Result<Vec<RowFork<'c>>, SyntaxError> {
    let result = Piece::of_cell(file, &row.result);
    let columns: Vec<Piece<'c>> = row.cells.iter().map(|cell| Piece::of_cell(file, cell)).collect();
    let choices: Vec<Vec<Piece<'c>>> =
        columns.iter().map(|column| column.split_top(FORK_SEPARATOR)).collect::<Result<_, _>>()?;
    let width = choices.iter().map(Vec::len).max().unwrap_or(1);
    if width == 1 {
        return Ok(vec![RowFork { suffix: None, cells: columns, result }]);
    }
    if let Some(odd) = choices.iter().find(|column| column.len() != 1 && column.len() != width) {
        return Err(error_at(odd[0], FORK_WIDTH));
    }
    let results = result.split_top(FORK_SEPARATOR)?;
    if results.len() != 1 && results.len() != width {
        return Err(error_at(result, FORK_RESULT));
    }
    let leading = choices.iter().find(|column| column.len() == width).expect("width > 1 means some column forks");
    let pick = |column: &Vec<Piece<'c>>, index: usize| column[if column.len() == 1 { 0 } else { index }];
    let mut forks = Vec::new();
    for (index, &lead) in leading.iter().enumerate() {
        let suffix = Some(table_run::id_word(lead, FORK_SUFFIX)?);
        let cells = choices.iter().map(|column| pick(column, index)).collect();
        forks.push(RowFork { suffix, cells, result: pick(&results, index) });
    }
    Ok(forks)
}

fn measured_cells<'a, 's>(header: &TableHeader, cells: &'a [CellIR<'s>]) -> Option<&'a CellIR<'s>> {
    let longest = header.policies.iter().find_map(|policy| match policy {
        SelectPolicy::LongestTokens { column } => Some(usize::from(*column)),
        _ => None,
    });
    let run_key = || header.columns.iter().position(|column| column.shape == CellShape::PrefixTokens);
    longest.or_else(run_key).and_then(|column| cells.get(column))
}

fn reject_peek_past_tail(header: &TableHeader, cells: &[CellIR], result: &ResultIR) -> Result<(), String> {
    let ResultIR::ChainTail(ChainTail::Continue { peek, .. }) = result else { return Ok(()) };
    let width = measured_cells(header, cells).map_or(0, CellIR::min_tokens);
    if usize::from(*peek) < width {
        return Ok(());
    }
    Err(format!("Continue peek {peek} must be less than the minimum tail token count {width} (it must consume at least one)"))
}

fn check_width(header: &TableHeader, file: &str, row: &RowInput, width: usize) -> Result<(), SyntaxError> {
    if width == header.columns.len() {
        return Ok(());
    }
    let names: Vec<String> = header.columns.iter().map(|column| format!("{} {}", column.role.keyword(), column.name)).collect();
    let message = format!("there are {width} cells (table declares {}: {})", header.columns.len(), names.join(", "));
    Err(row_error(file, row, message))
}

fn window_cells<'c>(header: &TableHeader, parts: &[Piece<'c>]) -> Vec<(usize, Piece<'c>)> {
    let holds_window = |shape: CellShape, part: &Piece| match shape {
        CellShape::PrefixTokens => true,
        CellShape::WholeTokens => part.text != FREE_CELL,
        _ => false,
    };
    let columns = header.columns.iter().zip(parts).enumerate();
    columns.filter(|(_, (column, part))| holds_window(column.shape, part)).map(|(index, (_, part))| (index, *part)).collect()
}

fn cells_error(
    file: &str,
    line: usize,
    fallback_column: usize,
    cells: &[CellInput],
    message: impl Into<String>,
) -> SyntaxError {
    let joined: Vec<&str> = cells.iter().map(|cell| cell.text.as_str()).collect();
    let first = cells.first();
    let (line, column) = first.map_or((line, fallback_column), |cell| (cell.line, cell.column));
    error_at(Piece::new(&joined.join(" ; "), Spot::new(file, line, column)), message)
}

fn row_error(file: &str, row: &RowInput, message: impl Into<String>) -> SyntaxError {
    cells_error(file, row.line, row.column, &row.cells, message)
}

fn culprit_in<'p>(piece: Piece<'p>, start: usize, end: usize) -> Piece<'p> {
    if start < end && end <= piece.text.len() {
        piece.slice(start, end)
    } else {
        piece
    }
}

impl<'s> Resolver<'_, 's> {
    fn origin(&mut self, file: &str, line: usize, column: usize) -> Origin<'s> {
        let store = self.store;
        let file = *self.file_names.entry(file.to_string()).or_insert_with(|| store.text(file));
        Origin { file, line: line as u32, column: column as u32 + 1 }
    }

    fn id_sites(self) -> HashMap<String, (String, usize)> {
        let mut sites = self.row_ids;
        sites.extend(self.table_ids);
        sites
    }

    fn unique(&mut self, kind: &str, piece: Piece, space: IdSpace) -> Result<(), SyntaxError> {
        let place = (piece.spot.file.to_string(), piece.spot.line);
        self.id_columns.record(piece.spot.file, piece.spot.line, piece.spot.column);
        let seen = match space {
            IdSpace::RowsAndGroups => &mut self.row_ids,
            IdSpace::Tables => &mut self.table_ids,
        };
        match seen.insert(piece.text.to_string(), place) {
            Some((file, first)) => Err(error_at(piece, format!("{kind} `{}` already exists at {file}:{first}", piece.text))),
            None => Ok(()),
        }
    }

    fn terms(&self, piece: Piece) -> Result<Vec<Vec<Cond<'s>>>, SyntaxError> {
        let culprit = |span: SourceSpan| culprit_in(piece, span.start as usize, span.end as usize);
        let expr = cond_grammar::cell(piece.text, TABLE)
            .map_err(|diag| error_at(culprit(diag.span), diag.message))?;
        let names = GuardedNames { lists: self.lists, guards: &self.guards };
        dnf_of_alts(&expr.alts, &names, self.store)
            .map_err(|reject| error_at(reject.span.map_or(piece, culprit), reject.message))
    }

    fn cond(&self, piece: Piece) -> Result<CondIR<'s>, SyntaxError> {
        if piece.text.is_empty() {
            return Err(error_at(piece, "condition is empty"));
        }
        let _source = census::source(piece.spot.file);
        let _reading = census::reading("table_cond", piece.text);
        let terms = self.terms(piece)?;
        let mut rows: Vec<&'s [AtomIR<'s>]> = Vec::new();
        for term in &terms {
            let mut atoms = term.iter().map(|cond| self.atom(piece, cond)).collect::<Result<Vec<_>, _>>()?;
            atoms.sort_by_key(|atom| matches!(atom.test, TestIR::Field { key: Key::Extern, .. }));
            rows.push(self.store.slice_from_iter(atoms));
        }
        Ok(CondIR { terms: self.store.slice_from_iter(rows) })
    }

    fn atom(&self, piece: Piece, cond: &Cond<'s>) -> Result<AtomIR<'s>, SyntaxError> {
        let culprit = culprit_in(piece, cond.range.start, cond.range.end);
        match &cond.kind {
            Kind::Field(key, _) if !is_table_key(*key) => {
                return Err(error_at(culprit, format!("key not allowed in a table condition: {}", key.name())));
            }
            Kind::Field(..) | Kind::Contains(..) | Kind::Class { .. } => {}
            Kind::Edge => return Ok(AtomIR { negated: cond.neg, test: TestIR::NoToken }),
            Kind::Adjacent => return Err(error_at(culprit, ADJACENT_CONDITION)),
            _ => return Err(error_at(culprit, "table conditions use only field comparisons (s l lb k p f t lx sc ss nc nf wc), contains(~), character class (s:class[a:b]) and BOS/EOS (VACANT is for rewrite context only)")),
        }
        let test = match (&cond.kind, FormSet::of_condition(&cond.kind)) {
            (_, Some(set)) => TestIR::Form(set),
            (Kind::Field(key, patterns), None) => {
                TestIR::Field { key: *key, patterns: self.store.slice_from_iter(patterns.iter().cloned()) }
            }
            (Kind::Contains(key, texts), None) => TestIR::Contains { key: *key, texts: self.store.slice(texts) },
            (Kind::Class { key, mask, set, min, max, span }, None) => {
                TestIR::Class { key: *key, mask: *mask, set, min: *min, max: *max, span: *span }
            }
            _ => unreachable!("condition kind filtered above"),
        };
        Ok(AtomIR { negated: cond.neg, test })
    }

    fn chain_cell(&self, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        let known: Vec<&str> = Quantifier::ALL.iter().map(|quantifier| quantifier.keyword()).collect();
        let Some(open) = piece.text.find('(').filter(|_| piece.text.ends_with(')')) else {
            return Err(error_at(piece, format!("a chain cell is `_` or `{}(condition)`", known.join("(condition)`·`"))));
        };
        let word = piece.slice(0, open).trim();
        let Some(quantifier) = Quantifier::ALL.into_iter().find(|quantifier| quantifier.keyword() == word.text) else {
            return Err(error_at(word, format!("quantifier is one of {}", known.join("·"))));
        };
        Ok(CellIR::Chain(quantifier, self.cond(piece.slice(open + 1, piece.text.len() - 1).trim())?))
    }

    fn frames_cell(&self, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        frame_elems(self.store, piece).map(CellIR::Frames)
    }

    fn surface_cell(&self, piece: Piece, empty_allowed: bool) -> Result<CellIR<'s>, SyntaxError> {
        let mut alternatives: Vec<&'s str> = Vec::new();
        for alternative in piece.split_top('|')? {
            match quoted_text(alternative)?.filter(|text| empty_allowed || !text.is_empty()) {
                Some(text) if alternatives.contains(&&*text) => {
                    return Err(error_at(alternative, repeated_message(&text)));
                }
                Some(text) => alternatives.push(self.store.text(&text)),
                None => return Err(error_at(alternative, SURFACE_CELL_SHAPE)),
            }
        }
        Ok(CellIR::Surface(self.store.slice_from_iter(alternatives)))
    }

    fn enum_cell(&self, kind: EnumKind, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        let mut values: Vec<EnumValue> = Vec::new();
        for alternative in piece.split_top('|')? {
            let Some(value) = EnumValue::from_name(kind, alternative.text) else {
                let known = kind.variant_names().join("·");
                return Err(error_at(alternative, format!("value not in {} (possible: {known})", kind.name())));
            };
            if values.contains(&value) {
                return Err(error_at(alternative, repeated_message(alternative.text)));
            }
            values.push(value);
        }
        Ok(CellIR::Enum(self.store.slice_from_iter(values)))
    }

    fn lexeme_cell(&self, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        let cond = self.cond(piece)?;
        let lexical = |atom: &AtomIR| match atom.test {
            TestIR::Field { key: Key::Text(TextKey::Lemma) | Key::SemClass, patterns } => patterns.iter().all(|pat| pat.mode == PatMode::Equal),
            _ => false,
        };
        if cond.terms.iter().flat_map(|term| term.iter()).all(lexical) {
            return Ok(CellIR::Facts(cond));
        }
        Err(error_at(piece, "a Lexeme cell uses only exact comparison l= and sc= atoms"))
    }

    fn fact_atom(&self, kind: EnumKind, word: Piece) -> Result<AtomIR<'s>, SyntaxError> {
        let negated = word.text.starts_with(NEGATION);
        let body = if negated { word.slice(NEGATION.len_utf8(), word.text.len()) } else { word };
        if let Some(value) = EnumValue::from_name(kind, body.text) {
            return Ok(AtomIR { negated, test: TestIR::Fact(value) });
        }
        if body.text.contains(FIELD_SEPARATOR) {
            return self.head_token_atom(word);
        }
        let known = kind.variant_names().join("·");
        Err(error_at(body, format!("value not in {} (possible: {known}·{HEAD_TOKEN_ATOMS})", kind.name())))
    }

    fn head_token_atom(&self, word: Piece) -> Result<AtomIR<'s>, SyntaxError> {
        let _source = census::source(word.spot.file);
        let _reading = census::reading("table_head_token", word.text);
        let terms = self.terms(word)?;
        let [conds] = terms.as_slice() else {
            return Err(error_at(word, SINGLE_TERM_MESSAGE));
        };
        match conds.as_slice() {
            [Cond { kind: Kind::Field(key, patterns), neg, .. }] if is_head_token_key(*key) => {
                let patterns = self.store.slice_from_iter(patterns.iter().cloned());
                Ok(AtomIR { negated: *neg, test: TestIR::Field { key: *key, patterns } })
            }
            [Cond { kind: Kind::Field(key, _), .. }] => {
                Err(error_at(word, format!("key not allowed in a Facts cell: {} (possible: {HEAD_TOKEN_ATOMS})", key.name())))
            }
            _ => Err(error_at(word, format!("a Facts cell condition is one {HEAD_TOKEN_ATOMS} atom"))),
        }
    }

    fn facts_cell(&self, kind: EnumKind, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        let mut terms: Vec<&'s [AtomIR<'s>]> = Vec::new();
        let mut atoms: Vec<AtomIR<'s>> = Vec::new();
        let mut close_term = |atoms: &mut Vec<AtomIR<'s>>, at: Piece| {
            if atoms.is_empty() {
                return Err(error_at(at, "empty term (both sides of `|` need a condition)"));
            }
            terms.push(self.store.slice_from_iter(std::mem::take(atoms)));
            Ok(())
        };
        for word in piece.split_top(' ')?.into_iter().filter(|word| !word.text.is_empty()) {
            if word.text == OR_WORD {
                close_term(&mut atoms, word)?;
            } else {
                atoms.push(self.fact_atom(kind, word)?);
            }
        }
        close_term(&mut atoms, piece)?;
        Ok(CellIR::Facts(CondIR { terms: self.store.slice_from_iter(terms) }))
    }

    fn split_join<'p>(&self, piece: Piece<'p>) -> Option<(Piece<'p>, JoinMode, Piece<'p>)> {
        JOIN_WORDS.iter().find_map(|(word, mode)| {
            let marker = format!(" {word} ");
            let at = piece.text.find(&marker)?;
            let list = piece.slice(at + marker.len(), piece.text.len()).trim();
            list.text.starts_with('"').then(|| (piece.slice(0, at).trim(), *mode, list))
        })
    }

    fn split_repeat<'p>(&self, piece: Piece<'p>) -> Result<(Piece<'p>, u8, u8), SyntaxError> {
        let open = piece.text.rfind('{').filter(|_| piece.text.ends_with('}'));
        let Some(open) = open else { return Ok((piece, 1, 1)) };
        let inner = &piece.text[open + 1..piece.text.len() - 1];
        let (low, high) = inner.split_once(',').unwrap_or((inner, inner));
        let parse = |text: &str| text.trim().parse::<usize>().ok().filter(|count| *count <= usize::from(u8::MAX));
        let (Some(min), Some(max)) = (parse(low), parse(high)) else {
            return Err(error_at(piece, REPEAT_SHAPE));
        };
        if max == 0 || min > max {
            return Err(error_at(piece, REPEAT_SHAPE));
        }
        Ok((piece.slice(0, open).trim(), min as u8, max as u8))
    }

    fn step(&self, piece: Piece) -> Result<StepIR<'s>, SyntaxError> {
        let _source = census::source(piece.spot.file);
        let _reading = census::reading("table_step", piece.text);
        if let Some(mark) = boundary_mark(piece)? {
            let cond = CondIR { terms: &[] };
            return Ok(StepIR { cond, min: 0, max: 0, peek: false, adjacent: false, join: None, mark: Some(mark) });
        }
        let (adjacent, piece) = match piece.strip_prefix(ADJACENT_PREFIX) {
            Some(rest) => (true, rest),
            None => (false, piece),
        };
        if adjacent && boundary_mark(piece)?.is_some() {
            return Err(error_at(piece, ADJACENT_STEP));
        }
        let (peek, piece) = match piece.strip_prefix(PEEK_PREFIX) {
            Some(rest) => (true, rest),
            None => (false, piece),
        };
        if peek && (adjacent || piece.strip_prefix(ADJACENT_PREFIX).is_some()) {
            return Err(error_at(piece, ADJACENT_STEP));
        }
        let (piece, mark) = split_mark_alternative(piece)?;
        if mark.is_some() && !peek {
            return Err(error_at(piece, MARK_ALTERNATIVE_STEP));
        }
        let (body, join) = match self.split_join(piece) {
            Some((body, mode, list)) => {
                let CellIR::Surface(texts) = self.surface_cell(list, false)? else { unreachable!("surface_cell yields Surface") };
                (body, Some(JoinIR { mode, texts }))
            }
            None => (piece, None),
        };
        let (body, min, max) = self.split_repeat(body)?;
        for (used, form) in [(adjacent, "step_adjacent"), (peek, "step_peek"), (mark.is_some(), "step_mark"), (join.is_some(), "step_join"), ((min, max) != (1, 1), "step_repeat")] {
            if used {
                census::form(form);
            }
        }
        Ok(StepIR { cond: self.cond(body)?, min, max, peek, adjacent, join, mark })
    }

    fn check_window(&self, piece: Piece, steps: &[StepIR]) -> Result<(), SyntaxError> {
        let first_peek = steps.iter().position(|step| step.peek).unwrap_or(steps.len());
        let tail_is_peek = steps[first_peek..].iter().all(|step| step.peek);
        let peek_is_plain = steps.iter().filter(|step| step.peek).all(|step| (step.min, step.max) == (1, 1) && step.join.is_none());
        if !(tail_is_peek && peek_is_plain) {
            return Err(error_at(piece, WINDOW_ORDER));
        }
        let alternation_before_end = steps.iter().rev().skip(1).any(|step| step.peek && step.mark.is_some());
        if alternation_before_end {
            return Err(error_at(piece, MARK_ALTERNATIVE_LAST));
        }
        let until = steps.iter().filter(|step| step.join.is_some_and(|join| join.mode == JoinMode::Until)).count();
        if until > 1 {
            return Err(error_at(piece, UNTIL_SINGLE));
        }
        Ok(())
    }

    fn window_cell(&self, shape: CellShape, at: Piece, parts: &[Piece]) -> Result<CellIR<'s>, SyntaxError> {
        let steps = parts.iter().map(|part| self.step(*part)).collect::<Result<Vec<_>, _>>()?;
        let plain = |step: &StepIR| (step.min, step.max) == (1, 1) && !step.peek && step.join.is_none();
        if shape == CellShape::WholeTokens && !steps.iter().all(plain) {
            return Err(error_at(at, WHOLE_STEPS));
        }
        self.check_window(at, &steps)?;
        if steps.iter().all(plain) {
            let position = |step: &StepIR<'s>| PositionIR { cond: step.cond, adjacent: step.adjacent };
            let positions = steps.iter().map(position).collect::<Vec<_>>();
            return Ok(CellIR::Sequence(self.store.slice_from_iter(positions)));
        }
        Ok(CellIR::Window(self.store.slice_from_iter(steps)))
    }

    fn cell(&self, shape: CellShape, piece: Piece) -> Result<CellIR<'s>, SyntaxError> {
        let literal_key =
            matches!(shape, CellShape::PrefixTokens | CellShape::SurfaceRun | CellShape::Surface | CellShape::TextKey(_));
        if !literal_key && piece.text == FREE_CELL {
            return Ok(CellIR::Free);
        }
        match shape {
            CellShape::TextKey(KeyMode::Whole) => self.surface_cell(piece, true),
            CellShape::Surface | CellShape::SurfaceRun | CellShape::TextKey(_) => self.surface_cell(piece, false),
            CellShape::PrefixTokens | CellShape::WholeTokens => unreachable!("window cells go through window_cell"),
            CellShape::Token | CellShape::OptionalToken { .. } => Ok(CellIR::Token(self.cond(piece)?)),
            CellShape::Tokens => self.chain_cell(piece),
            CellShape::Frames => self.frames_cell(piece),
            CellShape::Enum(kind) | CellShape::DerivedEnum { kind, .. } => self.enum_cell(kind, piece),
            CellShape::Lexeme => self.lexeme_cell(piece),
            CellShape::Facts(kind) => self.facts_cell(kind, piece),
        }
    }

    fn open_group<'c>(&mut self, header: &TableHeader, file: &'c str, group: &'c GroupInput) -> Result<GroupFrame<'c>, SyntaxError> {
        let id = Piece::new(&group.id, Spot::new(file, group.line, group.id_column));
        self.unique("group ID", id, IdSpace::RowsAndGroups)?;
        let mut alternatives = Vec::new();
        for cells in &group.alternatives {
            if cells.len() >= header.columns.len() {
                let message = format!("group binds only fewer than {} leading cells (got {})", header.columns.len(), cells.len());
                return Err(cells_error(file, group.line, group.id_column, cells, message));
            }
            alternatives.push(cells.iter().map(|cell| Piece::of_cell(file, cell)).collect::<Vec<Piece>>());
        }
        Ok(GroupFrame { id: &group.id, alternatives, index: self.take_group_index() })
    }

    fn take_group_index(&mut self) -> u32 {
        self.next_group += 1;
        self.next_group - 1
    }

    fn rows<'c>(&mut self, header: &TableHeader, file: &'c str, row: &'c RowInput, frame: Option<&GroupFrame<'c>>) -> Result<Vec<RowIR<'s>>, SyntaxError> {
        let id = Piece::new(&row.id, Spot::new(file, row.line, row.id_column));
        if let Some(frame) = frame
            && !named_under_group(&row.id, frame.id)
        {
            return Err(error_at(id, format!("row names inside group `{0}` are `{0}` or start with `{0}.`: {1}", frame.id, row.id)));
        }
        let group = frame.map_or_else(|| self.take_group_index(), |frame| frame.index);
        let ungrouped = [Vec::new()];
        let leadings = frame.map_or(&ungrouped[..], |frame| &frame.alternatives[..]);
        let mut planned = Vec::new();
        let mut total: usize = 0;
        for fork in row_forks(file, row)? {
            let forked = fork.suffix.as_ref().map_or_else(|| id.text.to_string(), |suffix| format!("{}.{suffix}", id.text));
            for (number, leading) in leadings.iter().enumerate() {
                let parts: Vec<Piece> = leading.iter().chain(fork.cells.iter()).copied().collect();
                check_width(header, file, row, parts.len())?;
                let variants = table_run::row_variants(&window_cells(header, &parts))?;
                total = total.saturating_add(variants.variants.len());
                table_run::check_expansion(id, total)?;
                let numbered = if leadings.len() > 1 { format!("{forked}/{}", number + 1) } else { forked.clone() };
                planned.push(PlannedRow { parts, result: fork.result, numbered, variants });
            }
        }
        let mut built = Vec::new();
        for plan in &planned {
            for (index, variant) in plan.variants.variants.iter().enumerate() {
                let tag = plan.variants.suffix(index);
                let expanded = tag.as_ref().map_or_else(|| plan.numbered.clone(), |tag| format!("{}/{tag}", plan.numbered));
                let expanded_id = Piece::new(&expanded, id.spot);
                self.unique("row ID", expanded_id, IdSpace::RowsAndGroups)?;
                if header.result_type == ResultType::FixedTail {
                    rust_ident::tail_row_const_name(&expanded)
                        .map_err(|reason| error_at(expanded_id, format!("row name: {reason}")))?;
                }
                let expanded_row =
                    ExpandedRow { parts: &plan.parts, result: plan.result, group, id: &expanded, variant, tag: tag.as_deref() };
                built.push(self.row(header, file, row, expanded_row)?);
            }
        }
        Ok(built)
    }

    fn row(&mut self, header: &TableHeader, file: &str, row: &RowInput, expanded: ExpandedRow) -> Result<RowIR<'s>, SyntaxError> {
        let ExpandedRow { parts, result, group, id, variant, tag } = expanded;
        let mut resolved = Vec::new();
        for (index, (column, part)) in header.columns.iter().zip(parts.iter().copied()).enumerate() {
            resolved.push(match variant.window(index) {
                Some(window) => self
                    .window_cell(column.shape, window.at, &window.steps)
                    .map_err(|error| table_run::tag_error(error, tag))?,
                None => self.cell(column.shape, part)?,
            });
        }
        let result = parse_result(self.store, header.result_type, result)?;
        reject_peek_past_tail(header, &resolved, &result).map_err(|message| row_error(file, row, message))?;
        let (id, cells) = (self.store.text(id), self.store.slice_from_iter(resolved));
        Ok(RowIR { id, origin: self.origin(file, row.line, row.column), group, cells, result })
    }

    fn claim_key(&self, keys: &mut HashMap<&'s str, &'s str>, built: &RowIR<'s>, file: &str, row: &RowInput) -> Result<(), SyntaxError> {
        let CellIR::Surface(alternatives) = built.cells[0] else { unreachable!("a key cell of a unique table is Surface") };
        for key in alternatives {
            if let Some(first) = keys.insert(key, built.id) {
                let message = format!("key {key:?} duplicates row {first} (a `select unique` table does not allow duplicate keys)");
                return Err(row_error(file, row, message));
            }
        }
        Ok(())
    }

    fn fault_error(&self, fault: Fault, file: &str, table: &TableInput, row: Option<&RowInput>) -> SyntaxError {
        match (fault.blame, row) {
            (Blame::Cells, Some(row)) => row_error(file, row, fault.message),
            (Blame::Result, Some(row)) => error_at(Piece::of_cell(file, &row.result), fault.message),
            _ => error_at(Piece::new(&table.name, Spot::new(file, table.line, table.name_column)), fault.message),
        }
    }

    fn resolve_shapes(&self, file: &str, declared: &[ShapeInput]) -> Result<Vec<ResolvedShape<'s>>, SyntaxError> {
        let resolved = declared.iter().map(|shape| table_parse::resolve_shape(self.store, file, shape));
        let resolved = resolved.collect::<Result<Vec<_>, _>>()?;
        match declared.iter().find(|shape| !shape.used) {
            Some(shape) => {
                let message = format!("no table uses shape `{}`", shape.name);
                Err(error_at(Piece::new(&shape.name, Spot::new(file, shape.line, shape.name_column)), message))
            }
            None => Ok(resolved),
        }
    }

    fn table(&mut self, file: &str, input: &TableInput, shape: ResolvedShape<'s>) -> Result<TableIR<'s>, SyntaxError> {
        let name = Piece::new(&input.name, Spot::new(file, input.line, input.name_column));
        self.unique("table", name, IdSpace::Tables)?;
        let header = table_parse::parse_header(self.store, file, shape, &input.select)?;
        let has_tail_rows = header.result_type == ResultType::FixedTail;
        self.emitted.claim_table(name.text, shape.name, has_tail_rows).map_err(|reason| error_at(name, reason))?;
        let mut rows = Vec::new();
        let mut keys: HashMap<&'s str, &'s str> = HashMap::new();
        let mut checker = RowChecker::for_table(&input.name, header.result_type, &header.columns, &header.policies)
            .map_err(|fault| self.fault_error(fault, file, input, None))?;
        self.next_group = 0;
        for entry in &input.body {
            let (frame, entry_rows) = match entry {
                BodyInput::Group(group) => (Some(self.open_group(&header, file, group)?), &group.rows[..]),
                BodyInput::Row(row) => (None, std::slice::from_ref(row)),
            };
            for row in entry_rows {
                for built in self.rows(&header, file, row, frame.as_ref())? {
                    if header.policies == [SelectPolicy::Unique] {
                        self.claim_key(&mut keys, &built, file, row)?;
                    }
                    undeclared_caps_error(input, &built).map_or(Ok(()), |message| Err(row_error(file, row, message)))?;
                    checker.check(&built).map_err(|fault| self.fault_error(fault, file, input, Some(row)))?;
                    if rows.len() == MAX_TABLE_ROWS {
                        let message = format!("table {} has more than {MAX_TABLE_ROWS} rows (row index is u16)", input.name);
                        return Err(row_error(file, row, message));
                    }
                    rows.push(built);
                }
            }
        }
        let built = TableIR {
            id: self.store.text(name.text),
            origin: self.origin(file, input.line, input.column),
            columns: header.columns,
            result_type: header.result_type,
            policies: self.store.slice_from_iter(header.policies),
            caps: input.caps,
            rows: self.store.slice_from_iter(rows),
        };
        self.claim_shape(name, shape.name, TableBinding::of(&built))?;
        Ok(built)
    }

    fn claim_shape(&mut self, name: Piece, shape: &str, table: TableBinding) -> Result<(), SyntaxError> {
        let first = match self.shape_owners.entry(shape.to_owned()) {
            Entry::Vacant(vacant) => {
                vacant.insert(table);
                return Ok(());
            }
            Entry::Occupied(occupied) => occupied.into_mut(),
        };
        if first.same_shape(&table) {
            return Ok(());
        }
        let place = self.table_ids.get(&first.id).map_or_else(String::new, |(file, line)| format!("({file}:{line})"));
        Err(error_at(
            name,
            format!(
                "tables using shape `{shape}` declare it differently: table `{}`{place} is {}, table `{}` is {} (gaps, marks, result type, and column names, roles and types must match)",
                first.id,
                first.shape_text(),
                table.id,
                table.shape_text()
            ),
        ))
    }
}

fn undeclared_caps_error(table: &TableInput, built: &RowIR) -> Option<String> {
    let uncovered = built.cells.iter().flat_map(CellIR::cap_uses).find(|used| !table.caps.covers(used.needs()))?;
    let word = uncovered.needs().words().collect::<Vec<_>>().join(" ");
    let header = table.caps.union(uncovered.needs()).words().collect::<Vec<_>>().join(" ");
    let culprit = match uncovered {
        CapUse::AdjacentFlag => format!("`{}`", ADJACENT_PREFIX.trim_end()),
        CapUse::Mark(mark) => format!("boundary mark {mark:?}"),
    };
    Some(format!(
        "row `{}` of table `{}` uses {culprit} but the table header has no `{word}` (`table name : shape {header} select policy {{ … }}`)",
        table.name, built.id
    ))
}

fn frame_elems<'s>(store: Store<'s>, piece: Piece) -> Result<&'s [FrameElem<'s>], SyntaxError> {
    if !(piece.text.starts_with('[') && piece.text.ends_with(']')) {
        return Err(error_at(piece, "Frames is `[FrameName(value) …]`"));
    }
    let elems = generate_parse::parse_frame_list(store, piece.text).map_err(|error| {
        let start = error.start.min(piece.text.len());
        let culprit = piece.slice(start, (start + error.len.max(1)).min(piece.text.len()));
        error_at(culprit, error.message)
    })?;
    Ok(store.slice_from_iter(elems))
}

struct Constructor<'a> {
    name: Piece<'a>,
    args: Vec<Piece<'a>>,
}

fn constructor<'a>(piece: Piece<'a>) -> Result<Constructor<'a>, SyntaxError> {
    let Some(open) = piece.text.find('(') else {
        return Ok(Constructor { name: piece, args: Vec::new() });
    };
    if !piece.text.ends_with(')') {
        return Err(error_at(piece, "parenthesis of the result is not closed"));
    }
    let inner = piece.slice(open + 1, piece.text.len() - 1).trim();
    let args = if inner.text.is_empty() { Vec::new() } else { inner.split_top(',')? };
    Ok(Constructor { name: piece.slice(0, open).trim(), args })
}

fn expect_args<'a>(built: &Constructor<'a>, count: usize) -> Result<(), SyntaxError> {
    if built.args.len() == count {
        return Ok(());
    }
    Err(error_at(built.name, format!("{} takes {count} arguments (got {})", built.name.text, built.args.len())))
}

fn parse_particle(arg: Piece) -> Result<Particle, SyntaxError> {
    let written = quoted_text(arg)?;
    let found = written.and_then(|text| Particle::ALL.into_iter().find(|particle| particle.text() == text));
    found.ok_or_else(|| error_at(arg, "particle is one of \"\"·\"는\"·\"도\""))
}

fn parse_named<T: Copy>(arg: Piece, all: &[T], name: impl Fn(T) -> &'static str, what: &str) -> Result<T, SyntaxError> {
    all.iter().copied().find(|item| name(*item) == arg.text).ok_or_else(|| {
        let known: Vec<&str> = all.iter().map(|item| name(*item)).collect();
        error_at(arg, format!("unknown {what} (possible: {})", known.join("·")))
    })
}

fn parse_tail_ending(piece: Piece) -> Result<TailEnding, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "NoNi" => {
            expect_args(&built, 1)?;
            match parse_particle(built.args[0])? {
                Particle::Bare => Err(error_at(built.args[0], "particle of NoNi is \"는\" or \"도\"")),
                particle => Ok(TailEnding::NoNi(particle)),
            }
        }
        "Than" => {
            expect_args(&built, 2)?;
            let particle = parse_particle(built.args[0])?;
            let mode = parse_named(built.args[1], &ThanMode::ALL, ThanMode::name, "comparison mode")?;
            Ok(TailEnding::Than(particle, mode))
        }
        "Nante" => expect_args(&built, 0).map(|()| TailEnding::Nante),
        "Relation" => {
            expect_args(&built, 1)?;
            parse_named(built.args[0], &RelationName::ALL, RelationName::name, "relation name").map(TailEnding::Relation)
        }
        _ => Err(error_at(built.name, "unknown TailEnding (possible: NoNi·Than·Nante·Relation)")),
    }
}

fn parse_scope_join(piece: Piece) -> Result<ScopeJoin, SyntaxError> {
    let built = constructor(piece)?;
    let build: fn(OpId) -> ScopeJoin = match built.name.text {
        "Join" => ScopeJoin::Join,
        "AbsorbNeg" => ScopeJoin::AbsorbNeg,
        _ => return Err(error_at(built.name, "unknown ScopeJoin (possible: Join·AbsorbNeg)")),
    };
    expect_args(&built, 1)?;
    let Some(op) = OpId::from_name(built.args[0].text) else {
        return Err(error_at(built.args[0], format!("unknown operator (possible: {})", OP_NAMES.join("·"))));
    };
    Ok(build(op))
}

fn parse_ops(piece: Piece) -> Result<Vec<OpId>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text == NO_OPS && built.args.is_empty() {
        return Ok(Vec::new());
    }
    let Some(op) = OpId::from_name(built.name.text) else {
        return Err(error_at(built.name, format!("unknown operator (possible: {NO_OPS}·{})", OP_NAMES.join("·"))));
    };
    expect_args(&built, 1)?;
    let mut ops = parse_ops(built.args[0])?;
    ops.push(op);
    Ok(ops)
}

fn parse_op_list<'s>(store: Store<'s>, piece: Piece) -> Result<&'s [OpId], SyntaxError> {
    let ops = parse_ops(piece)?;
    Ok(store.slice_from_iter(ops))
}

fn quoted_text<'t>(arg: Piece<'t>) -> Result<Option<Cow<'t, str>>, SyntaxError> {
    whole(arg.text).map_err(|error| {
        error_at(arg.slice(error.range.start, error.range.end), error.fault.message())
    })
}

fn parse_quoted<'s>(store: Store<'s>, arg: Piece) -> Result<&'s str, SyntaxError> {
    match quoted_text(arg)?.filter(|text| !text.is_empty()) {
        Some(text) => Ok(store.text(&text)),
        None => Err(error_at(arg, "a string is a quoted non-empty value")),
    }
}

fn parse_quoted_allowing_empty<'s>(store: Store<'s>, arg: Piece) -> Result<&'s str, SyntaxError> {
    match quoted_text(arg)? {
        Some(text) => Ok(store.text(&text)),
        None => Err(error_at(arg, "a string is a quoted value")),
    }
}

fn parse_optional_text<'s>(store: Store<'s>, arg: Piece) -> Result<&'s str, SyntaxError> {
    if arg.text == NO_TEXT {
        return Ok("");
    }
    parse_quoted(store, arg)
}

fn parse_optional_quoted<'s>(store: Store<'s>, arg: Piece) -> Result<Option<&'s str>, SyntaxError> {
    if arg.text == NO_TEXT {
        return Ok(None);
    }
    parse_quoted(store, arg).map(Some)
}

fn parse_integer(arg: Piece) -> Result<i64, SyntaxError> {
    arg.text.parse::<i64>().map_err(|_| error_at(arg, "not an integer"))
}

table_records!(parse_records);

const COLLOCATION_REQUIRED_ARGS: usize = 5;

const EXPLICIT_CONJ: [CollocationConj; 3] = [CollocationConj::Regular, CollocationConj::Reo, CollocationConj::Reu];

fn parse_collocation<'s>(store: Store<'s>, piece: Piece) -> Result<CollocationEntry<'s>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != "Entry" {
        return Err(error_at(built.name, "unknown Collocation (possible: Entry)"));
    }
    if built.args.len() != COLLOCATION_REQUIRED_ARGS {
        expect_args(&built, COLLOCATION_REQUIRED_ARGS + 1)?;
    }
    let mut args = built.args.iter().copied();
    let mut next = || args.next().expect("argument count was checked above");
    let mark = parse_named(next(), &CollocationMark::ALL, CollocationMark::name, "marker")?;
    let phrase = parse_quoted(store, next())?;
    let passive = parse_optional_text(store, next())?;
    let causative = parse_optional_text(store, next())?;
    let causative_passive = parse_optional_text(store, next())?;
    let conj = match args.next() {
        Some(arg) => parse_named(arg, &EXPLICIT_CONJ, CollocationConj::name, "inflection spec")?,
        None => CollocationConj::Auto,
    };
    Ok(CollocationEntry { mark, phrase, passive, causative, causative_passive, conj })
}

struct CodaShape<'s, R> {
    type_name: &'static str,
    paired: &'static str,
    single: &'static str,
    make_paired: fn(&'s str, &'s str) -> R,
    make_single: fn(&'s str) -> R,
}

fn parse_coda_shape<'s, R>(
    store: Store<'s>,
    piece: Piece,
    shape: &CodaShape<'s, R>,
) -> Result<R, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text == shape.paired {
        expect_args(&built, 2)?;
        let (with_coda, without_coda) = (parse_quoted(store, built.args[0])?, parse_quoted(store, built.args[1])?);
        return Ok((shape.make_paired)(with_coda, without_coda));
    }
    if built.name.text == shape.single {
        expect_args(&built, 1)?;
        return parse_optional_text(store, built.args[0]).map(shape.make_single);
    }
    let message = format!("unknown {} (possible: {}·{})", shape.type_name, shape.paired, shape.single);
    Err(error_at(built.name, &message))
}

fn parse_realization<'s>(store: Store<'s>, piece: Piece) -> Result<Realization<'s>, SyntaxError> {
    let shape = CodaShape {
        type_name: "Realization",
        paired: "Attached",
        single: "Word",
        make_paired: |with_coda, without_coda| Realization::Attached { with_coda, without_coda },
        make_single: Realization::Word,
    };
    parse_coda_shape(store, piece, &shape)
}

fn parse_cover_form<'s>(store: Store<'s>, piece: Piece) -> Result<CoverForm<'s>, SyntaxError> {
    if piece.text == SOUND_FORM {
        return Ok(CoverForm::Sound);
    }
    if piece.text == ABSORBED_FORM {
        return Ok(CoverForm::Absorbed);
    }
    parse_realization(store, piece).map(CoverForm::Realized)
}

fn parse_orphan_outcome<'s>(store: Store<'s>, piece: Piece) -> Result<OrphanOutcome<'s>, SyntaxError> {
    if piece.text == DEFER_OUTCOME {
        return Ok(OrphanOutcome::Defer);
    }
    parse_realization(store, piece).map(OrphanOutcome::Realized)
}

fn parse_tail_realization<'s>(store: Store<'s>, piece: Piece) -> Result<TailRealization<'s>, SyntaxError> {
    let shape = CodaShape {
        type_name: "TailRealization",
        paired: "Attach",
        single: "Replace",
        make_paired: |with_coda, without_coda| TailRealization::Attach { with_coda, without_coda },
        make_single: TailRealization::Replace,
    };
    parse_coda_shape(store, piece, &shape)
}

fn parse_detached_tail<'s>(store: Store<'s>, piece: Piece) -> Result<DetachedTail<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Forms" => parse_tail_forms(store, piece).map(DetachedTail::Forms),
        "Formal" => {
            expect_args(&built, 2)?;
            let (spoken, formal) = (parse_tail_forms(store, built.args[0])?, parse_tail_forms(store, built.args[1])?);
            Ok(DetachedTail::Formal { spoken, formal })
        }
        "Asked" => {
            expect_args(&built, 3)?;
            let spoken = parse_tail_forms(store, built.args[0])?;
            let (formal, asked) = (parse_tail_forms(store, built.args[1])?, parse_tail_forms(store, built.args[2])?);
            Ok(DetachedTail::Asked { spoken, formal, asked })
        }
        "Relation" => {
            expect_args(&built, 1)?;
            parse_named(built.args[0], &RelationName::ALL, RelationName::name, "relation name").map(DetachedTail::Relation)
        }
        _ => Err(error_at(built.name, "unknown DetachedTail (possible: Forms·Formal·Asked·Relation)")),
    }
}

fn parse_fallback_ending(piece: Piece) -> Result<FallbackEnding, SyntaxError> {
    let built = constructor(piece)?;
    let plain = |ending: FallbackEnding| expect_args(&built, 0).map(|()| ending);
    match built.name.text {
        "Declarative" => plain(FallbackEnding::Declarative),
        "Propositive" => plain(FallbackEnding::Propositive),
        "Imperative" => plain(FallbackEnding::Imperative),
        "Adnominal" => plain(FallbackEnding::Adnominal),
        "Toka" => plain(FallbackEnding::Toka),
        "WithoutDoing" => plain(FallbackEnding::WithoutDoing),
        "Relation" => {
            expect_args(&built, 1)?;
            parse_named(built.args[0], &RelationName::ALL, RelationName::name, "relation name")
                .map(FallbackEnding::Relation)
        }
        _ => Err(error_at(
            built.name,
            "unknown ending (possible: Declarative·Propositive·Imperative·Adnominal·Toka·WithoutDoing·Relation)",
        )),
    }
}

fn parse_fallback_tail(piece: Piece) -> Result<FallbackTail, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != "Fallback" {
        return Err(error_at(built.name, "unknown FallbackTail (possible: Fallback)"));
    }
    expect_args(&built, 5)?;
    let ending = parse_fallback_ending(built.args[0])?;
    let tense = parse_named(built.args[1], Tense::ALL, SchemaEnum::name, "tense")?;
    let polarity = parse_named(built.args[2], Polarity::ALL, SchemaEnum::name, "polarity")?;
    let politeness = parse_named(built.args[3], &Politeness::ALL, Politeness::name, "politeness")?;
    let aux = parse_named(built.args[4], &TailAux::ALL, TailAux::name, "auxiliary")?;
    if politeness == Politeness::Polite && !ending.carries_politeness() {
        return Err(error_at(built.args[3], "politeness is used only with Declarative and Propositive"));
    }
    Ok(FallbackTail { ending, tense, polarity, politeness, aux })
}

fn parse_layers<'s>(store: Store<'s>, piece: Piece) -> Result<&'s [LayerName], SyntaxError> {
    let Some(inner) = piece.text.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) else {
        return Err(error_at(piece, "a layer is `[name …]`"));
    };
    let mut layers: Vec<LayerName> = Vec::new();
    let mut rest = piece.slice(1, 1 + inner.len()).trim();
    while !rest.text.is_empty() {
        let (word, after) = rest.split_word();
        let layer = parse_named(word, &LayerName::ALL, LayerName::name, "layer")?;
        if layers.contains(&layer) {
            return Err(error_at(word, repeated_message(word.text)));
        }
        layers.push(layer);
        rest = after;
    }
    Ok(store.slice_from_iter(layers))
}

fn parse_source(arg: Piece) -> Result<Option<TypedFlag>, SyntaxError> {
    if arg.text == NO_SOURCE {
        return Ok(None);
    }
    TypedFlag::from_name(arg.text).map(Some).ok_or_else(|| {
        let known: Vec<&str> = TypedFlag::ALL.iter().map(|flag| flag.name()).collect();
        error_at(arg, format!("unknown source feature (possible: {NO_SOURCE}·{})", known.join("·")))
    })
}

fn parse_chain_tail<'s>(store: Store<'s>, piece: Piece) -> Result<ChainTail<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Finish" => {
            expect_args(&built, 5)?;
            let frames = frame_elems(store, built.args[0])?;
            let source = parse_source(built.args[1])?;
            let politeness = parse_named(built.args[2], &Politeness::ALL, Politeness::name, "politeness")?;
            let polarity = parse_named(built.args[3], &PolarityPolicy::ALL, PolarityPolicy::name, "polarity policy")?;
            let layers = parse_layers(store, built.args[4])?;
            Ok(ChainTail::Finish(ChainFinish { frames, source, politeness, polarity, layers }))
        }
        "Continue" => {
            expect_args(&built, 2)?;
            let layers = parse_layers(store, built.args[0])?;
            if layers.is_empty() {
                return Err(error_at(built.args[0], "Continue has one or more layers"));
            }
            let Ok(peek) = built.args[1].text.parse::<u8>() else {
                return Err(error_at(built.args[1], "peek token count is a small integer, 0 or more"));
            };
            Ok(ChainTail::Continue { layers, peek })
        }
        _ => Err(error_at(built.name, "unknown ChainTail (possible: Finish·Continue)")),
    }
}

fn parse_frame_layer<'s>(store: Store<'s>, piece: Piece) -> Result<FrameLayer<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Phrase" => {
            expect_args(&built, 3)?;
            let join = parse_named(built.args[0], TailJoin::ALL, SchemaEnum::name, "join mode")?;
            let text = parse_quoted(store, built.args[1])?;
            let kind = parse_named(built.args[2], PredKind::ALL, SchemaEnum::name, "predicate kind")?;
            Ok(FrameLayer::Phrase { join, text, kind })
        }
        "NegateCopula" => {
            expect_args(&built, 3)?;
            let join = parse_named(built.args[0], TailJoin::ALL, SchemaEnum::name, "join mode")?;
            let text = parse_quoted(store, built.args[1])?;
            let kind = parse_named(built.args[2], PredKind::ALL, SchemaEnum::name, "predicate kind")?;
            Ok(FrameLayer::NegateCopula { join, text, kind })
        }
        "Progressive" => expect_args(&built, 0).map(|()| FrameLayer::Progressive),
        _ => Err(error_at(built.name, "unknown FrameLayer (possible: Phrase·NegateCopula·Progressive)")),
    }
}

fn parse_frame_regular(piece: Piece) -> Result<bool, SyntaxError> {
    match piece.text {
        FRAME_REGULAR => Ok(true),
        FRAME_PLAIN => Ok(false),
        _ => Err(error_at(piece, format!("layer kind is {FRAME_REGULAR} or {FRAME_PLAIN}"))),
    }
}

fn is_single_value(pat: &PayloadPat) -> bool {
    match pat {
        PayloadPat::Absent => true,
        PayloadPat::Enum(values) => values.len() == 1,
        PayloadPat::Str(texts) => texts.len() == 1,
        PayloadPat::Any => false,
    }
}

fn parse_close_frames<'s>(store: Store<'s>, piece: Piece) -> Result<&'s [FrameElem<'s>], SyntaxError> {
    let elems = frame_elems(store, piece)?;
    if elems.len() > MAX_CLOSE_FRAMES {
        return Err(error_at(
            piece,
            format!("a closing Frame list holds up to {MAX_CLOSE_FRAMES} (one more Trail is added at the end)"),
        ));
    }
    if elems.iter().all(|elem| elem.payload.iter().all(is_single_value)) {
        return Ok(elems);
    }
    Err(error_at(piece, "a closing Frame list has one value per payload (no `|` alternatives or `_`)"))
}

fn parse_close_ending<'s>(store: Store<'s>, piece: Piece) -> Result<CloseEnding<'s>, SyntaxError> {
    if piece.text.starts_with('[') {
        return parse_close_frames(store, piece).map(CloseEnding::Frames);
    }
    let built = constructor(piece)?;
    if built.name.text != CLOSE_RELATION {
        return Err(error_at(built.name, format!("a closing ending is `[Frame …]` or {CLOSE_RELATION}(relation)")));
    }
    expect_args(&built, 1)?;
    parse_named(built.args[0], &ClauseRel::ALL, ClauseRel::name, "relation").map(CloseEnding::Relation)
}

#[derive(Clone, Copy)]
enum CloseWith {
    Tense(Tense),
    FoldTense,
}

fn parse_close_with(piece: Piece) -> Result<CloseWith, SyntaxError> {
    let shape = format!(
        "the third argument of a closing is {WITH_ARG}({CLOSE_WITH_TENSE}, tense) or {WITH_ARG}({CLOSE_WITH_FOLD_TENSE})"
    );
    let Some(value) = piece.strip_prefix(WITH_ARG) else {
        return Err(error_at(piece, shape));
    };
    let built = constructor(value)?;
    if !built.name.text.is_empty() {
        return Err(error_at(value, shape));
    }
    match built.args.as_slice() {
        [key] if key.text == CLOSE_WITH_FOLD_TENSE => Ok(CloseWith::FoldTense),
        [key, tense] if key.text == CLOSE_WITH_TENSE => {
            parse_named(*tense, Tense::ALL, SchemaEnum::name, "tense").map(CloseWith::Tense)
        }
        _ => Err(error_at(value, shape)),
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum LayerWith {
    PastFolded,
    DatesPast,
}

fn parse_frame_layer_with(piece: Piece) -> Result<LayerWith, SyntaxError> {
    let shape = format!(
        "the fourth argument of a layer is {WITH_ARG}({FRAME_PAST_FOLDED}) or {WITH_ARG}({FRAME_DATES_PAST})"
    );
    let Some(value) = piece.strip_prefix(WITH_ARG) else {
        return Err(error_at(piece, shape));
    };
    let built = constructor(value)?;
    if !built.name.text.is_empty() {
        return Err(error_at(value, shape));
    }
    match built.args.as_slice() {
        [key] if key.text == FRAME_PAST_FOLDED => Ok(LayerWith::PastFolded),
        [key] if key.text == FRAME_DATES_PAST => Ok(LayerWith::DatesPast),
        _ => Err(error_at(value, shape)),
    }
}

fn parse_frame_outcome<'s, 'a>(
    store: Store<'s>,
    built: &Constructor<'a>,
) -> Result<(FrameOutcome<'s>, Piece<'a>), SyntaxError> {
    match built.name.text {
        FRAME_LAYER_RESULT => {
            if !(FRAME_LAYER_ARGS..=FRAME_LAYER_WITH_ARGS).contains(&built.args.len()) {
                let message = format!("{FRAME_LAYER_RESULT} takes {FRAME_LAYER_ARGS} or {FRAME_LAYER_WITH_ARGS} arguments");
                return Err(error_at(built.name, message));
            }
            let layer = parse_frame_layer(store, built.args[0])?;
            let regular = parse_frame_regular(built.args[1])?;
            let with = built.args.get(FRAME_LAYER_ARGS).map(|with| parse_frame_layer_with(*with)).transpose()?;
            let past_folded = with == Some(LayerWith::PastFolded);
            let dates_past = with == Some(LayerWith::DatesPast);
            let outcome = FrameOutcome::Layer { layer, regular, past_folded, dates_past };
            Ok((outcome, built.args[2]))
        }
        FRAME_CLOSE_RESULT => {
            if !(CLOSE_PLAIN_ARGS..=CLOSE_WITH_ARGS).contains(&built.args.len()) {
                let message = format!("{FRAME_CLOSE_RESULT} takes {CLOSE_PLAIN_ARGS} or {CLOSE_WITH_ARGS} arguments");
                return Err(error_at(built.name, message));
            }
            let ending = parse_close_ending(store, built.args[0])?;
            let with = built.args.get(CLOSE_PLAIN_ARGS).map(|with| parse_close_with(*with)).transpose()?;
            let tense = match with {
                Some(CloseWith::Tense(tense)) => Some(tense),
                _ => None,
            };
            let fold_tense = matches!(with, Some(CloseWith::FoldTense));
            if fold_tense && matches!(ending, CloseEnding::Relation(_)) {
                let message = format!("{WITH_ARG}({CLOSE_WITH_FOLD_TENSE}) is used only when closing with a Frame list");
                return Err(error_at(built.args[CLOSE_PLAIN_ARGS], message));
            }
            Ok((FrameOutcome::Close { ending, tense, fold_tense }, built.args[1]))
        }
        _ => Err(error_at(built.name, format!("unknown ConstructionFrame (possible: {FRAME_LAYER_RESULT}·{FRAME_CLOSE_RESULT})"))),
    }
}

fn parse_construction_frame<'s>(store: Store<'s>, piece: Piece) -> Result<ConstructionFrame<'s>, SyntaxError> {
    let built = constructor(piece)?;
    let (outcome, trace) = parse_frame_outcome(store, &built)?;
    if trace.text.is_empty() || !trace.text.chars().all(|letter| letter.is_ascii_alphanumeric()) {
        return Err(error_at(trace, "a record name is a word of ASCII letters and digits"));
    }
    Ok(ConstructionFrame { outcome, trace: store.text(trace.text) })
}

fn boundary_mark(piece: Piece) -> Result<Option<BoundaryMark>, SyntaxError> {
    let piece = piece.trim();
    let marked = piece.text.strip_prefix(NEGATION).unwrap_or(piece.text);
    if !marked.starts_with(OPEN_FORM_MARK) {
        return Ok(None);
    }
    let mark = match piece.text {
        MARK_CONTENT_END => BoundaryMark::ContentEnd,
        MARK_INSIDE_FUNCTION => BoundaryMark::InsideFunction,
        MARK_ADJACENT => BoundaryMark::Adjacent,
        MARK_SEPARATED => BoundaryMark::Separated,
        MARK_SEGMENT => BoundaryMark::SegmentStart(None),
        text if marked.starts_with(MARK_CUE_OPEN) => {
            let name = marked.strip_prefix(MARK_CUE_OPEN).and_then(|rest| rest.strip_suffix(')'));
            let Some(cue) = name.and_then(|name| SentenceCue::from_name(name.trim())) else {
                return Err(error_at(piece, format!("{MARK_SHAPE} (cues: {})", SentenceCue::names().join("·"))));
            };
            if text.starts_with(NEGATION) { BoundaryMark::NoCueBefore(cue) } else { BoundaryMark::CueBefore(cue) }
        }
        text => {
            let name = text.strip_prefix(MARK_SEGMENT_OPEN).and_then(|rest| rest.strip_suffix(')'));
            let Some(kind) = name.and_then(|name| SegKind::from_name(name.trim())) else {
                return Err(error_at(piece, format!("{MARK_SHAPE} (kinds: {})", SegKind::names().join("·"))));
            };
            BoundaryMark::SegmentStart(Some(kind))
        }
    };
    Ok(Some(mark))
}

fn split_mark_alternative(piece: Piece) -> Result<(Piece, Option<BoundaryMark>), SyntaxError> {
    let words: Vec<Piece> = piece.split_top(' ')?.into_iter().filter(|word| !word.text.is_empty()).collect();
    let [.., or, last] = words.as_slice() else { return Ok((piece, None)) };
    if or.text != OR_WORD {
        return Ok((piece, None));
    }
    let Some(mark) = boundary_mark(*last)? else { return Ok((piece, None)) };
    Ok((piece.slice(0, syntax::column(piece.text, or.text)).trim(), Some(mark)))
}

const COMPOUND_TAIL_RECORD: &str = "CompoundTail";

fn parse_construction_record(args: &[Piece], record: Piece) -> Result<ConstructionRecord, SyntaxError> {
    let ending = args.get(2);
    if record.text == COMPOUND_TAIL_RECORD {
        let Some(ending) = ending else {
            return Err(error_at(record, "CompoundTail needs an ending name (Merge(count, CompoundTail, ending))"));
        };
        let name = parse_named(*ending, &FrameName::ALL, FrameName::name, "ending name");
        return name.map(ConstructionRecord::CompoundTail);
    }
    if let Some(ending) = ending {
        return Err(error_at(*ending, "an ending name is written only on a CompoundTail record"));
    }
    parse_named(record, MergeRecord::ALL, SchemaEnum::name, "construction record").map(ConstructionRecord::Fixed)
}

const ABSORBS_ATTRIBUTE: &str = "absorbs";

fn parse_absorbs(piece: Piece) -> Result<Absorption, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != ABSORBS_ATTRIBUTE {
        return Err(error_at(built.name, "unknown result attribute (possible: absorbs(consumed operator, replacement operator))"));
    }
    expect_args(&built, 2)?;
    let consumed = parse_op_name(built.args[0])?;
    let replacement = parse_op_name(built.args[1])?;
    Ok(Absorption { consumed, replacement })
}

fn parse_op_name(piece: Piece) -> Result<OpId, SyntaxError> {
    OpId::from_name(piece.text).ok_or_else(|| error_at(piece, "unknown operator name"))
}

fn parse_construction_merge(piece: Piece) -> Result<ConstructionMerge, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text == "Keep" {
        return expect_args(&built, 0).map(|()| ConstructionMerge {
            segments: ConstructionMerge::KEEP_SEGMENTS,
            record: None,
            absorbs: None,
        });
    }
    if built.name.text != "Merge" {
        return Err(error_at(built.name, "unknown ConstructionMerge (possible: Merge, Keep)"));
    }
    let (absorbs, positional) = match built.args.split_last() {
        Some((last, rest)) if last.text.starts_with(ABSORBS_ATTRIBUTE) => (Some(parse_absorbs(*last)?), rest),
        _ => (None, built.args.as_slice()),
    };
    if !(1..=3).contains(&positional.len()) {
        return Err(error_at(built.name, "Merge takes 1 to 3 arguments (eojeol count[, record[, ending name]][, absorbs(consumed, replacement)])"));
    }
    let record = positional.get(1).map(|arg| parse_construction_record(positional, *arg));
    match positional[0].text.parse::<u8>() {
        Ok(segments) if segments > 0 => {
            Ok(ConstructionMerge { segments, record: record.transpose()?, absorbs })
        }
        _ => Err(error_at(positional[0], "the number of eojeol to merge is a small integer, 1 or more")),
    }
}

fn parse_case_result(piece: Piece) -> Result<CaseResult, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "NoChange" => expect_args(&built, 0).map(|()| CaseResult::NoChange),
        "Role" => {
            if !(1..=2).contains(&built.args.len()) {
                return Err(error_at(built.name, "Role takes 1 or 2 arguments (case[, verb realization])"));
            }
            let role = parse_named(built.args[0], CaseRole::ALL, SchemaEnum::name, "case")?;
            let realize = built.args.get(1).map(|arg| parse_named(*arg, VerbRealize::ALL, SchemaEnum::name, "verb realization"));
            Ok(CaseResult::Role { role, realize: realize.transpose()? })
        }
        _ => Err(error_at(built.name, "unknown CaseResult (possible: Role·NoChange)")),
    }
}

fn parse_predicate_role(piece: Piece) -> Result<PredicateRole, SyntaxError> {
    match parse_named(piece, PredicateRole::ALL, SchemaEnum::name, "predicate role")? {
        PredicateRole::Start => Err(error_at(piece, "Start is used only in the previous role cell")),
        role => Ok(role),
    }
}

fn open_form<'s>(store: Store<'s>, text: &str) -> &'s str {
    store.text(&format!("{OPEN_FORM_MARK}{text}"))
}

fn parse_quote_form<'s>(store: Store<'s>, piece: Piece) -> Result<QuoteForm<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Josa" => {
            expect_args(&built, 2)?;
            let (with_coda, without_coda) = (parse_quoted(store, built.args[0])?, parse_quoted(store, built.args[1])?);
            let (open_with_coda, open_without_coda) = (open_form(store, with_coda), open_form(store, without_coda));
            Ok(QuoteForm::Josa(store.one(QuoteJosa { with_coda, without_coda, open_with_coda, open_without_coda })))
        }
        "Attached" => {
            expect_args(&built, 2)?;
            let (with_coda, without_coda) = (parse_quoted(store, built.args[0])?, parse_quoted(store, built.args[1])?);
            Ok(QuoteForm::Attached { with_coda, without_coda })
        }
        "Word" => {
            expect_args(&built, 1)?;
            parse_quoted(store, built.args[0]).map(QuoteForm::Word)
        }
        "Marker" => expect_args(&built, 0).map(|()| QuoteForm::Marker),
        _ => Err(error_at(built.name, "unknown QuoteForm (possible: Josa·Attached·Word·Marker)")),
    }
}

fn parse_text_or_empty<'s>(store: Store<'s>, arg: Piece) -> Result<&'s str, SyntaxError> {
    match quoted_text(arg)? {
        Some(text) => Ok(store.text(&text)),
        None => Err(error_at(arg, "a string is a quoted value (empty text is \"\")")),
    }
}

fn parse_particle_sense<'s>(store: Store<'s>, piece: Piece) -> Result<ParticleSense<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Kind" => {
            expect_args(&built, 1)?;
            parse_named(built.args[0], ParticleSenseKind::ALL, SchemaEnum::name, "particle sense").map(ParticleSense::Kind)
        }
        "Text" => {
            expect_args(&built, 1)?;
            parse_text_or_empty(store, built.args[0]).map(ParticleSense::Text)
        }
        "Enumerate" => {
            expect_args(&built, 2)?;
            let (with_coda, without_coda) = (parse_quoted(store, built.args[0])?, parse_quoted(store, built.args[1])?);
            Ok(ParticleSense::Enumerate { with_coda, without_coda })
        }
        "DativeOfBase" => expect_args(&built, 0).map(|()| ParticleSense::DativeOfBase),
        _ => Err(error_at(built.name, "unknown ParticleSense (possible: Kind·Text·Enumerate·DativeOfBase)")),
    }
}

fn parse_de_sense<'s>(store: Store<'s>, piece: Piece) -> Result<DeSense<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Found" => {
            expect_args(&built, 1)?;
            parse_particle_sense(store, built.args[0]).map(DeSense::Found)
        }
        "Reject" => expect_args(&built, 0).map(|()| DeSense::Reject),
        _ => Err(error_at(built.name, "unknown DeSense (possible: Found·Reject)")),
    }
}

fn parse_cause_sense(piece: Piece) -> Result<CauseSense, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Found" => {
            expect_args(&built, 2)?;
            let kind = parse_named(built.args[0], CauseKind::ALL, SchemaEnum::name, "cause sense")?;
            let polite =
                parse_named(built.args[1], CausePoliteness::ALL, SchemaEnum::name, "politeness")?;
            Ok(CauseSense::Found(kind, polite))
        }
        "Reject" => expect_args(&built, 0).map(|()| CauseSense::Reject),
        _ => Err(error_at(built.name, "unknown CauseSense (allowed: Found·Reject)")),
    }
}

fn parse_polite_tense<'s>(piece: Piece) -> Result<ResultIR<'s>, SyntaxError> {
    let built = constructor(piece)?;
    if built.name.text != "PoliteTense" {
        return Err(error_at(built.name, "a PoliteTense result is PoliteTense(politeness, tense)"));
    }
    expect_args(&built, 2)?;
    let polite = parse_named(built.args[0], &Politeness::ALL, Politeness::name, "politeness")?;
    let tense = parse_named(built.args[1], Tense::ALL, SchemaEnum::name, "tense")?;
    Ok(ResultIR::PoliteTense(polite, tense))
}

fn parse_result<'s>(store: Store<'s>, result_type: ResultType, piece: Piece) -> Result<ResultIR<'s>, SyntaxError> {
    match result_type {
        ResultType::FixedTail => parse_fixed_tail(store, piece).map(ResultIR::FixedTail),
        ResultType::FixedPhrase => parse_fixed_phrase(store, piece).map(ResultIR::FixedPhrase),
        ResultType::NominalWord => parse_nominal_word(store, piece).map(ResultIR::NominalWord),
        ResultType::FollowFrame => data_results::parse_follow_frame(store, piece).map(ResultIR::FollowFrame),
        ResultType::NounHead => parse_noun_head(store, piece).map(ResultIR::NounHead),
        ResultType::LoanGloss => parse_loan_gloss(store, piece).map(ResultIR::LoanGloss),
        ResultType::SinoSuffix => affix_results::parse_sino_suffix(store, piece).map(ResultIR::SinoSuffix),
        ResultType::LoanRule => affix_results::parse_loan_rule(store, piece).map(ResultIR::LoanRule),
        ResultType::Collocation => parse_collocation(store, piece).map(ResultIR::Collocation),
        ResultType::CompoundWord => parse_compound_word(store, piece).map(ResultIR::CompoundWord),
        ResultType::ClassShift => bake_results::parse_class_shift(store, piece).map(ResultIR::ClassShift),
        ResultType::FunctionJosa => parse_function_josa(store, piece).map(ResultIR::FunctionJosa),
        ResultType::PredicateRole => parse_predicate_role(piece).map(ResultIR::PredicateRole),
        ResultType::QuoteForm => parse_quote_form(store, piece).map(ResultIR::QuoteForm),
        ResultType::CoverForm => parse_cover_form(store, piece).map(ResultIR::CoverForm),
        ResultType::OrphanOutcome => parse_orphan_outcome(store, piece).map(ResultIR::OrphanOutcome),
        ResultType::DetachedTail => parse_detached_tail(store, piece).map(|found| ResultIR::DetachedTail(store.one(found))),
        ResultType::ParticleMood => {
            parse_named(piece, ParticleMood::ALL, SchemaEnum::name, "sentence-final particle mood").map(ResultIR::ParticleMood)
        }
        ResultType::ParticleSense => parse_particle_sense(store, piece).map(ResultIR::ParticleSense),
        ResultType::DeSense => parse_de_sense(store, piece).map(ResultIR::DeSense),
        ResultType::BaseRole => parse_named(piece, BaseRole::ALL, SchemaEnum::name, "default case").map(ResultIR::BaseRole),
        ResultType::FromSense => parse_named(piece, FromSense::ALL, SchemaEnum::name, "から sense").map(ResultIR::FromSense),
        ResultType::DeKind => parse_named(piece, DeKind::ALL, SchemaEnum::name, "で sense").map(ResultIR::DeKind),
        ResultType::DeDefault => parse_named(piece, DeDefault::ALL, SchemaEnum::name, "で default sense").map(ResultIR::DeDefault),
        ResultType::DeFinish => parse_named(piece, DeFinish::ALL, SchemaEnum::name, "で final sense").map(ResultIR::DeFinish),
        ResultType::GenitivePair => parse_named(piece, GenitivePair::ALL, SchemaEnum::name, "의 omission verdict").map(ResultIR::GenitivePair),
        ResultType::GenitiveDrop => parse_named(piece, GenitiveDrop::ALL, SchemaEnum::name, "의 omission sense").map(ResultIR::GenitiveDrop),
        ResultType::CompoundGate => parse_named(piece, CompoundGate::ALL, SchemaEnum::name, "compound verb merge verdict").map(ResultIR::CompoundGate),
        ResultType::CaseResult => parse_case_result(piece).map(ResultIR::CaseResult),
        ResultType::ChainTail => parse_chain_tail(store, piece).map(ResultIR::ChainTail),
        ResultType::ConstructionFrame => {
            parse_construction_frame(store, piece).map(ResultIR::ConstructionFrame)
        }
        ResultType::ConstructionMerge => {
            parse_construction_merge(piece).map(ResultIR::ConstructionMerge)
        }
        ResultType::FallbackTail => parse_fallback_tail(piece).map(ResultIR::FallbackTail),
        ResultType::TailRealization => parse_tail_realization(store, piece).map(ResultIR::TailRealization),
        ResultType::Realization => parse_realization(store, piece).map(ResultIR::Realization),
        ResultType::Ops => parse_op_list(store, piece).map(ResultIR::Ops),
        ResultType::TailEnding => parse_tail_ending(piece).map(ResultIR::TailEnding),
        ResultType::ScopeJoin => parse_scope_join(piece).map(ResultIR::ScopeJoin),
        ResultType::KotoHead => parse_named(piece, KotoHead::ALL, SchemaEnum::name, "こと head").map(ResultIR::KotoHead),
        ResultType::KotoOutcome => parse_named(piece, KotoOutcome::ALL, SchemaEnum::name, "こと role").map(ResultIR::KotoOutcome),
        ResultType::KotoWord => parse_koto_word(store, piece).map(ResultIR::KotoWord),
        ResultType::PoliteTail => parse_polite_tail(store, piece).map(ResultIR::PoliteTail),
        ResultType::TameRole => parse_named(piece, TameRole::ALL, SchemaEnum::name, "때문·위해 role").map(ResultIR::TameRole),
        ResultType::DeMoHeadKind => {
            parse_named(piece, DeMoHeadKind::ALL, SchemaEnum::name, "でも head kind").map(ResultIR::DeMoHeadKind)
        }
        ResultType::Truth => parse_named(piece, Truth::ALL, SchemaEnum::name, "truth value").map(ResultIR::Truth),
        ResultType::CauseSense => parse_cause_sense(piece).map(ResultIR::CauseSense),
        ResultType::Connective => parse_named(piece, Connective::ALL, SchemaEnum::name, "connective sense").map(ResultIR::Connective),
        ResultType::HostForm => parse_named(piece, HostForm::ALL, SchemaEnum::name, "noun host form").map(ResultIR::HostForm),
        ResultType::ResultCausation => {
            parse_named(piece, ResultCausation::ALL, SchemaEnum::name, "resultative causative reading")
                .map(ResultIR::ResultCausation)
        }
        ResultType::Particle => {
            parse_named(piece, SchemaParticle::ALL, SchemaEnum::name, "particle")
                .map(ResultIR::Particle)
        }
        ResultType::PoliteTense => parse_polite_tense(piece),
        ResultType::CompoundParticle => compound_results::parse_compound_particle(store, piece)
            .map(|found| ResultIR::CompoundParticle(store.one(found))),
        ResultType::NoChainForms => parse_no_chain_forms(store, piece).map(ResultIR::NoChainForms),
        ResultType::PoliteCloseForm => {
            parse_named(piece, PoliteCloseForm::ALL, SchemaEnum::name, "polite copula form")
                .map(ResultIR::PoliteCloseForm)
        }
    }
}

struct Loader<'a, 's> {
    resolver: Resolver<'a, 's>,
    tables: Vec<TableIR<'s>>,
    shapes: Vec<String>,
    texts: Vec<(String, String)>,
    root: String,
    errors: SyntaxErrors,
}

impl Loader<'_, '_> {
    fn declare_guards(&mut self, path: &str, file: &TableFile) -> Result<(), SyntaxError> {
        for guard in &file.guards {
            let name = &guard.name;
            let at = |message| SyntaxError::new(path, guard.line, (guard.name_column, name.len()), message);
            if path != self.root {
                return Err(at(format!("extern guard is declared only in the {} root file: {name}", Phase::Tables.name())));
            }
            if self.resolver.guards.contains(name) {
                return Err(at(format!("duplicate extern guard: {name}")));
            }
            self.resolver.guards.push(name.clone());
        }
        Ok(())
    }

    fn add(&mut self, graph: &SourceGraph, node: u32) {
        let source = graph.node(node);
        let file = self.errors.collect(lower_tables_source(source)).unwrap_or_default();
        self.texts.push((source.label.clone(), source.text.to_string()));
        let declared = self.declare_guards(&source.label, &file);
        self.errors.collect(declared);
        let shapes = self.errors.collect(self.resolver.resolve_shapes(&source.label, &file.shapes));
        for step in graph.in_declaration_order(node, file.tables, |input| input.line) {
            match step {
                Step::Child(child) => self.add(graph, child),
                Step::Own(input) => {
                    let Some(shapes) = &shapes else { continue };
                    let shape = shapes[input.shape];
                    let resolved = self.resolver.table(&source.label, &input, shape);
                    let Some(table) = self.errors.collect(resolved) else { continue };
                    self.tables.push(table);
                    self.shapes.push(shape.name.to_owned());
                }
            }
        }
    }
}

pub fn load<'s>(
    store: Store<'s>,
    reader: Reader,
    tree: &SourceTree<'_>,
    lists: &Lists<'s>,
    registry: &Registry,
) -> Result<TableProgram<'s>, SyntaxErrors> {
    let graph = load_graph(reader, tree)?;
    let root = graph.node(0).label.clone();
    let resolver = Resolver {
        store,
        lists,
        file_names: HashMap::new(),
        table_ids: HashMap::new(),
        row_ids: HashMap::new(),
        id_columns: IdColumns::default(),
        emitted: table_emit::skeleton_names(),
        shape_owners: HashMap::new(),
        next_group: 0,
        guards: Vec::new(),
    };
    let mut loader = Loader { resolver, tables: Vec::new(), shapes: Vec::new(), texts: Vec::new(), root: root.clone(), errors: SyntaxErrors::default() };
    loader.add(&graph, 0);
    std::mem::take(&mut loader.errors).into_result()?;
    let views: Vec<uses::FileView> =
        loader.texts.iter().map(|(path, text)| uses::FileView { file: path, text, module: None }).collect();
    uses::check(&views, registry)?;
    let guards = std::mem::take(&mut loader.resolver.guards);
    let id_columns = std::mem::take(&mut loader.resolver.id_columns);
    Ok(TableProgram {
        root,
        tables: loader.tables,
        shapes: loader.shapes,
        texts: loader.texts,
        id_sites: loader.resolver.id_sites(),
        id_columns,
        guards,
    })
}

impl TableProgram<'_> {
    pub fn sources(&self) -> Vec<(&str, &str)> {
        self.texts.iter().map(|(path, text)| (path.as_str(), text.as_str())).collect()
    }

    pub fn lint(&self) -> Vec<Diagnostic> {
        table_lint::lint(&self.tables, &self.id_columns)
    }

    pub fn row_count(&self) -> usize {
        self.tables.iter().map(|table| table.rows.len()).sum()
    }

    pub fn rust_source(&self) -> Result<String, String> {
        table_emit::rust_source(&self.tables, &self.shapes)
    }
}
