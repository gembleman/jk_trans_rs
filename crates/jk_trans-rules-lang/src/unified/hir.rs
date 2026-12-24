use super::chain_hir::{ChainSpan, ChainStmt};
use super::error::Span;
use super::lexer::collapse_spaces;
use crate::rewrite_syntax::Quant as SlotQuant;
use crate::syntax::SyntaxError;
use crate::uses::UseDecl;
use jk_trans_rules_ir::reader::Phase;
use jk_trans_rules_ir::table_ir::{ColumnRole, TableCaps};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub header: PhaseHeader,
    pub uses: Vec<UseDecl>,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhaseHeader {
    pub head: Span,
    pub line: usize,
    pub name_at: Span,
    pub phase: Phase,
}

#[derive(Debug, Clone, PartialEq, strum::IntoStaticStr)]
pub enum Item {
    #[strum(serialize = "chain rule")]
    ChainBlock(ChainBlockDecl),
    #[strum(serialize = "mod")]
    Module(NameList),
    #[strum(serialize = "rust")]
    RustStep(NameList),
    #[strum(serialize = "list")]
    List(ListDecl),
    #[strum(serialize = "class")]
    Class(ClassDecl),
    #[strum(serialize = "cond")]
    Cond(CondDecl),
    #[strum(serialize = "pat")]
    Pat(PatDecl),
    #[strum(serialize = "map")]
    Map(MapDecl),
    #[strum(serialize = "fork")]
    Fork(ForkDecl),
    #[strum(serialize = "fact")]
    Fact(FactDecl),
    #[strum(serialize = "scan")]
    Scan(ScanDecl),
    #[strum(serialize = "shape")]
    Shape(ShapeDecl),
    #[strum(serialize = "extern")]
    Extern(ExternDecl),
    #[strum(serialize = "rule")]
    Rule(RuleDecl),
    #[strum(serialize = "guards")]
    Guards(GuardsDecl),
    #[strum(serialize = "table")]
    Table(TableDecl),
    #[strum(serialize = "text table")]
    TextTable(TextTableDecl),
}

impl Item {
    pub fn line(&self) -> usize {
        match self {
            Item::Module(decl) | Item::RustStep(decl) => decl.line,
            Item::List(decl) => decl.line,
            Item::Class(decl) => decl.line,
            Item::Cond(decl) => decl.line,
            Item::Pat(decl) => decl.line,
            Item::Map(decl) => decl.line,
            Item::Fork(decl) => decl.line,
            Item::Fact(decl) => decl.line,
            Item::Scan(decl) => decl.line,
            Item::Shape(decl) => decl.line,
            Item::Extern(decl) => decl.line,
            Item::Rule(decl) => decl.line,
            Item::ChainBlock(decl) => decl.line,
            Item::Guards(decl) => decl.line,
            Item::Table(decl) => decl.line,
            Item::TextTable(decl) => decl.line,
        }
    }

