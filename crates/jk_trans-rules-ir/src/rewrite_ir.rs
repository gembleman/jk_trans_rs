use std::marker::PhantomData;
use std::ops::Range;

use crate::ir_codec::{
    ArenaLen, Bounds, IrCodec, mix_name, mix_number, put_slice, start_hash, take_byte_vec, take_vec, wire_shape,
};
use crate::rewrite_syntax::band_order::{AnalysisRust, BranchRust, GrammarRust, LexicalRust};

macro_rules! id_types {
    ($($(#[$meta:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$meta])*
            #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
            pub struct $name(pub u32);
        )*
    };
}

id_types!(
    RuleId,
    SlotId,
    EditId,
    OriginId,
);

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct StrId {
    pub start: u32,
    pub len: u32,
}

pub struct SliceId<T> {
    pub start: u32,
    pub len: u32,
    marker: PhantomData<fn() -> T>,
}

impl<T> SliceId<T> {
    pub const fn new(start: u32, len: u32) -> Self {
        Self { start, len, marker: PhantomData }
    }
    pub fn range(self) -> Range<usize> {
        self.start as usize..(self.start + self.len) as usize
    }
}

impl<T> Clone for SliceId<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for SliceId<T> {}
impl<T> PartialEq for SliceId<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.start, self.len) == (other.start, other.len)
    }
}
impl<T> Eq for SliceId<T> {}
impl<T> std::fmt::Debug for SliceId<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}+{}", self.start, self.len)
    }
}

named_enum! {
    StageKind {
        Lexical = "lexical",
        Analysis = "analysis",
        Grammar = "grammar",
        Branch = "branch",
    }
}

named_enum! {
    TextKey {
        Surface = "s",
        Lemma = "l",
        LemmaBase = "lb",
        Kana = "k",
        LemmaKana = "r",
        Pos = "p",
        Form = "f",
        ConjType = "t",
    }
}

pub type ColKind = TextKey;

impl TextKey {
    pub fn is_string_key(self) -> bool {
        matches!(self, Self::Surface | Self::Lemma | Self::LemmaBase | Self::Kana | Self::LemmaKana)
    }

    pub fn is_reading_key(self) -> bool {
        matches!(self, Self::Kana | Self::LemmaKana)
    }

    pub fn strip_name(text: &str) -> Option<(Self, &str)> {
        Self::ALL
            .iter()
            .filter_map(|&key| text.strip_prefix(key.name()).map(|rest| (key, rest)))
            .min_by_key(|(_, rest)| rest.len())
    }

    pub fn strip_string_name(text: &str) -> Option<(Self, &str)> {
        Self::strip_name(text).filter(|(key, _)| key.is_string_key())
    }
}

