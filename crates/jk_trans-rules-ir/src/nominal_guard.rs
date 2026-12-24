named_enum!(TokenField { Surface = "surface", Lemma = "lemma" });
named_enum!(TailField {
    Tail0Surface = "tail0_surface",
    Tail0Lemma = "tail0_lemma",
    Tail1Surface = "tail1_surface",
    Tail1Lemma = "tail1_lemma",
    Tail2Surface = "tail2_surface",
    Tail2Lemma = "tail2_lemma",
    LastSurface = "last_surface",
});
named_enum!(ClassField { PrevSurface = "prev_surface", NoSurface = "no_surface" });
named_enum!(CopulaFlag {
    Past = "past",
    NonPast = "non_past",
    Negative = "negative",
    Affirmative = "affirmative",
    Polite = "polite",
    Terminal = "terminal",
    BareCopula = "bare_copula",
    DeWaAruTag = "de_wa_aru_tag",
    FunctionWordContent = "function_word_content",
    PrecededByLocative = "preceded_by_locative",
    SentenceFinal = "sentence_final",
    SentenceFinalOrComma = "sentence_final_or_comma",
});
named_enum!(QuoteFlag {
    Comma = "comma",
    NextFinal = "next_final",
    NextIsHazu = "next_is_hazu",
    NextIsNominal = "next_is_nominal",
    NextIsShireru = "next_is_shireru",
    NanteQuote = "nante_quote",
    NanteQuoteNegThought = "nante_quote_neg_thought",
    LicensesTteQuote = "licenses_tte_quote",
    LicensesNominalCopulaQuote = "licenses_nominal_copula_quote",
    QuoteAfterBreak = "quote_after_break",
    QuestionPunct = "question_punct",
    HeadIsNominal = "head_is_nominal",
    NextIsFormalNominal = "next_is_formal_nominal",
    NextKotoNai = "next_koto_nai",
    NextIsIeba = "next_is_ieba",
    NextIsKimatteru = "next_is_kimatteru",
});
named_enum!(ScanFlag {
    ParticlesOnlyObject = "particles_only_object",
    ParticlesOnlyTopic = "particles_only_topic",
    ParticlesOnlyFrom = "particles_only_from",
    ParticlesLastOrSomething = "particles_last_or_something",
});
named_enum!(CountName {
    TailLen = "tail_len",
    Cursor = "cursor",
    ScanOffset = "scan_offset",
    ParticleCount = "particle_count",
});
named_enum!(Cmp { Eq = "==", Ge = ">=", Le = "<=" });