    pub fn head(&self) -> Span {
        match self {
            Item::ChainBlock(decl) => decl.head(),
            Item::Module(decl) | Item::RustStep(decl) => decl.head(),
            Item::List(decl) => decl.head,
            Item::Class(decl) => decl.head,
            Item::Cond(decl) => decl.head,
            Item::Pat(decl) => decl.head,
            Item::Map(decl) => decl.head,
            Item::Fork(decl) => decl.head,
            Item::Fact(decl) => decl.head,
            Item::Scan(decl) => decl.head,
            Item::Shape(decl) => decl.head,
            Item::Extern(decl) => decl.head,
            Item::Rule(decl) => decl.head,
            Item::Guards(decl) => decl.head,
            Item::Table(decl) => decl.head,
            Item::TextTable(decl) => decl.head,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub column: usize,
}

impl Word {
    pub fn error(&self, file: &str, line: usize, message: impl Into<String>) -> SyntaxError {
        SyntaxError::new(file, line, (self.column, self.text.len()), message)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NameList {
    pub line: usize,
    pub keyword: Word,
    pub names: Vec<Word>,
    pub select: Option<Word>,
}

impl NameList {
    pub fn head(&self) -> Span {
        Span { line: self.line, column: self.keyword.column, len: self.keyword.text.len() }
    }

    pub fn is_stable(&self) -> bool {
        self.keyword.text == "stable"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChainBlockDecl {
    pub line: usize,
    pub id: String,
    pub head_column: usize,
    pub head_len: usize,
    pub id_column: usize,
    pub body: Vec<ChainStmt>,
    pub close: ChainSpan,
}

impl ChainBlockDecl {
    pub fn head(&self) -> Span {
        Span { line: self.line, column: self.head_column, len: self.head_len }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ListDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub name: String,
    pub values: SourceText,
    pub span: Range<usize>,
    pub name_span: Range<usize>,
    pub values_span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub parents_at: Vec<Span>,
    pub name: String,
    pub parents: Vec<String>,
    pub members: SourceText,
    pub sense: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CondDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub test: SourceText,
    pub span: Range<usize>,
    pub name_span: Range<usize>,
    pub test_span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub items: Vec<PatItem>,
    pub span: Range<usize>,
    pub name_span: Range<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MapDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub keys_at: Vec<Span>,
    pub values_at: Vec<Span>,
    pub key_type_at: Span,
    pub value_type_at: Span,
    pub name: String,
    pub key_type: String,
    pub value_type: String,
    pub entries: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForkDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub name: String,
    pub fields: Vec<ForkField>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForkField {
    pub key: String,
    pub value: String,
    pub key_at: Span,
    pub value_at: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FactDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub ty_at: Span,
    pub scope_at: Span,
    pub name: String,
    pub ty: String,
    pub scope: String,
    pub body: SourceText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScanDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub ty_at: Span,
    pub scope_at: Span,
    pub name: String,
    pub ty: String,
    pub scope: String,
    pub body: SourceText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    pub at: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SourceText {
    pub text: String,
    pub lines: Vec<TextLine>,
}

impl SourceText {
    pub fn flattened(&self) -> String {
        collapse_spaces(&self.text)
    }

    pub fn span(&self, part: &str) -> Span {
        let at = (part.as_ptr() as usize).saturating_sub(self.text.as_ptr() as usize).min(self.text.len());
        self.span_at(at, part.len())
    }

    pub fn span_at(&self, at: usize, len: usize) -> Span {
        let start = self.lines.iter().rev().find(|start| start.at <= at);
        let (line, column) = start.map_or((0, 0), |start| (start.line, start.column + at - start.at));
        Span { line, column, len: len.max(1) }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    pub role: Option<ColumnRole>,
    pub name: SpanText,
    pub ty: SpanText,
    pub after: Option<SpanText>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ShapeDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub name_span: Range<usize>,
    pub columns: Vec<Column>,
    pub result: Option<SpanText>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Purity {
    Pure,
    Reads(Vec<String>),
    Writes(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub params_at: Vec<Span>,
    pub returns_at: Option<Span>,
    pub purity_at: Span,
    pub reads_at: Vec<Span>,
    pub kind: String,
    pub name: String,
    pub params: Vec<(String, String)>,
    pub returns: Option<String>,
    pub purity: Purity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quant {
    One,
    Opt,
    Star { limit: Option<u32>, lazy: bool },
}

impl Quant {
    pub const ONE: Quant = Quant::One;

    pub fn slot_quant(&self) -> Result<SlotQuant, BoundError> {
        match *self {
            Quant::One => Ok(SlotQuant::One),
            Quant::Opt => Ok(SlotQuant::Opt),
            Quant::Star { limit: None, lazy: false } => Ok(SlotQuant::Greedy),
            Quant::Star { limit: None, lazy: true } => Ok(SlotQuant::Lazy),
            Quant::Star { limit: Some(limit), lazy } => bounded_quant(limit, lazy),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundError {
    Zero,
    TooLarge,
}

impl BoundError {
    pub fn message(self) -> &'static str {
        match self {
            BoundError::Zero => "the repeat limit is at least 1 (`*0` is not used)",
            BoundError::TooLarge => "the repeat limit is too large (at most 255)",
        }
    }
}

fn bounded_quant(limit: u32, lazy: bool) -> Result<SlotQuant, BoundError> {
    match (u8::try_from(limit).map_err(|_| BoundError::TooLarge)?, lazy) {
        (0, _) => Err(BoundError::Zero),
        (limit, false) => Ok(SlotQuant::GreedyBounded(limit)),
        (limit, true) => Ok(SlotQuant::LazyBounded(limit)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LookKind {
    Behind,
    Ahead,
    NotBehind,
    NotAhead,
    Head,
    Dep,
    HeadPlus,
    DepPlus,
    NotHead,
    NotDep,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arm {
    pub label: Option<String>,
    pub items: Vec<PatItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PatBody {
    Test(String),
    Bare(String),
    Head { head: String, body: String },
    HeadGroup { head: String, arms: Vec<Arm> },
    Group(Vec<Arm>),
    Look { kind: LookKind, items: Vec<PatItem> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineBreak {
    pub text_at: usize,
    pub file_at: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextOrigin {
    pub file_at: usize,
    pub breaks: Vec<LineBreak>,
}

impl TextOrigin {
    pub fn mapped(text: &str, at: usize, to_file: &dyn Fn(usize) -> usize) -> Self {
        let breaks = text
            .match_indices('\n')
            .map(|(index, _)| LineBreak { text_at: index + 1, file_at: to_file(at + index + 1) })
            .collect();
        TextOrigin { file_at: to_file(at), breaks }
    }

    pub fn remap(&mut self, to_file: &dyn Fn(usize) -> usize) {
        self.file_at = to_file(self.file_at);
        for line_break in &mut self.breaks {
            line_break.file_at = to_file(line_break.file_at);
        }
    }

    pub fn file_offset(&self, text_at: usize) -> usize {
        let passed = self.breaks.partition_point(|line_break| line_break.text_at <= text_at);
        match passed.checked_sub(1).map(|last| &self.breaks[last]) {
            Some(line_break) => line_break.file_at + text_at - line_break.text_at,
            None => self.file_at + text_at,
        }
    }

    pub fn sub(&self, range: Range<usize>) -> TextOrigin {
        let passed = self.breaks.partition_point(|line_break| line_break.text_at <= range.start);
        let file_at = self.file_offset(range.start);
        let breaks = self.breaks[passed..]
            .iter()
            .take_while(|line_break| line_break.text_at <= range.end)
            .map(|line_break| LineBreak { text_at: line_break.text_at - range.start, file_at: line_break.file_at })
            .collect();
        TextOrigin { file_at, breaks }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clause {
    pub text: String,
    pub origin: TextOrigin,
}

impl Clause {
    pub fn part(&self, part: &str) -> Clause {
        let text = self.text.as_bytes().as_ptr_range();
        let inside = text.start <= part.as_ptr() && part.as_ptr().wrapping_add(part.len()) <= text.end;
        assert!(inside, "Clause::part: part is not a slice of the clause text");
        let start = part.as_ptr() as usize - self.text.as_ptr() as usize;
        Clause { text: part.to_string(), origin: self.origin.sub(start..start + part.len()) }
    }

    pub fn fragment(&self, text_at: usize) -> Fragment<'_> {
        Fragment { text_at, text: &self.text, origin: &self.origin }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Fragment<'a> {
    pub text_at: usize,
    pub text: &'a str,
    pub origin: &'a TextOrigin,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatItem {
    pub name: Option<String>,
    pub name_span: Option<Range<usize>>,
    pub anchor: bool,
    pub body: PatBody,
    pub body_span: Range<usize>,
    pub body_origin: TextOrigin,
    pub quant: Quant,
    pub quant_span: Range<usize>,
    pub action: Option<Clause>,
}

pub use crate::cond_tree::Guard;

#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub key: String,
    pub value: Clause,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuleDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub name: String,
    pub attrs: Vec<Attr>,
    pub pattern: Vec<PatItem>,
    pub guard: Option<Guard>,
    pub require: Option<Guard>,
    pub actions: Vec<Clause>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    Longest(String),
    Order,
    Host(String),
    Section(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Policy {
    First,
    Unique,
    Best(Vec<Key>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PolicyDecl {
    pub policy: Policy,
    pub text: SpanText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuardClauseDecl {
    pub span: Span,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuardRowDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub clauses: Vec<GuardClauseDecl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuardsDecl {
    pub head: Span,
    pub line: usize,
    pub at: Span,
    pub context_at: Span,
    pub name: String,
    pub context: String,
    pub rows: Vec<GuardRowDecl>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ShapeRef {
    Named(String),
    Inline { head: String, shape: ShapeDecl },
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpanText {
    pub text: String,
    pub span: Range<usize>,
    pub wrap_starts: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowDecl {
    pub line: usize,
    pub id: Option<SpanText>,
    pub cells: Vec<SpanText>,
    pub result: Option<SpanText>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupDecl {
    pub line: usize,
    pub id: SpanText,
    pub alternatives: Vec<Vec<SpanText>>,
    pub rows: Vec<RowDecl>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TableItem {
    Row(RowDecl),
    Group(GroupDecl),
    Rule(RuleDecl),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeadFlags {
    pub gaps: Option<Span>,
    pub marks: Option<Span>,
    pub entry: Option<Span>,
    pub select: Option<Span>,
}

impl HeadFlags {
    pub fn caps(&self) -> TableCaps {
        TableCaps { gaps: self.gaps.is_some(), marks: self.marks.is_some() }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TableDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub name_span: Range<usize>,
    pub shape_at: Span,
    pub shape: ShapeRef,
    pub flags: HeadFlags,
    pub policy: Option<PolicyDecl>,
    pub items: Vec<TableItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextRowDecl {
    pub line: usize,
    pub id: String,
    pub id_span: Range<usize>,
    pub pattern: SourceText,
    pub result: SourceText,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextTableDecl {
    pub head: Span,
    pub line: usize,
    pub name: String,
    pub name_span: Range<usize>,
    pub part: bool,
    pub select: String,
    pub select_span: Range<usize>,
    pub log: String,
    pub log_span: Range<usize>,
    pub gate: SourceText,
    pub rows: Vec<TextRowDecl>,
}
