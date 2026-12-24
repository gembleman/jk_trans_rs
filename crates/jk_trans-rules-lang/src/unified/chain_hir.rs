use crate::cond_ast::TestAlt;
use super::chain_stmt_hir::{LetStmt, OpsStmt, OutcomeStmt, Word};
use super::error::Span;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColumnSpan {
    pub column: usize,
    pub len: usize,
}

pub type ChainSpan = Span;

#[derive(Debug, Clone, PartialEq)]
pub enum ChainStmt {
    Bind(BindStmt),
    When(WhenStmt),
    If(IfStmt),
    Case(CaseStmt),
    Stage(StageStmt),
    SharedStages(SharedStagesStmt),
    Done(DoneCall),
    Apply(ApplyCall),
    Let(LetStmt),
    Ops(OpsStmt),
    Outcome(OutcomeStmt),
}

impl ChainStmt {
    pub fn span(&self) -> ChainSpan {
        match self {
            ChainStmt::Bind(stmt) => stmt.span,
            ChainStmt::When(stmt) => stmt.span,
            ChainStmt::If(stmt) => stmt.span,
            ChainStmt::Case(stmt) => stmt.span,
            ChainStmt::Stage(stmt) => stmt.span,
            ChainStmt::SharedStages(stmt) => stmt.span,
            ChainStmt::Done(call) => call.span,
            ChainStmt::Apply(call) => call.span,
            ChainStmt::Let(stmt) => stmt.span,
            ChainStmt::Ops(stmt) => stmt.span,
            ChainStmt::Outcome(stmt) => stmt.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PatternItem {
    pub name: String,
    pub rest: bool,
    pub span: ColumnSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChainPattern {
    pub span: ColumnSpan,
    pub items: Vec<PatternItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BindStmt {
    pub span: ChainSpan,
    pub pattern: ChainPattern,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WhenStmt {
    pub span: ChainSpan,
    pub cond: ChainCond,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockBody {
    pub body: Vec<ChainStmt>,
    pub close: ChainSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElseBranch {
    pub span: ChainSpan,
    pub body: Vec<ChainStmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfStmt {
    pub span: ChainSpan,
    pub cond: ChainCond,
    pub then_body: Vec<ChainStmt>,
    pub otherwise: Option<ElseBranch>,
    pub close: ChainSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SliceScope {
    pub slice: Word,
    pub pattern: ChainPattern,
}

#[derive(Debug, Clone, PartialEq)]
pub struct InlineArm {
    pub guard: Option<WhenStmt>,
    pub result: Box<ChainStmt>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArmForm {
    Inline(InlineArm),
    Block(BlockBody),
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaseStmt {
    pub span: ChainSpan,
    pub scope: SliceScope,
    pub form: ArmForm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StageStmt {
    pub span: ChainSpan,
    pub name: Word,
    pub scope: Option<SliceScope>,
    pub form: ArmForm,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SharedStagesStmt {
    pub span: ChainSpan,
    pub prelude: Vec<ChainStmt>,
    pub stages: Vec<StageStmt>,
    pub close: ChainSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TraceArg {
    Omitted,
    Name(Word),
    Span(Word, Word),
    Full(Word, Word, Word),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WithArg {
    pub key: Word,
    pub value: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DoneCall {
    pub span: ChainSpan,
    pub stem: Word,
    pub plain: Option<Word>,
    pub ending: Option<Vec<Word>>,
    pub rule: Option<Word>,
    pub withs: Vec<WithArg>,
    pub trace: Option<TraceArg>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyEdit {
    pub key: Word,
    pub value: Vec<Word>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ApplyCall {
    pub span: ChainSpan,
    pub consumed: Word,
    pub edits: Vec<ApplyEdit>,
    pub label: Word,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChainCond {
    Or(Vec<ChainCond>),
    And(Vec<ChainCond>),
    Not(Box<ChainCond>),
    Group(Box<ChainCond>),
    Atom(CondAtom),
}

#[derive(Debug, Clone, PartialEq)]
pub enum CondAtom {
    Token(TokenTest),
    Compare(Comparison),
    Call(PredicateCall),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Quantifier {
    All,
    Any,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TokenTest {
    pub span: ColumnSpan,
    pub quantifier: Option<Quantifier>,
    pub subject: Subject,
    pub alts: Vec<TestAlt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub span: ColumnSpan,
    pub lhs: Operands,
    pub op: CompareOp,
    pub op_span: ColumnSpan,
    pub rhs: CompareRhs,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CompareRhs {
    Operands(Operands),
    Word(Word),
}

#[derive(Debug, Clone, PartialEq)]
pub struct PredicateCall {
    pub span: ColumnSpan,
    pub name: String,
    pub args: Vec<CallArg>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallArg {
    Subject { subject: Subject, span: ColumnSpan },
    Word(Word),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompareOp {
    Eq,
    Ne,
    Ge,
    Le,
    Gt,
    Lt,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Operand {
    pub negated: bool,
    pub subject: Subject,
    pub span: ColumnSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Operands(pub Vec<Operand>);

#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    pub path: String,
    pub index: Option<Vec<IndexTerm>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexTerm {
    pub negated: bool,
    pub term: Term,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Term {
    Num(String),
    Path(String),
}