impl Cmp {
    #[inline]
    pub fn holds(self, actual: usize, expected: usize) -> bool {
        match self {
            Cmp::Eq => actual == expected,
            Cmp::Ge => actual >= expected,
            Cmp::Le => actual <= expected,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Polarity {
    Asserted,
    Negated,
}

impl Polarity {
    #[inline]
    pub fn agrees_with(self, actual: bool) -> bool {
        match self {
            Polarity::Asserted => actual,
            Polarity::Negated => !actual,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Clause<'a, C> {
    In(&'a str, C),
    Flag(&'a str, Polarity),
    Count(&'a str, Cmp, usize),
}

impl<C> Clause<'_, C> {
    pub fn name(&self) -> &str {
        match self {
            Clause::In(name, _) | Clause::Flag(name, _) | Clause::Count(name, ..) => name,
        }
    }

    pub fn is_known_name(&self) -> bool {
        match self {
            Clause::In(name, _) => {
                TokenField::from_name(name).is_some()
                    || TailField::from_name(name).is_some()
                    || ClassField::from_name(name).is_some()
            }
            Clause::Flag(name, _) => {
                CopulaFlag::from_name(name).is_some()
                    || QuoteFlag::from_name(name).is_some()
                    || ScanFlag::from_name(name).is_some()
            }
            Clause::Count(name, ..) => CountName::from_name(name).is_some(),
        }
    }
}

pub type ClassSource<'a, C> = &'a dyn Fn(C) -> String;

pub trait GuardAtom<C: Copy>: Copy {
    fn from_clause(clause: Clause<'_, C>) -> Option<Self>;
    fn rust_source(self, class: ClassSource<'_, C>) -> String;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScanAtom<C> {
    Token(TokenField, C),
    Tail(TailField, C),
    TailLen(Cmp, usize),
    Quote(QuoteFlag, Polarity),
    PrevSurface(C),
    Flag(ScanFlag, Polarity),
    Offset(Cmp, usize),
    ParticleCount(Cmp, usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ParticleAtom<C> {
    Token(TokenField, C),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CopulaAtom<C> {
    Tail(TailField, C),
    TailLen(Cmp, usize),
    Flag(CopulaFlag, Polarity),
    Cursor(Cmp, usize),
    Quote(QuoteFlag, Polarity),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExplanationAtom<C> {
    Copula(CopulaAtom<C>),
    NoSurface(C),
}

fn token_in<A, C>(name: &str, class: C, make: impl Fn(TokenField, C) -> A) -> Option<A> {
    TokenField::from_name(name).map(|field| make(field, class))
}

fn tail_in<A, C>(name: &str, class: C, make: impl Fn(TailField, C) -> A) -> Option<A> {
    TailField::from_name(name).map(|field| make(field, class))
}

fn class_field(name: &str) -> Option<ClassField> {
    ClassField::from_name(name)
}

fn quote_flag<A>(name: &str, polarity: Polarity, make: impl Fn(QuoteFlag, Polarity) -> A) -> Option<A> {
    QuoteFlag::from_name(name).map(|flag| make(flag, polarity))
}

impl<C: Copy> GuardAtom<C> for ScanAtom<C> {
    fn from_clause(clause: Clause<'_, C>) -> Option<Self> {
        match clause {
            Clause::In(name, class) => token_in(name, class, ScanAtom::Token)
                .or_else(|| tail_in(name, class, ScanAtom::Tail))
                .or_else(|| (class_field(name) == Some(ClassField::PrevSurface)).then_some(ScanAtom::PrevSurface(class))),
            Clause::Flag(name, polarity) => ScanFlag::from_name(name)
                .map(|flag| ScanAtom::Flag(flag, polarity))
                .or_else(|| quote_flag(name, polarity, ScanAtom::Quote)),
            Clause::Count(name, cmp, value) => match CountName::from_name(name)? {
                CountName::TailLen => Some(ScanAtom::TailLen(cmp, value)),
                CountName::ScanOffset => Some(ScanAtom::Offset(cmp, value)),
                CountName::ParticleCount => Some(ScanAtom::ParticleCount(cmp, value)),
                CountName::Cursor => None,
            },
        }
    }

    fn rust_source(self, class: ClassSource<'_, C>) -> String {
        match self {
            ScanAtom::Token(field, name) => format!("ScanAtom::Token(TokenField::{field:?}, {})", class(name)),
            ScanAtom::Tail(field, name) => format!("ScanAtom::Tail(TailField::{field:?}, {})", class(name)),
            ScanAtom::TailLen(cmp, value) => format!("ScanAtom::TailLen(Cmp::{cmp:?}, {value})"),
            ScanAtom::Quote(flag, polarity) => format!("ScanAtom::Quote(QuoteFlag::{flag:?}, Polarity::{polarity:?})"),
            ScanAtom::PrevSurface(name) => format!("ScanAtom::PrevSurface({})", class(name)),
            ScanAtom::Flag(flag, polarity) => format!("ScanAtom::Flag(ScanFlag::{flag:?}, Polarity::{polarity:?})"),
            ScanAtom::Offset(cmp, value) => format!("ScanAtom::Offset(Cmp::{cmp:?}, {value})"),
            ScanAtom::ParticleCount(cmp, value) => format!("ScanAtom::ParticleCount(Cmp::{cmp:?}, {value})"),
        }
    }
}

impl<C: Copy> GuardAtom<C> for ParticleAtom<C> {
    fn from_clause(clause: Clause<'_, C>) -> Option<Self> {
        match clause {
            Clause::In(name, class) => token_in(name, class, ParticleAtom::Token),
            Clause::Flag(..) | Clause::Count(..) => None,
        }
    }

    fn rust_source(self, class: ClassSource<'_, C>) -> String {
        let ParticleAtom::Token(field, name) = self;
        format!("ParticleAtom::Token(TokenField::{field:?}, {})", class(name))
    }
}

impl<C: Copy> GuardAtom<C> for CopulaAtom<C> {
    fn from_clause(clause: Clause<'_, C>) -> Option<Self> {
        match clause {
            Clause::In(name, class) => tail_in(name, class, CopulaAtom::Tail),
            Clause::Flag(name, polarity) => CopulaFlag::from_name(name)
                .map(|flag| CopulaAtom::Flag(flag, polarity))
                .or_else(|| quote_flag(name, polarity, CopulaAtom::Quote)),
            Clause::Count(name, cmp, value) => match CountName::from_name(name)? {
                CountName::TailLen => Some(CopulaAtom::TailLen(cmp, value)),
                CountName::Cursor => Some(CopulaAtom::Cursor(cmp, value)),
                CountName::ScanOffset | CountName::ParticleCount => None,
            },
        }
    }

    fn rust_source(self, class: ClassSource<'_, C>) -> String {
        match self {
            CopulaAtom::Tail(field, name) => format!("CopulaAtom::Tail(TailField::{field:?}, {})", class(name)),
            CopulaAtom::TailLen(cmp, value) => format!("CopulaAtom::TailLen(Cmp::{cmp:?}, {value})"),
            CopulaAtom::Flag(flag, polarity) => format!("CopulaAtom::Flag(CopulaFlag::{flag:?}, Polarity::{polarity:?})"),
            CopulaAtom::Cursor(cmp, value) => format!("CopulaAtom::Cursor(Cmp::{cmp:?}, {value})"),
            CopulaAtom::Quote(flag, polarity) => format!("CopulaAtom::Quote(QuoteFlag::{flag:?}, Polarity::{polarity:?})"),
        }
    }
}

impl<C: Copy> GuardAtom<C> for ExplanationAtom<C> {
    fn from_clause(clause: Clause<'_, C>) -> Option<Self> {
        if let Clause::In(name, class) = clause
            && class_field(name) == Some(ClassField::NoSurface)
        {
            return Some(ExplanationAtom::NoSurface(class));
        }
        CopulaAtom::from_clause(clause).map(ExplanationAtom::Copula)
    }

    fn rust_source(self, class: ClassSource<'_, C>) -> String {
        match self {
            ExplanationAtom::Copula(atom) => format!("ExplanationAtom::Copula({})", atom.rust_source(class)),
            ExplanationAtom::NoSurface(name) => format!("ExplanationAtom::NoSurface({})", class(name)),
        }
    }
}

pub trait GuardContext {
    type Atom<C: Copy + 'static>: Copy + 'static;
    const NAME: &'static str;
}

pub struct FunctionScan;
pub struct Particle;
pub struct CopulaTail;
pub struct NegativeArm;
pub struct ExplanationNoArm;

impl GuardContext for FunctionScan {
    type Atom<C: Copy + 'static> = ScanAtom<C>;
    const NAME: &'static str = "FunctionScan";
}

impl GuardContext for Particle {
    type Atom<C: Copy + 'static> = ParticleAtom<C>;
    const NAME: &'static str = "Particle";
}

impl GuardContext for CopulaTail {
    type Atom<C: Copy + 'static> = CopulaAtom<C>;
    const NAME: &'static str = "CopulaTail";
}

impl GuardContext for NegativeArm {
    type Atom<C: Copy + 'static> = CopulaAtom<C>;
    const NAME: &'static str = "NegativeArm";
}

impl GuardContext for ExplanationNoArm {
    type Atom<C: Copy + 'static> = ExplanationAtom<C>;
    const NAME: &'static str = "ExplanationNoArm";
}

pub struct GuardRow<X: GuardContext, C: Copy + 'static> {
    pub label: &'static str,
    pub atoms: &'static [X::Atom<C>],
}
