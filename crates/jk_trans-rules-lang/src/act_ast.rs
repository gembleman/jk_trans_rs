use crate::act_grammar::TargetList;
use crate::act_view::ViewMap;
use crate::grammar_base::BoundCount;
use crate::rewrite_syntax::{Col, Filter};
use jk_trans_rules_ir::value_text::QuoteFault;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextSpan {
    pub start: u32,
    pub end: u32,
}

impl TextSpan {
    pub(crate) fn of(start: usize, end: usize) -> Self {
        TextSpan { start: start as u32, end: end as u32 }
    }

    pub(crate) fn len(self) -> usize {
        (self.end - self.start) as usize
    }

    pub(crate) fn range(self) -> std::ops::Range<usize> {
        self.start as usize..self.end as usize
    }
}

pub(crate) type Word = TextSpan;

pub(crate) struct ParsedAction {
    pub head: ActionHead,
    pub text_issue: Option<TextIssue>,
    pub body: Result<ActionSyntax, LexFailure>,
}

impl ParsedAction {
    pub(crate) fn order_operands(&self) -> Option<&OrderOperands> {
        match &self.body {
            Ok(ActionSyntax { action: Ok(ActExpr::Order { operands }), .. }) => Some(operands),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeadWord {
    Keep,
    Blank,
    Copy,
    Lemma,
    Retag,
    Token,
    Merge,
    Split,
    Order,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BlankTarget {
    Absent,
    Moved,
    Named,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ActionHead {
    pub word: HeadWord,
    pub open: bool,
    pub closed: bool,
    pub blank_prefix: bool,
    pub blank_target: BlankTarget,
}

impl ActionHead {
    pub(crate) fn is_order_form(&self) -> bool {
        self.word == HeadWord::Order && self.open && self.closed
    }

    pub(crate) fn is_merge_open(&self) -> bool {
        self.word == HeadWord::Merge && self.open
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextIssue {
    Separator(TextSpan),
    Control(TextSpan),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LexFailure {
    BlankWords(TextSpan),
    UnclosedQuote { at: u32 },
    EmptyQuotes { at: u32 },
    BadEscape { at: u32, len: u32, fault: QuoteFault },
}

pub(crate) struct ActionSyntax {
    pub head: ActionHead,
    pub view: ViewMap,
    pub action: Result<ActExpr, &'static str>,
    pub dollars: Vec<DollarSite>,
    pub references: Vec<ReferenceSite>,
}

pub(crate) enum ActExpr {
    Keep,
    Blank(Vec<BlankArg>),
    Copy { source: TextSpan, edit: Option<EditBody> },
    Lemma { args: Vec<ValueExpr> },
    Retag { args: Vec<ValueExpr> },
    Token(EditBody),
    Merge { base: Option<TextSpan>, edit: EditBody },
    Split { pieces: Vec<SplitPiece> },
    Order { operands: OrderOperands },
}

pub(crate) enum BlankShape {
    Moved,
    Named { place: TextSpan, moved: bool },
    Malformed,
}

pub(crate) struct BlankArg {
    pub span: TextSpan,
    pub shape: BlankShape,
}

pub(crate) struct OrderOperands {
    pub span: TextSpan,
    pub list: TargetList,
}

pub(crate) enum SplitPiece {
    Token(EditBody),
    NotToken(TextSpan),
}

pub(crate) enum ArgFault {
    NotKeyFirst(TextSpan),
    LooseWord(TextSpan),
}

pub(crate) struct EditBody {
    pub span: TextSpan,
    pub items: Result<Vec<EditItem>, ArgFault>,
}

pub(crate) enum EditItem {
    Field { key: u8, span: TextSpan, value: ValueExpr },
    Fresh { span: TextSpan, value: Option<TextSpan> },
    Inherit(TextSpan),
    NoOrth(TextSpan),
}

impl EditItem {
    pub(crate) fn fresh_value(&self) -> Option<TextSpan> {
        match self {
            EditItem::Fresh { value, .. } => *value,
            _ => None,
        }
    }
}

pub(crate) struct ValueExpr {
    pub span: TextSpan,
    pub sites: Vec<SiteCut>,
    pub form: Option<FormCut>,
}

pub(crate) struct SiteCut {
    pub site: DollarSite,
    pub at: u32,
    pub named_end: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FormCut {
    pub question: u32,
    pub colon: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SelfKind {
    Surface,
    Kana,
}

pub(crate) struct DollarSite {
    pub at: u32,
    pub name: TextSpan,
    pub index: Option<TextSpan>,
    pub named: Option<NamedCandidate>,
    pub self_marker: Option<SelfKind>,
    pub self_suffix: Option<SelfSuffix>,
}

pub(crate) enum SelfSuffix {
    Filter(SuffixCut),
    Unknown,
}

pub(crate) struct SuffixCut {
    pub filter: Filter,
    pub word: TextSpan,
}

pub(crate) struct SliceSite {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

pub(crate) struct SliceFault {
    pub message: String,
    pub counted: Option<BoundCount>,
}

impl SliceFault {
    pub(crate) fn plain(message: impl Into<String>) -> Self {
        SliceFault { message: message.into(), counted: None }
    }
}

pub(crate) struct NamedCandidate {
    pub col: (Col, TextSpan),
    pub slice: Result<Option<SliceSite>, SliceFault>,
    pub filters: Vec<(Filter, TextSpan)>,
    pub unknown_suffix: bool,
    pub used: u32,
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReferenceSite {
    CopySource(Word),
    BlankSource(Word),
    MergeBase(Word),
    Dollar(u32),
}