impl StageKind {
    pub fn rust_step_names(self) -> &'static [&'static str] {
        match self {
            StageKind::Lexical => LexicalRust::NAMES,
            StageKind::Analysis => AnalysisRust::NAMES,
            StageKind::Grammar => GrammarRust::NAMES,
            StageKind::Branch => BranchRust::NAMES,
        }
    }

    pub fn rust_enum_name(self) -> &'static str {
        match self {
            StageKind::Lexical => "LexicalRust",
            StageKind::Analysis => "AnalysisRust",
            StageKind::Grammar => "GrammarRust",
            StageKind::Branch => "BranchRust",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColumnSide {
    Left,
    Right,
    Head,
    Dep,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum QuantIR {
    One,
    Opt,
    Greedy,
    GreedyBounded(u8),
    Lazy,
    LazyBounded(u8),
}

impl QuantIR {
    pub fn is_repeat(self) -> bool {
        matches!(self, Self::Greedy | Self::GreedyBounded(_) | Self::Lazy | Self::LazyBounded(_))
    }

    pub fn is_lazy(self) -> bool {
        matches!(self, Self::Lazy | Self::LazyBounded(_))
    }

    pub fn max_cells(self) -> usize {
        match self {
            Self::One | Self::Opt => 1,
            Self::Greedy | Self::Lazy => usize::MAX,
            Self::GreedyBounded(limit) | Self::LazyBounded(limit) => usize::from(limit),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, crate::wire::Wire)]
pub enum CompareMode {
    Equal,
    Prefix,
    Suffix,
    Exact,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum FilterKind {
    Kata,
    Hira,
    #[strum(serialize = "nolong")]
    NoLong,
    Udan,
    Edan,
    Stretch,
    Godan,
    Row,
    Dict,
    #[strum(serialize = "elbase")]
    ElongBase,
}

pub const BIG_VOWEL_MARK_NAME: &str = "big_vowel";
pub const TOKORO_YANGBO_MARK_NAME: &str = "tokoro_yangbo";

#[derive(Clone, Copy, PartialEq, Eq, Debug, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum MarkKind {
    MoveVerb,
    DerivedNominal,
    Cognition,
    SaidVerb,
    RenyouNoun,
    Colloquial,
    Polite,
    ReSuDesu,
    OldManJa,
    DeSuru,
    EmbeddedNegation,
    Elongated,
    IndirectQuestion,
    CauseTe,
    MovedComma,
    DropMeiwaku,
    DropTto,
    DropMergeTail,
    KanaName,
    Collocation,
    ElongationTilde,
    HouPerson,
    HouSide,
    HouUnknown,
    Literary,
    PostpositionFrame,
    ShopHost,
    PersonHost,
    AlternationClose,
    StatedNoun,
    Wondering,
}

impl MarkKind {
    pub fn group(self) -> u8 {
        match self {
            Self::MovedComma => 1,
            Self::DropMeiwaku | Self::DropTto | Self::DropMergeTail => 2,
            Self::KanaName => 3,
            Self::Collocation => 4,
            Self::Elongated => 5,
            Self::HouPerson | Self::HouSide | Self::HouUnknown => 6,
            _ => 0,
        }
    }

    pub fn is_readable_by_condition(self) -> bool {
        self.group() == 0
            || matches!(self, Self::Collocation | Self::Elongated | Self::HouPerson | Self::HouSide)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, crate::wire::Wire)]
pub struct SpanIR {
    pub from: Option<i32>,
    pub to: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CompareIR {
    pub mode: CompareMode,
    pub text: StrId,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct CondRange {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OperandIR {
    pub key: TextKey,
    pub span: Option<SpanIR>,
    pub filters: SliceId<FilterKind>,
    pub len: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PredicateIR {
    Compare { key: TextKey, values: SliceId<CompareIR> },
    Contains { key: TextKey, needles: SliceId<StrId> },
    Class { key: TextKey, mask: u16, set: StrId, min: u64, max: Option<u64>, span: Option<SpanIR> },
    Same(OperandIR, OperandIR),
    Adjacent,
    Stretch,
    MissingToken,
    EndsKanji { values: SliceId<CompareIR> },
    Ni { values: SliceId<CompareIR> },
    Dict { exact: bool, values: SliceId<CompareIR> },
    SemClass { values: SliceId<CompareIR> },
    SemClassSuffix { values: SliceId<CompareIR> },
    SemClassSurface { values: SliceId<CompareIR> },
    NounClass { values: SliceId<CompareIR> },
    NounFacet { values: SliceId<CompareIR> },
    JoinedNounFacet { values: SliceId<CompareIR> },
    WlspCode { values: SliceId<CompareIR> },
    Government { values: SliceId<CompareIR> },
    Mark { values: SliceId<CompareIR> },
    FormKind { values: SliceId<CompareIR> },
    OriginSurface { values: SliceId<CompareIR> },
    Extern { values: SliceId<CompareIR> },
    Vacant,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CondIR {
    pub pred: PredicateIR,
    pub neg: bool,
    pub range: CondRange,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TermIR {
    pub conds: SliceId<CondIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotIR {
    pub quant: QuantIR,
    pub terms: SliceId<TermIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RelativeToken(pub i32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RejectAtomIR {
    pub at: RelativeToken,
    pub conds: SliceId<CondIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RejectIR {
    pub atoms: SliceId<RejectAtomIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContextColumnIR {
    pub side: ColumnSide,
    pub reject: bool,
    pub items: SliceId<SlotIR>,
    pub next: Option<u32>,
    pub repeat: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ContextIR {
    pub columns: SliceId<ContextColumnIR>,
    pub lazy: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptureRef {
    Slot(SlotId),
    Context { side: Side, item: u32 },
    RelativeToken(RelativeToken),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadExprIR {
    Literal(StrId),
    SelfSurface,
    SelfKana,
    Field { at: CaptureRef, col: ColKind, span: Option<SpanIR>, filters: SliceId<FilterKind> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextValueIR {
    Keep,
    Literal(StrId),
    Template(SliceId<ReadExprIR>),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FieldValueIR {
    Keep,
    Set(StrId),
    ByForm { prefix: StrId, yes: StrId, no: StrId },
    Ref { at: CaptureRef, col: ColKind },
    RefGodan { at: CaptureRef },
    RefRow { at: CaptureRef, col: ColKind },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WriteBase {
    Clone,
    Fresh { goshu: StrId },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OrthPolicy {
    Default,
    Inherit,
    Clear,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditPlanIR {
    pub surface: TextValueIR,
    pub pos: FieldValueIR,
    pub lemma: TextValueIR,
    pub conj_type: FieldValueIR,
    pub form: FieldValueIR,
    pub kana: TextValueIR,
    pub reading: Option<StrId>,
    pub write: WriteBase,
    pub orth: OrthPolicy,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadSource {
    SelfToken,
    Named(CaptureRef),
    LastMerged,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ActionIR {
    Keep,
    Blank { moved: bool, from: ReadSource },
    Edit(EditId),
    Copy { from: CaptureRef, edit: Option<EditId> },
    Merge { last: SlotId, base: ReadSource, edit: EditId },
    Split { last: SlotId, pieces: SliceId<EditPlanIR> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GuardIR {
    Cond { slot: SlotId, terms: SliceId<TermIR> },
    Consumed { slot: SlotId },
    ContextCond { side: Side, item: u32, terms: SliceId<TermIR> },
    ContextTaken { side: Side, item: u32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SlotActionIR {
    pub action: ActionIR,
    pub marks: SliceId<MarkKind>,
    pub guard: Option<GuardIR>,
    pub later: SliceId<SlotActionIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextPartIR {
    Slots { from: SlotId, to: SlotId },
    Context { side: Side, item: u32 },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TextCondIR {
    pub parts: SliceId<TextPartIR>,
    pub trim: StrId,
    pub strip: StrId,
    pub terms: SliceId<TermIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OrderIR {
    pub from: SlotId,
    pub to: SlotId,
    pub perm: SliceId<SlotId>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnchorField {
    Surface,
    Lemma,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnchorIR {
    Scan,
    Indexed { field: AnchorField, slot: SlotId, members: SliceId<StrId> },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OriginIR {
    pub line: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RuleIR {
    pub stage: StageKind,
    pub id: StrId,
    pub block_id: Option<StrId>,
    pub band: u32,
    pub join: bool,
    pub pass: u32,
    pub source_order: u32,
    pub origin: OriginId,
    pub anchor: AnchorIR,
    pub left: SliceId<TermIR>,
    pub slots: SliceId<SlotIR>,
    pub right: SliceId<TermIR>,
    pub rejects: SliceId<RejectIR>,
    pub ctx: Option<ContextIR>,
    pub texts: SliceId<TextCondIR>,
    pub actions: SliceId<Option<SlotActionIR>>,
    pub order: Option<OrderIR>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommonKindIR {
    List,
    Cond,
    Pattern,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CommonBody {
    List { words: SliceId<StrId> },
    Cond { terms: SliceId<TermIR> },
    Pattern { slots: SliceId<SlotIR> },
}

pub type SpanPair = (u32, u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CommonDeclIR {
    pub kind: CommonKindIR,
    pub name: StrId,
    pub line: u32,
    pub span: SpanPair,
    pub name_span: SpanPair,
    pub body_spans: SliceId<SpanPair>,
    pub body: CommonBody,
}

#[derive(Clone, Copy)]
pub struct CommonView<'a> {
    pub ir: RewriteIR<'a>,
    pub decls: &'a [CommonDeclIR],
    pub spans: &'a [SpanPair],
}

impl CommonView<'_> {
    pub fn first_difference(&self, other: &CommonView<'_>) -> Option<&'static str> {
        if let Some(name) = self.ir.first_difference(&other.ir) {
            return Some(name);
        }
        if self.decls != other.decls {
            return Some("decls");
        }
        (self.spans != other.spans).then_some("spans")
    }
}

pub trait Arena<'a, T> {
    fn arena(&self) -> &'a [T];
}

pub trait Store<T> {
    fn store(&mut self) -> &mut Vec<T>;
}

macro_rules! arenas {
    ($($field:ident: $ty:ty),* $(,)?) => {
        #[derive(Default, Debug)]
        pub struct OwnedRewriteIR {
            pub pool: String,
            $(pub $field: Vec<$ty>,)*
        }

        #[derive(Clone, Copy)]
        pub struct RewriteIR<'a> {
            pub pool: &'a str,
            $(pub $field: &'a [$ty],)*
        }

        impl OwnedRewriteIR {
            pub fn view(&self) -> RewriteIR<'_> {
                RewriteIR { pool: &self.pool, $($field: &self.$field,)* }
            }

            pub fn take_arenas(input: &mut &[u8]) -> Result<Self, String> {
                let pool = String::from_utf8(take_byte_vec(input)?).map_err(|_| "the text pool is not UTF-8".to_string())?;
                Ok(Self { pool, $($field: take_vec(input)?,)* })
            }
        }

        impl RewriteIR<'_> {
            pub fn check_arenas(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
                $(for item in self.$field {
                    item.check(bounds, errors);
                })*
            }

            pub fn put_arenas(&self, out: &mut Vec<u8>) {
                put_slice(self.pool.as_bytes(), out);
                $(put_slice(self.$field, out);)*
            }

            pub fn differing_arenas(&self, other: &RewriteIR<'_>) -> Vec<&'static str> {
                let mut names = Vec::new();
                if self.pool != other.pool {
                    names.push("pool");
                }
                $(if self.$field != other.$field {
                    names.push(stringify!($field));
                })*
                names
            }

            pub fn first_difference(&self, other: &RewriteIR<'_>) -> Option<&'static str> {
                self.differing_arenas(other).first().copied()
            }

            pub const fn schema_fingerprint() -> u64 {
                let mut hash = mix_number(start_hash(), wire_shape());
                $(
                    hash = mix_name(hash, stringify!($field));
                    hash = mix_number(hash, std::mem::size_of::<$ty>() as u64);
                )*
                hash
            }

            pub fn arena_sizes(&self) -> Vec<(&'static str, usize)> {
                vec![$((stringify!($field), self.$field.len()),)*]
            }
        }

        $(
            impl ArenaLen<$ty> for Bounds<'_> {
                fn arena_len(&self) -> usize {
                    self.ir.$field.len()
                }
            }
            impl<'a> Arena<'a, $ty> for RewriteIR<'a> {
                fn arena(&self) -> &'a [$ty] {
                    self.$field
                }
            }
            impl Store<$ty> for OwnedRewriteIR {
                fn store(&mut self) -> &mut Vec<$ty> {
                    &mut self.$field
                }
            }
        )*
    };
}

arenas!(
    rules: RuleIR,
    slots: SlotIR,
    terms: TermIR,
    conds: CondIR,
    compares: CompareIR,
    strs: StrId,
    slot_ids: SlotId,
    rejects: RejectIR,
    reject_atoms: RejectAtomIR,
    columns: ContextColumnIR,
    reads: ReadExprIR,
    filters: FilterKind,
    edits: EditPlanIR,
    actions: Option<SlotActionIR>,
    cases: SlotActionIR,
    marks: MarkKind,
    texts: TextCondIR,
    text_parts: TextPartIR,
    origins: OriginIR,
);

fn index(len: usize) -> u32 {
    u32::try_from(len).expect("IR arena exceeds the u32 range")
}

impl OwnedRewriteIR {
    pub fn push_text(&mut self, text: &str) -> StrId {
        let id = StrId { start: index(self.pool.len()), len: index(text.len()) };
        self.pool.push_str(text);
        id
    }

    pub fn alloc<T>(&mut self, items: Vec<T>) -> SliceId<T>
    where
        Self: Store<T>,
    {
        let arena = self.store();
        let id = SliceId::new(index(arena.len()), index(items.len()));
        arena.extend(items);
        id
    }

    pub fn push<T>(&mut self, item: T) -> u32
    where
        Self: Store<T>,
    {
        let arena = self.store();
        let at = index(arena.len());
        arena.push(item);
        at
    }
}

pub fn pool_text(pool: &str, id: StrId) -> &str {
    &pool[id.start as usize..(id.start + id.len) as usize]
}

impl<'a> RewriteIR<'a> {
    pub fn text(&self, id: StrId) -> &'a str {
        pool_text(self.pool, id)
    }

    pub fn slice<T>(&self, id: SliceId<T>) -> &'a [T]
    where
        Self: Arena<'a, T>,
    {
        &self.arena()[id.range()]
    }
}
