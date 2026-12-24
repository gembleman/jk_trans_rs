use crate::generate_schema::{
    Bridge, EnumKind, EnumValue, FrameTag, ParamKind, Register, StemPred, Tense, TextOp, TypedFlag,
};

pub const MAX_CALL_ARGS: usize = 4;
pub const ENTRY_KEYWORD: &str = "entry";
pub const UNRESOLVED_TABLE: usize = usize::MAX;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Origin<'a> {
    pub file: &'a str,
    pub line: u32,
    pub column: u32,
}

named_enum! {
    Context.keyword {
        Predicate = "predicate",
        Ending = "ending",
    }
}

named_enum! {
    Returns.keyword {
        Lead = "Lead",
        Text = "Text",
    }
}

impl Context {
    pub fn returns(self) -> Returns {
        match self {
            Context::Predicate => Returns::Lead,
            Context::Ending => Returns::Text,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Param<'a> {
    pub name: &'a str,
    pub kind: ParamKind,
}

#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    pub name: &'a str,
    pub origin: Origin<'a>,
    pub context: Context,
    pub params: &'a [Param<'a>],
    pub returns: Returns,
    pub entry: bool,
    pub rows: &'a [Row<'a>],
}

#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub id: &'a str,
    pub origin: Origin<'a>,
    pub frames: Option<FramesMatch<'a>>,
    pub guards: &'a [Cond<'a>],
    pub outcome: Outcome<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramesMatch<'a> {
    pub param: u8,
    pub alts: &'a [FramesAlt<'a>],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramesAlt<'a> {
    pub elems: &'a [FrameElem<'a>],
    pub tail: Option<&'a str>,
}

impl<'a> FramesMatch<'a> {
    pub fn first(&self) -> &FramesAlt<'a> {
        &self.alts[0]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameElem<'a> {
    pub bind: Option<&'a str>,
    pub tag: FrameTag,
    pub payload: &'a [PayloadPat<'a>],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PayloadPat<'a> {
    Any,
    Absent,
    Enum(&'a [EnumValue]),
    Str(&'a [&'a str]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Subject {
    Param(u8),
    StemKind,
    StemKoreanKind,
    StemHumble,
    TypedSplitNext,
    Tense,
    Register,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cond<'a> {
    Flag(TypedFlag),
    Past,
    NegatedPerfect,
    Is { subject: Subject, value: EnumValue },
    In { subject: Subject, values: &'a [EnumValue] },
    Bool(u8),
    Const(bool),
    TextIs { param: u8, text: &'a str },
    TextEnds { param: u8, text: &'a str },
    TextEndsClass { param: u8, class: &'a str },
    TextStarts { param: u8, text: &'a str },
    StemIs(StemPred),
    FoldedIs(StemPred),
    FixedTextIs { elem: u8, text: &'a str },
    Starts { param: u8, elems: &'a [FrameElem<'a>] },
    Not(&'a Cond<'a>),
    And(&'a [Cond<'a>]),
    Or(&'a [Cond<'a>]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Branch<'a, T> {
    pub cond: Cond<'a>,
    pub then: T,
    pub otherwise: T,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StemExpr<'a> {
    Stem,
    Folded,
    PastStem,
    NegatedCopula,
    CopulaPast(u8),
    If(&'a Branch<'a, StemExpr<'a>>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Suffix<'a> {
    Literal(&'a str),
    FixedText(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArgValue<'a> {
    Frame(u8),
    Payload { elem: u8, kind: EnumKind },
    Param(u8),
    Tail,
    Bool(Cond<'a>),
    Enum(EnumValue),
    Text(TextExpr<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CallArg<'a> {
    pub param: &'a str,
    pub value: ArgValue<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TableCall<'a> {
    pub origin: Origin<'a>,
    pub table: &'a str,
    pub index: usize,
    pub stem: Option<StemExpr<'a>>,
    pub tense: TenseArg,
    pub register: RegisterArg,
    pub args: &'a [CallArg<'a>],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TenseArg {
    Context,
    Fixed(Tense),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegisterArg {
    Context,
    Fixed(Register),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextExpr<'a> {
    Literal(&'a str),
    Space,
    FixedText(u8),
    TextParam(u8),
    Josa { base: &'a TextExpr<'a>, with_coda: &'a str, without_coda: &'a str },
    WordTail { frames: Leave },
    Concat(&'a [TextExpr<'a>]),
    Op { op: TextOp, stem: StemExpr<'a>, suffix: Option<Suffix<'a>> },
    DeclarativePlainText(StemExpr<'a>),
    Adnominal { stem: StemExpr<'a>, tense: TenseArg },
    QuotativeDeclarativePlain(StemExpr<'a>),
    EmbeddedQuestion { stem: StemExpr<'a>, prospective: bool },
    JosaRo(&'a TextExpr<'a>),
    ReplaceEnd { text: &'a TextExpr<'a>, from: &'a str, to: &'a str },
    If(&'a Branch<'a, TextExpr<'a>>),
    Call(&'a TableCall<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Arm<'a> {
    pub registers: &'a [EnumValue],
    pub cond: Option<Cond<'a>>,
    pub text: TextExpr<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Leave {
    Param(u8),
    Tail,
    Consumed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome<'a> {
    Emit { text: TextExpr<'a>, leave: Leave },
    Text(TextExpr<'a>),
    Select(&'a [Arm<'a>]),
    Bridge { function: Bridge, args: &'a [BridgeArg<'a>] },
    Delegate(&'a TableCall<'a>),
    Fail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BridgeArg<'a> {
    Frames(Leave),
    Text(TextExpr<'a>),
    Tense(TenseArg),
    Register(RegisterArg),
}

pub mod fixed {
    pub use super::*;

    pub type Origin = super::Origin<'static>;
    pub type Param = super::Param<'static>;
    pub type Table = super::Table<'static>;
    pub type Row = super::Row<'static>;
    pub type FramesMatch = super::FramesMatch<'static>;
    pub type FramesAlt = super::FramesAlt<'static>;
    pub type FrameElem = super::FrameElem<'static>;
    pub type PayloadPat = super::PayloadPat<'static>;
    pub type Cond = super::Cond<'static>;
    pub type Branch<T> = super::Branch<'static, T>;
    pub type StemExpr = super::StemExpr<'static>;
    pub type Suffix = super::Suffix<'static>;
    pub type ArgValue = super::ArgValue<'static>;
    pub type CallArg = super::CallArg<'static>;
    pub type TableCall = super::TableCall<'static>;
    pub type TextExpr = super::TextExpr<'static>;
    pub type Arm = super::Arm<'static>;
    pub type Outcome = super::Outcome<'static>;
    pub type BridgeArg = super::BridgeArg<'static>;
}
