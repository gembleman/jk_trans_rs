use crate::cst::SourceSpan;

#[derive(Debug, Clone, PartialEq)]
pub struct CondExpr {
    pub span: SourceSpan,
    pub alts: Vec<TestAlt>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diag {
    pub span: SourceSpan,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CellLayer {
    #[default]
    Off,
    On,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellExpr {
    pub span: SourceSpan,
    pub arms: Vec<CellArm>,
    pub lead_sigil: bool,
    pub(crate) strict: Option<Diag>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellArm {
    pub bar: Option<SourceSpan>,
    pub items: Vec<CellItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellItem {
    pub span: SourceSpan,
    pub head: SourceSpan,
    pub reference: Option<String>,
    pub kind: ItemKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ItemKind {
    Check(TokenCheck),
    None_,
    Unread(Unread),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FaultKind {
    Grammar,
    GluedBar,
    NoneInGroup,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Unread {
    pub consumed: SourceSpan,
    pub fault: Diag,
    pub reason: FaultKind,
    pub open_quote: Option<SourceSpan>,
}

impl CellArm {
    fn into_alt(self, whole: SourceSpan) -> TestAlt {
        let span = match (self.items.first(), self.items.last()) {
            (Some(first), Some(last)) => SourceSpan { start: first.span.start, end: last.span.end, ..whole },
            _ => whole,
        };
        let tests = self
            .items
            .into_iter()
            .filter_map(|item| match item.kind {
                ItemKind::Check(check) => Some(check),
                ItemKind::None_ | ItemKind::Unread(_) => None,
            })
            .collect();
        TestAlt { span, tests }
    }
}

impl CellExpr {
    pub fn into_test(self) -> Result<CondExpr, Diag> {
        if let Some(diag) = self.strict {
            return Err(diag);
        }
        let whole = self.span;
        let alts = self.arms.into_iter().map(|arm| arm.into_alt(whole)).collect();
        Ok(CondExpr { span: whole, alts })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TestAlt {
    pub span: SourceSpan,
    pub tests: Vec<TokenCheck>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenCheck {
    Field(FieldCheck),
    Contains(ContainsCheck),
    Class(ClassCheck),
    Same(SameCheck),
    Edge(EdgeCheck),
    Macro(MacroCheck),
    Flag(FlagCheck),
    Always(AlwaysCheck),
    Group(GroupCheck),
}

impl TokenCheck {
    pub fn span(&self) -> SourceSpan {
        match self {
            TokenCheck::Field(check) => check.span,
            TokenCheck::Contains(check) => check.span,
            TokenCheck::Class(check) => check.span,
            TokenCheck::Same(check) => check.span,
            TokenCheck::Edge(check) => check.span,
            TokenCheck::Macro(check) => check.span,
            TokenCheck::Flag(check) => check.span,
            TokenCheck::Always(check) => check.span,
            TokenCheck::Group(check) => check.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub key: String,
    pub values: Vec<FieldValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldValue {
    pub span: SourceSpan,
    pub kind: FieldValueKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FieldValueKind {
    Exact(String),
    Prefix(String),
    PrefixAndSuffix,
    Suffix(String),
    List { name: String, suffix: bool },
    Quoted(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainsCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub key: String,
    pub values: Vec<ContainsValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ContainsValue {
    pub span: SourceSpan,
    pub kind: ContainsValueKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ContainsValueKind {
    Text(String),
    List(String),
    Quoted(String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CharRange {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CountRange {
    pub from: Option<usize>,
    pub to: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassItem {
    pub span: SourceSpan,
    pub kind: ClassItemKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClassItemKind {
    Name(String),
    Literal(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClassCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub key: String,
    pub slice: Option<CharRange>,
    pub classes: Vec<ClassItem>,
    pub count: Option<CountRange>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotOperand {
    pub key: String,
    pub slice: Option<CharRange>,
    pub filters: Vec<String>,
    pub len: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SameCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub left: SlotOperand,
    pub right: SlotOperand,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum EdgeWord {
    Bos,
    Eos,
    Vacant,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EdgeCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub word: EdgeWord,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MacroCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AlwaysCheck {
    pub span: SourceSpan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Adj,
    Ek,
    El,
}

pub const FLAG_VALUE: &str = "y";

impl Flag {
    pub const ALL: [(Flag, &'static str); 3] = [(Flag::Adj, "adj"), (Flag::Ek, "ek"), (Flag::El, "el")];

    pub fn key(self) -> &'static str {
        Self::ALL.iter().find(|(flag, _)| *flag == self).map_or("", |(_, key)| key)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FlagCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub flag: Flag,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GroupCheck {
    pub span: SourceSpan,
    pub negated: bool,
    pub alts: Vec<TestAlt>,
    pub open_gap: bool,
    pub close_gap: bool,
}
