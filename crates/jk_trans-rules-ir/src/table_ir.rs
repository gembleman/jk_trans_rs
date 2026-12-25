pub use crate::generate_ir::{FrameElem, Origin, PayloadPat};
pub use crate::key_mode::KeyMode;
pub use crate::generate_schema::EnumKind;
pub use crate::generate_schema::{
    BaseRole, CaseRole, CompoundGate, DeDefault, DeFinish, DeKind, FromSense, GenitiveDrop, GenitivePair, MergeRecord, NominalEmit, ParticleMood, ParticleSenseKind, PhraseEmit, Polarity, PredKind, PredicateRole, SegKind, SentenceCue,
    TailJoin, Tense, TypedFlag, VerbRealize,
};
pub use crate::generate_schema::{DeMoHeadKind, KotoHead, KotoOutcome, PoliteFlags, TameRole, Truth};
pub use crate::generate_schema::{CauseKind, CausePoliteness, Connective, HostForm, ResultCausation};
pub use crate::generate_schema::Particle as SchemaParticle;
pub use crate::generate_schema::{NoChainAsk, PoliteCloseForm};
pub use crate::chain_ir::{FrameName, Rel as ClauseRel};
pub use crate::generate_schema::{CparticleFlag, CparticleForm, CparticleKind, CparticleLead, CparticleShape};
use crate::form_set::FormSet;
use crate::generate_schema::EnumValue;
use crate::op_names::OP_NAMES;
use crate::affix_data::{LoanRule, SinoSuffix};
use crate::lexicon_rules::{ClassShift, CollocationEntry, CompoundWord};
use crate::table_data::{FollowFrame, LoanGloss, NounHead};
pub use crate::rewrite_syntax::token_cond::{CharSlice, Key, Pat, PatMode, TextKey};

