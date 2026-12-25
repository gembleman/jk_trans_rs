use crate::table_ir::CondIR;

pub const KIND_NAMES: [&str; 5] = ["Nominal", "Predicate", "Adverbial", "Independent", "Symbol"];

pub const ALL_KINDS: KindMask = KindMask((1 << KIND_NAMES.len()) - 1);

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct KindMask(pub u8);

impl KindMask {
    pub const NONE: KindMask = KindMask(0);

    pub fn of_name(name: &str) -> Option<KindMask> {
        KIND_NAMES.iter().position(|candidate| *candidate == name).map(|bit| KindMask(1 << bit))
    }

    pub fn union(self, other: KindMask) -> KindMask {
        KindMask(self.0 | other.0)
    }

    pub fn contains_bit(self, bit: u8) -> bool {
        self.0 >> bit & 1 != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, strum::EnumString, crate::wire::Wire)]
#[strum(serialize_all = "snake_case")]
pub enum Scope {
    Seg,
    Next,
    Line,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::Seg, Scope::Next, Scope::Line];

    pub fn word(self) -> &'static str {
        self.into()
    }

    pub fn can_read(self, target: Scope, redirects_line: bool) -> bool {
        target != Scope::Line || self == Scope::Line || redirects_line
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, crate::wire::Wire)]
pub enum Rel {
    Prev2,
    Prev,
    SelfSeg,
    Next,
    Next2,
    Ref(FactId),
    Scan(ScanId),
}

impl Rel {
    pub const ALL: [Rel; 5] = [Rel::Prev2, Rel::Prev, Rel::SelfSeg, Rel::Next, Rel::Next2];

    pub fn of_word(word: &str) -> Option<Rel> {
        Rel::ALL.into_iter().find(|rel| rel.word() == word)
    }

    pub fn word(self) -> &'static str {
        match self {
            Rel::Prev2 => "prev2",
            Rel::Prev => "prev",
            Rel::SelfSeg => "self",
            Rel::Next => "next",
            Rel::Next2 => "next2",
            Rel::Ref(_) => "ref",
            Rel::Scan(_) => "scan",
        }
    }

    pub fn offset(self) -> Option<isize> {
        match self {
            Rel::Prev2 => Some(-2),
            Rel::Prev => Some(-1),
            Rel::SelfSeg => Some(0),
            Rel::Next => Some(1),
            Rel::Next2 => Some(2),
            Rel::Ref(_) | Rel::Scan(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, crate::wire::Wire)]
pub enum Part {
    Content,
    Function,
    Span,
}

impl Part {
    pub fn of_word(word: &str) -> Option<Part> {
        match word {
            "content" => Some(Part::Content),
            "function" => Some(Part::Function),
            "span" => Some(Part::Span),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Pick {
    First,
    Last,
    At(u8),
    FromEnd(u8),
    Before(u8),
    Back(u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct Anchor {
    pub rel: Rel,
    pub part: Part,
    pub pick: Pick,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, crate::wire::Wire)]
pub enum SeqMode {
    Exact,
    Starts,
    Ends,
}

pub type FactId = u16;
pub type NativeId = u16;
pub type ScanId = u16;
pub type EnumId = u16;

pub const MAX_ENUM_VARIANTS: usize = 249;
pub const OVERRIDE_VALUE_BIT: u16 = 1 << 15;
pub const MAX_LAZY_FACTS: usize = OVERRIDE_VALUE_BIT as usize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FactTy {
    Bool,
    Enum(EnumId),
    OptEnum(EnumId),
    Seg,
}

impl FactTy {
    pub fn enum_id(self) -> Option<EnumId> {
        match self {
            FactTy::Bool | FactTy::Seg => None,
            FactTy::Enum(id) | FactTy::OptEnum(id) => Some(id),
        }
    }

    pub fn ordinal_of(self, variant: usize) -> u8 {
        let shift = usize::from(matches!(self, FactTy::OptEnum(_)));
        (variant + shift) as u8
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnumDecl {
    pub name: String,
    pub path: String,
    pub variants: Vec<String>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum Expr<'a> {
    Const(bool),
    Fact(FactId),
    Exists(Rel),
    Kind { rel: Rel, mask: KindMask },
    Empty { rel: Rel, part: Part, empty: bool },
    Tok { anchor: Anchor, cond: CondIR<'a> },
    TokGuard { anchor: Anchor, guard: NativeId },
    Seq { rel: Rel, part: Part, mode: SeqMode, conds: &'a [CondIR<'a>], optional: u32 },
    Any { rel: Rel, part: Part, cond: CondIR<'a> },
    SegNative { rel: Rel, native: NativeId },
    EnumNative { rel: Rel, native: NativeId },
    SegOf(Rel),
    SegNone,
    SegIf { cond: &'a Expr<'a>, then: &'a Expr<'a>, other: &'a Expr<'a> },
    Scan { scan: ScanId },
    Not(&'a Expr<'a>),
    And(&'a [Expr<'a>]),
    Or(&'a [Expr<'a>]),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct FactDef<'a> {
    pub name: &'a str,
    pub scope: Scope,
    pub ty: FactTy,
    pub expr: Expr<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr, crate::wire::Wire)]
pub enum Dir {
    Back,
    Ahead,
    Head,
    Deps,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum WalkRule<'a> {
    Stop(Expr<'a>),
    Skip { when: Expr<'a>, once: bool },
    Find(Expr<'a>),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum TokTest<'a> {
    Cond(CondIR<'a>),
    Guard(NativeId),
    NotGuard(NativeId),
}

pub type TokAll<'a> = &'a [TokTest<'a>];

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct HitSeq<'a> {
    pub elems: &'a [TokAll<'a>],
    pub anchor: u8,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum ScanResult<'a> {
    First { rules: &'a [WalkRule<'a>], end: bool },
    Latest { hits: &'a [HitSeq<'a>], stop: &'a [HitSeq<'a>] },
    Target { rules: &'a [WalkRule<'a>] },
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct ScanDef<'a> {
    pub name: &'a str,
    pub scope: Scope,
    pub dir: Dir,
    pub from: Rel,
    pub limit: Option<u16>,
    pub result: ScanResult<'a>,
}

impl ScanDef<'_> {
    pub fn is_seg_valued(&self) -> bool {
        matches!(self.result, ScanResult::Target { .. })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeKind {
    SegFact,
    SegValue,
    TokGuard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeRead {
    Fact(FactId),
    Scan(ScanId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NativeDecl {
    pub name: String,
    pub kind: NativeKind,
    pub ty: FactTy,
    pub reads: Vec<NativeRead>,
}

#[derive(Clone, Copy, Debug)]
pub struct NativeReads<'a> {
    pub name: &'a str,
    pub reads: &'a [NativeRead],
}

#[derive(Clone, Debug, Default)]
pub struct FactTable<'a> {
    pub facts: Vec<FactDef<'a>>,
    pub scans: Vec<ScanDef<'a>>,
    pub natives: Vec<NativeDecl>,
    pub enums: Vec<EnumDecl>,
}
