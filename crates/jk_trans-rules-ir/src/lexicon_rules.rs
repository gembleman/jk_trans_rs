use crate::generate_schema::CollocCond;
use crate::key_mode::KeyMode;
use crate::paradigm_class::ParadigmClass;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParadigmRow<'a> {
    pub stem: &'a str,
    pub mode: KeyMode,
    pub class: ParadigmClass,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ParadigmSupplementRow<'a> {
    pub stem: &'a str,
    pub usage: &'a str,
    pub text: &'a str,
}

named_enum! {
    GlossRole {
        RootHa = "root_ha",
        RootDoe = "root_doe",
        RootIss = "root_iss",
        RootEops = "root_eops",
        RootGyesi = "root_gyesi",
        RootCopula = "root_copula",
        RootCopulaNeg = "root_copula_neg",
        Honorific = "honorific",
        Past = "past",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GlossRoleRow<'a> {
    pub form: &'a str,
    pub tag: &'a str,
    pub role: GlossRole,
}

named_enum! {
    CollocationMark {
        Plain, Descriptive, Resultative, Both, PastState, ResultState
    }
}

impl CollocationMark {
    pub fn descriptive(self) -> bool {
        matches!(self, CollocationMark::Descriptive | CollocationMark::Both)
    }

    pub fn resultative(self) -> bool {
        matches!(self, CollocationMark::Resultative | CollocationMark::Both)
    }

    pub fn past_state(self) -> bool {
        self == CollocationMark::PastState
    }

    pub fn result_state(self) -> bool {
        self == CollocationMark::ResultState
    }
}

named_enum! {
    CollocationConj {
        Auto, Regular, Reo, Reu
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct CollocationEntry<'a> {
    pub mark: CollocationMark,
    pub phrase: &'a str,
    pub passive: &'a str,
    pub causative: &'a str,
    pub causative_passive: &'a str,
    pub conj: CollocationConj,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollocCondSet(u8);

impl CollocCondSet {
    pub const NONE: CollocCondSet = CollocCondSet(0);

    pub const fn from_bits(bits: u8) -> CollocCondSet {
        CollocCondSet(bits)
    }

    pub const fn bits(self) -> u8 {
        self.0
    }

    pub fn insert(&mut self, cond: CollocCond) {
        self.0 |= 1 << cond as u8;
    }

    pub const fn holds(self, facts: CollocCondSet) -> bool {
        self.0 == 0 || self.0 & facts.0 != 0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CollocationRow<'a> {
    pub nouns: &'a [&'a str],
    pub particles: &'a [&'a str],
    pub verbs: &'a [&'a str],
    pub cond: CollocCondSet,
    pub entry: CollocationEntry<'a>,
}

named_enum! {
    CompoundKind {
        Adjective, Noun, Verb, Interjection, Shape
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct CompoundWord<'a> {
    pub lemma: &'a str,
    pub reading: &'a str,
    pub kind: CompoundKind,
    pub form: &'a str,
    pub bonus: i64,
    pub goshu: &'a str,
    pub note: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompoundRow<'a> {
    pub head: &'a str,
    pub tail: &'a str,
    pub word: CompoundWord<'a>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum ClassSurfaces<'a> {
    Chars { first: char, last: char, spared: &'a str },
    Listed(&'a [&'a str]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct ClassShift<'a> {
    pub surfaces: ClassSurfaces<'a>,
    pub delta: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ClassCostRow<'a> {
    pub pos_prefix: &'a str,
    pub shift: ClassShift<'a>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LexiconRules<'a> {
    pub paradigm: Vec<ParadigmRow<'a>>,
    pub paradigm_supplements: Vec<ParadigmSupplementRow<'a>>,
    pub gloss_roles: Vec<GlossRoleRow<'a>>,
    pub derived_collocations: Vec<CollocationRow<'a>>,
    pub collocations: Vec<CollocationRow<'a>>,
    pub compounds: Vec<CompoundRow<'a>>,
    pub class_costs: Vec<ClassCostRow<'a>>,
}