named_enum! {
    ColumnRole.keyword {
        Key = "key",
        Choose = "choose",
        Require = "require",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum CellShape {
    PrefixTokens,
    SurfaceRun,
    Surface,
    Token,
    OptionalToken { after: u8 },
    Tokens,
    WholeTokens,
    Frames,
    Enum(EnumKind),
    DerivedEnum { kind: EnumKind, after: u8 },
    Lexeme,
    Facts(EnumKind),
    TextKey(KeyMode),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct ColumnIR<'a> {
    pub name: &'a str,
    pub role: ColumnRole,
    pub shape: CellShape,
}

named_enum! {
    ResultType {
        TailEnding, ScopeJoin, Ops, Realization, FallbackTail, TailRealization, ChainTail, ConstructionFrame, ConstructionMerge, BaseRole, FromSense, DeKind, DeDefault, DeFinish, GenitivePair, GenitiveDrop, CaseResult,
        FunctionJosa, PredicateRole, QuoteForm, CoverForm, DetachedTail, FixedTail, ParticleMood, FixedPhrase,
        FollowFrame, NounHead, LoanGloss, SinoSuffix, LoanRule, Collocation, CompoundWord, ClassShift, NominalWord,
        KotoHead, KotoOutcome, KotoWord, ParticleSense, DeSense, PoliteTail, TameRole, CompoundGate, Truth, CauseSense,
        DeMoHeadKind, NoChainForms, PoliteCloseForm, Connective, PoliteTense, OrphanOutcome, CompoundParticle, HostForm,
        ResultCausation, Particle
    }
}

impl ResultType {
    pub fn sections(self) -> &'static [&'static str] {
        match self {
            ResultType::ChainTail => &CHAIN_TAIL_SECTIONS,
            _ => &[],
        }
    }
}

const CHAIN_TAIL_SECTIONS: [&str; 2] = ["Finish", "Continue"];

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum SelectPolicy<'a> {
    LongestTokens { column: u8 },
    Sections { order: &'a [u8] },
    GroupOrder,
    HostOrder { column: u8 },
    FileOrder,
    Unique,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct AtomIR<'a> {
    pub negated: bool,
    pub test: TestIR<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum TestIR<'a> {
    Field { key: Key, patterns: &'a [Pat<'a>] },
    Contains { key: TextKey, texts: &'a [&'a str] },
    Form(FormSet),
    Class { key: TextKey, mask: u16, set: &'a str, min: usize, max: usize, span: Option<CharSlice> },
    NoToken,
    Fact(EnumValue),
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct CondIR<'a> {
    pub terms: &'a [&'a [AtomIR<'a>]],
}

named_enum! {
    Quantifier.keyword {
        Any = "any",
        All = "all",
        NoneOf = "none",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum JoinMode {
    Run,
    Until,
    Has,
    Ends,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct JoinIR<'a> {
    pub mode: JoinMode,
    pub texts: &'a [&'a str],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum BoundaryMark {
    ContentEnd,
    InsideFunction,
    SegmentStart(Option<SegKind>),
    CueBefore(SentenceCue),
    NoCueBefore(SentenceCue),
    Adjacent,
    Separated,
}

impl BoundaryMark {
    pub const fn needs(self) -> TableCaps {
        match self {
            BoundaryMark::Adjacent | BoundaryMark::Separated => TableCaps::GAPS,
            BoundaryMark::ContentEnd
            | BoundaryMark::InsideFunction
            | BoundaryMark::SegmentStart(_)
            | BoundaryMark::CueBefore(_)
            | BoundaryMark::NoCueBefore(_) => TableCaps::MARKS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, crate::wire::Wire)]
pub struct TableCaps {
    pub gaps: bool,
    pub marks: bool,
}

impl TableCaps {
    pub const GAPS_WORD: &'static str = "gaps";
    pub const MARKS_WORD: &'static str = "marks";
    pub const NONE: TableCaps = TableCaps { gaps: false, marks: false };
    pub const GAPS: TableCaps = TableCaps { gaps: true, marks: false };
    pub const MARKS: TableCaps = TableCaps { gaps: false, marks: true };

    pub const fn union(self, other: TableCaps) -> TableCaps {
        TableCaps { gaps: self.gaps || other.gaps, marks: self.marks || other.marks }
    }

    pub const fn covers(self, used: TableCaps) -> bool {
        (self.gaps || !used.gaps) && (self.marks || !used.marks)
    }

    pub fn words(self) -> impl Iterator<Item = &'static str> {
        [(self.gaps, Self::GAPS_WORD), (self.marks, Self::MARKS_WORD)]
            .into_iter()
            .filter_map(|(declared, word)| declared.then_some(word))
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CapUse {
    AdjacentFlag,
    Mark(BoundaryMark),
}

impl CapUse {
    pub const fn needs(self) -> TableCaps {
        match self {
            CapUse::AdjacentFlag => TableCaps::GAPS,
            CapUse::Mark(mark) => mark.needs(),
        }
    }
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct StepIR<'a> {
    pub cond: CondIR<'a>,
    pub min: u8,
    pub max: u8,
    pub peek: bool,
    pub adjacent: bool,
    pub join: Option<JoinIR<'a>>,
    pub mark: Option<BoundaryMark>,
}

impl StepIR<'_> {
    pub fn token_required(&self) -> bool {
        self.min > 0 && !(self.peek && self.mark.is_some())
    }
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct PositionIR<'a> {
    pub cond: CondIR<'a>,
    pub adjacent: bool,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub enum CellIR<'a> {
    Free,
    Surface(&'a [&'a str]),
    Sequence(&'a [PositionIR<'a>]),
    Window(&'a [StepIR<'a>]),
    Token(CondIR<'a>),
    Chain(Quantifier, CondIR<'a>),
    Frames(&'a [FrameElem<'a>]),
    Enum(&'a [EnumValue]),
    Facts(CondIR<'a>),
}

impl CellIR<'_> {
    pub fn min_tokens(&self) -> usize {
        match self {
            CellIR::Sequence(positions) => positions.len(),
            CellIR::Window(steps) => steps
                .iter()
                .filter(|step| !step.peek && step.mark.is_none())
                .map(|step| usize::from(step.min))
                .sum(),
            _ => 0,
        }
    }

    pub fn cap_uses(&self) -> impl Iterator<Item = CapUse> {
        let positions: &[PositionIR] = if let CellIR::Sequence(positions) = self { positions } else { &[] };
        let steps: &[StepIR] = if let CellIR::Window(steps) = self { steps } else { &[] };
        let from_positions = positions.iter().filter(|position| position.adjacent).map(|_| CapUse::AdjacentFlag);
        let from_steps = steps.iter().flat_map(|step| {
            let adjacent = step.adjacent.then_some(CapUse::AdjacentFlag);
            adjacent.into_iter().chain(step.mark.map(CapUse::Mark))
        });
        from_positions.chain(from_steps)
    }

    pub fn caps_used(&self) -> TableCaps {
        self.cap_uses().fold(TableCaps::NONE, |caps, used| caps.union(used.needs()))
    }
}

named_enum! {
    Particle.text {
        Bare = "",
        Topic = "는",
        Also = "도",
    }
}

named_enum! {
    ThanMode {
        Gi, Geot
    }
}

named_enum! {
    RelationName {
        And = "And" => "and",
        Condition = "Condition" => "condition",
        Even = "Even" => "even",
        Reason = "Reason" => "reason",
        Concessive = "Concessive" => "concessive",
        Background = "Background" => "background",
        While = "While" => "while",
        Alternative = "Alternative" => "alternative",
        Sequence = "Sequence" => "sequence",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum TailEnding {
    NoNi(Particle),
    Than(Particle, ThanMode),
    Nante,
    Relation(RelationName),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct OpId(pub u8);

impl OpId {
    pub fn from_name(name: &str) -> Option<OpId> {
        OP_NAMES.iter().position(|candidate| *candidate == name).map(|index| OpId(index as u8))
    }

    pub fn name(self) -> &'static str {
        OP_NAMES[usize::from(self.0)]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ScopeJoin {
    Join(OpId),
    AbsorbNeg(OpId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum Realization<'a> {
    Attached { with_coda: &'a str, without_coda: &'a str },
    Word(&'a str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum CoverForm<'a> {
    Sound,
    Absorbed,
    Realized(Realization<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum OrphanOutcome<'a> {
    Defer,
    Realized(Realization<'a>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct TailForms<'a> {
    pub with_coda: &'a str,
    pub without_coda: &'a str,
    pub predicate: &'a str,
    pub plain: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum DetachedTail<'a> {
    Forms(TailForms<'a>),
    Formal { spoken: TailForms<'a>, formal: TailForms<'a> },
    Asked { spoken: TailForms<'a>, formal: TailForms<'a>, asked: TailForms<'a> },
    Relation(RelationName),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum TailRealization<'a> {
    Attach { with_coda: &'a str, without_coda: &'a str },
    Replace(&'a str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FallbackEnding {
    Declarative,
    Propositive,
    Imperative,
    Adnominal,
    Toka,
    WithoutDoing,
    Relation(RelationName),
}

impl FallbackEnding {
    pub fn carries_politeness(self) -> bool {
        matches!(self, FallbackEnding::Declarative | FallbackEnding::Propositive)
    }

    pub fn keyword(self) -> &'static str {
        match self {
            FallbackEnding::Declarative => "declarative",
            FallbackEnding::Propositive => "propositive",
            FallbackEnding::Imperative => "imperative",
            FallbackEnding::Adnominal => "adnominal",
            FallbackEnding::Toka => "toka",
            FallbackEnding::WithoutDoing => "without_doing",
            FallbackEnding::Relation(relation) => relation.keyword(),
        }
    }
}

named_enum! {
    Politeness {
        Plain, Polite
    }
}

named_enum! {
    TailAux {
        Bare, Completive, Progressive
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct FallbackTail {
    pub ending: FallbackEnding,
    pub tense: Tense,
    pub polarity: Polarity,
    pub politeness: Politeness,
    pub aux: TailAux,
}

named_enum! {
    PolarityPolicy {
        Keep, Aff, Neg
    }
}

named_enum! {
    LayerName {
        HardNot = "HARD_NOT",
        Mal = "MAL",
        Oblige = "OBLIGE",
        Prohibit = "PROHIBIT",
        Caus = "CAUS",
        Hard = "HARD",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct ChainFinish<'a> {
    pub frames: &'a [FrameElem<'a>],
    pub source: Option<TypedFlag>,
    pub politeness: Politeness,
    pub polarity: PolarityPolicy,
    pub layers: &'a [LayerName],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ChainTail<'a> {
    Finish(ChainFinish<'a>),
    Continue { layers: &'a [LayerName], peek: u8 },
}

impl ChainTail<'_> {
    pub fn section(&self) -> u8 {
        match self {
            ChainTail::Finish(_) => 0,
            ChainTail::Continue { .. } => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FrameLayer<'a> {
    Phrase { join: TailJoin, text: &'a str, kind: PredKind },
    NegateCopula { join: TailJoin, text: &'a str, kind: PredKind },
    Progressive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum CloseEnding<'a> {
    Frames(&'a [FrameElem<'a>]),
    Relation(ClauseRel),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FrameOutcome<'a> {
    Layer { layer: FrameLayer<'a>, regular: bool, past_folded: bool, dates_past: bool },
    Close { ending: CloseEnding<'a>, tense: Option<Tense>, fold_tense: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct ConstructionFrame<'a> {
    pub outcome: FrameOutcome<'a>,
    pub trace: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ConstructionRecord {
    Fixed(MergeRecord),
    CompoundTail(FrameName),
}

impl ConstructionRecord {
    pub const fn host_width(self) -> u8 {
        match self {
            ConstructionRecord::Fixed(MergeRecord::CopulaEru | MergeRecord::Zaru) => 2,
            ConstructionRecord::CompoundTail(_) => 1,
            ConstructionRecord::Fixed(MergeRecord::ShapedYouNi | MergeRecord::YamuWoEru) => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct Absorption {
    pub consumed: OpId,
    pub replacement: OpId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct ConstructionMerge {
    pub segments: u8,
    pub record: Option<ConstructionRecord>,
    pub absorbs: Option<Absorption>,
}

impl ConstructionMerge {
    pub const KEEP_SEGMENTS: u8 = 0;

    pub const fn keeps(&self) -> bool {
        self.segments == Self::KEEP_SEGMENTS
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum CaseResult {
    Role { role: CaseRole, realize: Option<VerbRealize> },
    NoChange,
}

named_enum! {
    JosaChain {
        First, Second, Alone
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct FunctionJosa<'a> {
    pub with_coda: &'a str,
    pub without_coda: &'a str,
    pub chain: JosaChain,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct QuoteJosa<'a> {
    pub with_coda: &'a str,
    pub without_coda: &'a str,
    pub open_with_coda: &'a str,
    pub open_without_coda: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum QuoteForm<'a> {
    Josa(&'a QuoteJosa<'a>),
    Attached { with_coda: &'a str, without_coda: &'a str },
    Word(&'a str),
    Marker,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct FixedTail<'a> {
    pub join: TailJoin,
    pub text: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct FixedPhrase<'a> {
    pub emit: PhraseEmit,
    pub text: &'a str,
    pub rule: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct NominalWord<'a> {
    pub emit: NominalEmit,
    pub text: &'a str,
    pub rule: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct KotoWord<'a> {
    pub text: &'a str,
    pub rule: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct PoliteTail<'a> {
    pub text: &'a str,
    pub flags: PoliteFlags,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ParticleSense<'a> {
    Kind(ParticleSenseKind),
    Text(&'a str),
    Enumerate { with_coda: &'a str, without_coda: &'a str },
    DativeOfBase,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum DeSense<'a> {
    Found(ParticleSense<'a>),
    Reject,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum CauseSense {
    Found(CauseKind, CausePoliteness),
    Reject,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct NoChainForms<'a> {
    pub korean: &'a str,
    pub copula: &'a str,
    pub ask: NoChainAsk,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct CompoundSuffixIR<'a> {
    pub shapes: &'a [CparticleShape],
    pub lead: CparticleLead,
    pub text: &'a str,
    pub passive_text: Option<&'a str>,
    pub focus: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct CompoundParticleIR<'a> {
    pub kind: Option<CparticleKind>,
    pub forms: &'a [CparticleForm],
    pub flags: &'a [CparticleFlag],
    pub suffixes: &'a [CompoundSuffixIR<'a>],
}

impl<'a> CompoundParticleIR<'a> {
    pub fn suffix(&self, shape: CparticleShape) -> Option<&'a CompoundSuffixIR<'a>> {
        self.suffixes.iter().find(|suffix| suffix.shapes.contains(&shape))
    }

    pub fn has_form(&self, form: CparticleForm) -> bool {
        self.forms.contains(&form)
    }

    pub fn has_flag(&self, flag: CparticleFlag) -> bool {
        self.flags.contains(&flag)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ResultIR<'a> {
    BaseRole(BaseRole),
    FromSense(FromSense),
    DeKind(DeKind),
    DeDefault(DeDefault),
    DeFinish(DeFinish),
    GenitivePair(GenitivePair),
    GenitiveDrop(GenitiveDrop),
    CompoundGate(CompoundGate),
    CaseResult(CaseResult),
    FunctionJosa(FunctionJosa<'a>),
    PredicateRole(PredicateRole),
    QuoteForm(QuoteForm<'a>),
    CoverForm(CoverForm<'a>),
    OrphanOutcome(OrphanOutcome<'a>),
    DetachedTail(&'a DetachedTail<'a>),
    FixedTail(FixedTail<'a>),
    FixedPhrase(FixedPhrase<'a>),
    NominalWord(NominalWord<'a>),
    FollowFrame(FollowFrame<'a>),
    NounHead(NounHead<'a>),
    LoanGloss(LoanGloss<'a>),
    SinoSuffix(SinoSuffix<'a>),
    LoanRule(LoanRule<'a>),
    Collocation(CollocationEntry<'a>),
    CompoundWord(CompoundWord<'a>),
    ClassShift(ClassShift<'a>),
    ParticleMood(ParticleMood),
    ParticleSense(ParticleSense<'a>),
    DeSense(DeSense<'a>),
    TailEnding(TailEnding),
    ScopeJoin(ScopeJoin),
    Ops(&'a [OpId]),
    Realization(Realization<'a>),
    FallbackTail(FallbackTail),
    TailRealization(TailRealization<'a>),
    ChainTail(ChainTail<'a>),
    ConstructionFrame(ConstructionFrame<'a>),
    ConstructionMerge(ConstructionMerge),
    KotoHead(KotoHead),
    KotoOutcome(KotoOutcome),
    KotoWord(KotoWord<'a>),
    PoliteTail(PoliteTail<'a>),
    TameRole(TameRole),
    Truth(Truth),
    CauseSense(CauseSense),
    DeMoHeadKind(DeMoHeadKind),
    NoChainForms(NoChainForms<'a>),
    PoliteCloseForm(PoliteCloseForm),
    Connective(Connective),
    HostForm(HostForm),
    ResultCausation(ResultCausation),
    Particle(SchemaParticle),
    PoliteTense(Politeness, Tense),
    CompoundParticle(&'a CompoundParticleIR<'a>),
}

impl ResultIR<'_> {
    pub fn section(&self) -> Option<u8> {
        match self {
            ResultIR::ChainTail(found) => Some(found.section()),
            _ => None,
        }
    }
}

pub trait ResultKind {
    type Payload: Copy + 'static;

    fn payload(result: &ResultIR<'static>) -> Option<Self::Payload>;
}

macro_rules! declare_result_kind {
    ($variant:ident, $payload:ty) => {
        pub enum $variant {}

        impl ResultKind for $variant {
            type Payload = $payload;

            fn payload(result: &ResultIR<'static>) -> Option<$payload> {
                match result {
                    ResultIR::$variant(found) => Some(*found),
                    _ => None,
                }
            }
        }
    };
}

pub mod result_kind {
    use super::{ResultIR, ResultKind};

    declare_result_kind!(BaseRole, super::BaseRole);
    declare_result_kind!(FromSense, super::FromSense);
    declare_result_kind!(DeKind, super::DeKind);
    declare_result_kind!(DeDefault, super::DeDefault);
    declare_result_kind!(DeFinish, super::DeFinish);
    declare_result_kind!(GenitivePair, super::GenitivePair);
    declare_result_kind!(GenitiveDrop, super::GenitiveDrop);
    declare_result_kind!(CompoundGate, super::CompoundGate);
    declare_result_kind!(CaseResult, super::CaseResult);
    declare_result_kind!(FunctionJosa, super::FunctionJosa<'static>);
    declare_result_kind!(PredicateRole, super::PredicateRole);
    declare_result_kind!(QuoteForm, super::QuoteForm<'static>);
    declare_result_kind!(CoverForm, super::CoverForm<'static>);
    declare_result_kind!(OrphanOutcome, super::OrphanOutcome<'static>);
    declare_result_kind!(DetachedTail, &'static super::DetachedTail<'static>);
    declare_result_kind!(FixedTail, super::FixedTail<'static>);
    declare_result_kind!(FixedPhrase, super::FixedPhrase<'static>);
    declare_result_kind!(NominalWord, super::NominalWord<'static>);
    declare_result_kind!(FollowFrame, super::FollowFrame<'static>);
    declare_result_kind!(NounHead, super::NounHead<'static>);
    declare_result_kind!(LoanGloss, super::LoanGloss<'static>);
    declare_result_kind!(SinoSuffix, super::SinoSuffix<'static>);
    declare_result_kind!(LoanRule, super::LoanRule<'static>);
    declare_result_kind!(Collocation, super::CollocationEntry<'static>);
    declare_result_kind!(CompoundWord, super::CompoundWord<'static>);
    declare_result_kind!(ClassShift, super::ClassShift<'static>);
    declare_result_kind!(ParticleMood, super::ParticleMood);
    declare_result_kind!(ParticleSense, super::ParticleSense<'static>);
    declare_result_kind!(DeSense, super::DeSense<'static>);
    declare_result_kind!(TailEnding, super::TailEnding);
    declare_result_kind!(ScopeJoin, super::ScopeJoin);
    declare_result_kind!(Ops, &'static [super::OpId]);
    declare_result_kind!(Realization, super::Realization<'static>);
    declare_result_kind!(FallbackTail, super::FallbackTail);
    declare_result_kind!(TailRealization, super::TailRealization<'static>);
    declare_result_kind!(ChainTail, super::ChainTail<'static>);
    declare_result_kind!(ConstructionFrame, super::ConstructionFrame<'static>);
    declare_result_kind!(ConstructionMerge, super::ConstructionMerge);
    declare_result_kind!(KotoHead, super::KotoHead);
    declare_result_kind!(KotoOutcome, super::KotoOutcome);
    declare_result_kind!(KotoWord, super::KotoWord<'static>);
    declare_result_kind!(PoliteTail, super::PoliteTail<'static>);
    declare_result_kind!(TameRole, super::TameRole);
    declare_result_kind!(Truth, super::Truth);
    declare_result_kind!(CauseSense, super::CauseSense);
    declare_result_kind!(DeMoHeadKind, super::DeMoHeadKind);
    declare_result_kind!(NoChainForms, super::NoChainForms<'static>);
    declare_result_kind!(PoliteCloseForm, super::PoliteCloseForm);
    declare_result_kind!(Connective, super::Connective);
    declare_result_kind!(HostForm, super::HostForm);
    declare_result_kind!(ResultCausation, super::ResultCausation);
    declare_result_kind!(Particle, super::SchemaParticle);
    declare_result_kind!(CompoundParticle, &'static super::CompoundParticleIR<'static>);

    pub enum PoliteTense {}

    impl ResultKind for PoliteTense {
        type Payload = (super::Politeness, super::Tense);

        fn payload(result: &ResultIR<'static>) -> Option<Self::Payload> {
            match result {
                ResultIR::PoliteTense(politeness, tense) => Some((*politeness, *tense)),
                _ => None,
            }
        }
    }
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct RowIR<'a> {
    pub id: &'a str,
    pub origin: Origin<'a>,
    pub group: u32,
    pub cells: &'a [CellIR<'a>],
    pub result: ResultIR<'a>,
}

#[derive(Clone, Copy, Debug, crate::wire::Wire)]
pub struct TableIR<'a> {
    pub id: &'a str,
    pub origin: Origin<'a>,
    pub columns: &'a [ColumnIR<'a>],
    pub result_type: ResultType,
    pub policies: &'a [SelectPolicy<'a>],
    pub caps: TableCaps,
    pub rows: &'a [RowIR<'a>],
}

impl TableIR<'_> {
    pub fn is_fixed_tail(&self) -> bool {
        self.result_type == ResultType::FixedTail
    }
}

pub mod fixed {
    pub use super::*;

    pub type FrameElem = crate::generate_ir::FrameElem<'static>;
    pub type Origin = crate::generate_ir::Origin<'static>;
    pub type PayloadPat = crate::generate_ir::PayloadPat<'static>;
    pub type Pat = crate::rewrite_syntax::token_cond::Pat<'static>;
    pub type ColumnIR = super::ColumnIR<'static>;
    pub type SelectPolicy = super::SelectPolicy<'static>;
    pub type AtomIR = super::AtomIR<'static>;
    pub type TestIR = super::TestIR<'static>;
    pub type CondIR = super::CondIR<'static>;
    pub type StepIR = super::StepIR<'static>;
    pub type PositionIR = super::PositionIR<'static>;
    pub type JoinIR = super::JoinIR<'static>;
    pub type CellIR = super::CellIR<'static>;
    pub type Realization = super::Realization<'static>;
    pub type CoverForm = super::CoverForm<'static>;
    pub type OrphanOutcome = super::OrphanOutcome<'static>;
    pub type TailForms = super::TailForms<'static>;
    pub type DetachedTail = super::DetachedTail<'static>;
    pub type TailRealization = super::TailRealization<'static>;
    pub type ChainFinish = super::ChainFinish<'static>;
    pub type ChainTail = super::ChainTail<'static>;
    pub type ConstructionFrame = super::ConstructionFrame<'static>;
    pub type FrameLayer = super::FrameLayer<'static>;
    pub type FrameOutcome = super::FrameOutcome<'static>;
    pub type CloseEnding = super::CloseEnding<'static>;
    pub type ConstructionMerge = super::ConstructionMerge;
    pub type FunctionJosa = super::FunctionJosa<'static>;
    pub type QuoteJosa = super::QuoteJosa<'static>;
    pub type QuoteForm = super::QuoteForm<'static>;
    pub type FixedTail = super::FixedTail<'static>;
    pub type FixedPhrase = super::FixedPhrase<'static>;
    pub type NominalWord = super::NominalWord<'static>;
    pub type KotoWord = super::KotoWord<'static>;
    pub type PoliteTail = super::PoliteTail<'static>;
    pub type ParticleSense = super::ParticleSense<'static>;
    pub type DeSense = super::DeSense<'static>;
    pub type ResultIR = super::ResultIR<'static>;
    pub type RowIR = super::RowIR<'static>;
    pub type TableIR = super::TableIR<'static>;
    pub type NoChainForms = super::NoChainForms<'static>;
    pub type CompoundSuffixIR = super::CompoundSuffixIR<'static>;
    pub type CompoundParticleIR = super::CompoundParticleIR<'static>;
}
