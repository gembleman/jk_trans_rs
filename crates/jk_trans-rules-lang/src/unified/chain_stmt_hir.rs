use super::chain_hir::{ChainCond, ChainSpan, ColumnSpan};
use jk_trans_rules_ir::chain_ops::Var;

#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub text: String,
    pub span: ColumnSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LetStmt {
    pub span: ChainSpan,
    pub name: Word,
    pub value: LetValue,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LetValue {
    CompoundTail,
    Stem(StemExpr),
    Hook(HookExpr),
    Select(SelectExpr),
    Cond(ChainCond),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnaryStemOp {
    Negate,
    Potential,
    Past,
    Same,
}

impl UnaryStemOp {
    pub fn word(self) -> &'static str {
        match self {
            UnaryStemOp::Negate => "negate",
            UnaryStemOp::Potential => "potential",
            UnaryStemOp::Past => "past",
            UnaryStemOp::Same => "same",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StemExpr {
    Unary {
        op: UnaryStemOp,
        base: Word,
    },
    Baked,
    Prefix {
        base: Word,
        text: Word,
    },
    Literal {
        regular: bool,
        text: Word,
        kind: Word,
    },
    Call {
        function: Word,
        base: Word,
    },
    Layer(LayerExpr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum HookExpr {
    DemandBase {
        window: u8,
    },
    ModalSpan {
        kind: Word,
        slice: Word,
    },
    Infl {
        name: Word,
    },
    TeAux,
    TeAuxStem,
    IndirectHead,
    Progressive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerModes {
    Plain,
    Regular,
    Both,
}

impl LayerModes {
    pub fn allows(self, regular: bool) -> bool {
        match self {
            LayerModes::Both => true,
            LayerModes::Plain => !regular,
            LayerModes::Regular => regular,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LayerShape {
    pub word: &'static str,
    pub modes: LayerModes,
    pub arity: usize,
}

const fn shape(word: &'static str, modes: LayerModes, arity: usize) -> LayerShape {
    LayerShape { word, modes, arity }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    Permission,
    Phrase,
    Necessity,
    PhraseAs,
    Guess,
    PhraseSameKind,
    KotoExistence,
    ExistencePhrase,
    Appearance,
    AppearanceLooks,
    Ability,
    Conjecture,
    Honorific,
    TeAux,
    Progressive,
    Desire,
    Become,
    NegateCopula,
}

impl LayerKind {
    pub const ALL: [LayerKind; 18] = [
        LayerKind::Permission,
        LayerKind::Phrase,
        LayerKind::Necessity,
        LayerKind::PhraseAs,
        LayerKind::Guess,
        LayerKind::PhraseSameKind,
        LayerKind::KotoExistence,
        LayerKind::ExistencePhrase,
        LayerKind::Appearance,
        LayerKind::AppearanceLooks,
        LayerKind::Ability,
        LayerKind::Conjecture,
        LayerKind::Honorific,
        LayerKind::TeAux,
        LayerKind::Progressive,
        LayerKind::Desire,
        LayerKind::Become,
        LayerKind::NegateCopula,
    ];

    pub fn shape(self) -> LayerShape {
        use LayerModes::{Both, Plain, Regular};
        match self {
            LayerKind::Permission => shape("permission", Plain, 0),
            LayerKind::Phrase => shape("phrase", Both, 3),
            LayerKind::Necessity => shape("necessity", Plain, 2),
            LayerKind::PhraseAs => shape("phrase_as", Both, 4),
            LayerKind::Guess => shape("guess", Regular, 2),
            LayerKind::PhraseSameKind => shape("phrase_same_kind", Regular, 2),
            LayerKind::KotoExistence => shape("koto_existence", Regular, 3),
            LayerKind::ExistencePhrase => shape("existence_phrase", Regular, 2),
            LayerKind::Appearance => shape("appearance", Regular, 1),
            LayerKind::AppearanceLooks => shape("appearance_looks", Regular, 1),
            LayerKind::Ability => shape("ability", Regular, 2),
            LayerKind::Conjecture => shape("conjecture", Both, 2),
            LayerKind::Honorific => shape("honorific", Plain, 2),
            LayerKind::TeAux => shape("te_aux", Plain, 1),
            LayerKind::Progressive => shape("progressive", Regular, 0),
            LayerKind::Desire => shape("desire", Regular, 2),
            LayerKind::Become => shape("become", Regular, 3),
            LayerKind::NegateCopula => shape("negate_copula", Regular, 3),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerFlag {
    Closed,
    Inherit,
    LexicalNegated,
    Asks,
}

impl LayerFlag {
    pub fn word(self) -> &'static str {
        match self {
            LayerFlag::Closed => "closed",
            LayerFlag::Inherit => "inherit",
            LayerFlag::LexicalNegated => "lexical_negated",
            LayerFlag::Asks => "asks",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayerExpr {
    pub regular: bool,
    pub base: Word,
    pub kind: LayerKind,
    pub args: Vec<Word>,
    pub flags: Vec<LayerFlag>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SelectExpr {
    pub cond: ChainCond,
    pub then: Box<StemExpr>,
    pub otherwise: Box<StemExpr>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpsOutcome {
    Apply,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpsVar {
    Stem,
    Polarity,
    Time,
}

impl OpsVar {
    pub const ALL: [OpsVar; 3] = [OpsVar::Stem, OpsVar::Polarity, OpsVar::Time];

    pub fn word(self) -> &'static str {
        match self {
            OpsVar::Stem => "stem",
            OpsVar::Polarity => "polarity",
            OpsVar::Time => "time",
        }
    }

    pub fn bound(self) -> Var {
        match self {
            OpsVar::Stem => Var::Stem,
            OpsVar::Polarity => Var::Polarity,
            OpsVar::Time => Var::Time,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum OpsLhs {
    Empty,
    Whole,
    Vars(Vec<OpsVar>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpsExpr(pub Vec<OpsTerm>);

#[derive(Debug, Clone, PartialEq)]
pub enum OpsTerm {
    Empty,
    Whole,
    Var(OpsVar),
    Apply { name: Word, inner: OpsExpr },
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpsStmt {
    pub span: ChainSpan,
    pub outcome: OpsOutcome,
    pub lhs: OpsLhs,
    pub lhs_span: ColumnSpan,
    pub rhs: OpsExpr,
    pub rhs_span: ColumnSpan,
}

#[derive(Debug, Clone, PartialEq)]
pub enum OutcomeKind {
    Fail,
    NoMatch,
    Reject,
    Pass,
    Try(Word),
    Frame(Word),
    Extern(Word),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutcomeWord {
    Fail,
    NoMatch,
    Reject,
    Pass,
    Try,
    Frame,
    Extern,
}

impl OutcomeWord {
    pub fn word(self) -> &'static str {
        match self {
            OutcomeWord::Fail => "fail",
            OutcomeWord::NoMatch => "nomatch",
            OutcomeWord::Reject => "reject",
            OutcomeWord::Pass => "pass",
            OutcomeWord::Try => "try",
            OutcomeWord::Frame => "frame",
            OutcomeWord::Extern => "extern",
        }
    }
}

impl OutcomeKind {
    pub fn head(&self) -> OutcomeWord {
        match self {
            OutcomeKind::Fail => OutcomeWord::Fail,
            OutcomeKind::NoMatch => OutcomeWord::NoMatch,
            OutcomeKind::Reject => OutcomeWord::Reject,
            OutcomeKind::Pass => OutcomeWord::Pass,
            OutcomeKind::Try(_) => OutcomeWord::Try,
            OutcomeKind::Frame(_) => OutcomeWord::Frame,
            OutcomeKind::Extern(_) => OutcomeWord::Extern,
        }
    }

    pub fn word(&self) -> &'static str {
        self.head().word()
    }

    pub fn argument(&self) -> Option<&Word> {
        match self {
            OutcomeKind::Try(name) | OutcomeKind::Frame(name) | OutcomeKind::Extern(name) => Some(name),
            OutcomeKind::Fail | OutcomeKind::NoMatch | OutcomeKind::Reject | OutcomeKind::Pass => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutcomeStmt {
    pub span: ChainSpan,
    pub kind: OutcomeKind,
}
