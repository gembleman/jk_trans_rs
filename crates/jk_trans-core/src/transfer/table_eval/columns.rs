use super::{Boundary, FactInput, Gaps, HeadAt, Marks};
use crate::symbols::SymbolId;
use crate::token::Token;
use crate::transfer::ir::Frame;
use crate::transfer::token_origins::Origins;
use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum, SentenceCue};
use jk_trans_rules_ir::table_ref::{Shape, TwoPhaseShape};
use std::marker::PhantomData;

pub(in crate::transfer::table_eval) use super::ColumnInput;

pub type TokenIn<'a> = Option<&'a Token>;
pub type TextIn<'a> = &'a str;
pub type FramesIn<'a> = &'a [Frame];

pub(in crate::transfer::table_eval) trait ColumnIn {
    fn input(&self) -> ColumnInput<'_>;
}

#[derive(Clone, Copy)]
pub struct FactsIn<'a, E: SchemaEnum> {
    pub lemma: Option<&'a str>,
    pub head: Option<&'a HeadAt<'a>>,
    pub fact: &'a dyn Fn(E) -> bool,
    pub class: &'a dyn Fn(&str) -> bool,
}

#[derive(Clone, Copy)]
pub struct LexemeIn<'a> {
    pub lemma: Option<&'a str>,
    pub class: &'a dyn Fn(&str) -> bool,
}

pub trait TokenRun {
    fn tokens(&self) -> &[Token];
    fn gaps(&self) -> Gaps<'_>;
}

pub struct TokensIn<'a> {
    pub tokens: &'a [Token],
}

impl<'a> TokensIn<'a> {
    pub fn of(tokens: &'a [Token]) -> TokensIn<'a> {
        TokensIn { tokens }
    }
}

impl TokenRun for TokensIn<'_> {
    fn tokens(&self) -> &[Token] {
        self.tokens
    }

    fn gaps(&self) -> Gaps<'_> {
        Gaps::Unknown
    }
}

impl ColumnIn for TokensIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Tokens { tokens: self.tokens(), gaps: self.gaps(), marks: Marks::Unknown }
    }
}

pub struct TokensWithGapsIn<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub base: usize,
}

impl<'a> TokensWithGapsIn<'a> {
    pub fn of(tokens: &'a [Token], origins: Origins<'a>, base: usize) -> TokensWithGapsIn<'a> {
        TokensWithGapsIn { tokens, origins, base }
    }
}

impl TokenRun for TokensWithGapsIn<'_> {
    fn tokens(&self) -> &[Token] {
        self.tokens
    }

    fn gaps(&self) -> Gaps<'_> {
        Gaps::Known { origins: self.origins, base: self.base }
    }
}

impl ColumnIn for TokensWithGapsIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Tokens { tokens: self.tokens(), gaps: self.gaps(), marks: Marks::Unknown }
    }
}

pub struct Marked<'a, T: TokenRun> {
    pub tokens: T,
    pub boundary: &'a dyn Fn(usize) -> Boundary,
    pub cue: &'a dyn Fn(usize, SentenceCue) -> bool,
}

impl<T: TokenRun> ColumnIn for Marked<'_, T> {
    fn input(&self) -> ColumnInput<'_> {
        let marks = Marks::Known { boundary: self.boundary, cue: self.cue };
        ColumnInput::Tokens { tokens: self.tokens.tokens(), gaps: self.tokens.gaps(), marks }
    }
}

pub struct ChainIn<'a>(pub &'a [Token]);

impl ColumnIn for ChainIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Chain(self.0)
    }
}

pub struct RunIn<'a> {
    pub tokens: &'a [Token],
    pub symbols: &'a [SymbolId],
}

impl ColumnIn for RunIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::SurfaceRun { tokens: self.tokens, symbols: self.symbols }
    }
}

pub(in crate::transfer::table_eval) trait EnumTest {
    fn fits(&self, value: EnumValue) -> bool;
}

struct NoFact;

impl EnumTest for NoFact {
    fn fits(&self, _: EnumValue) -> bool {
        false
    }
}

pub(in crate::transfer::table_eval) trait EnumRank {
    fn rank(&self, value: EnumValue) -> Option<usize>;
    fn absent_rank(&self) -> usize;
}

pub(in crate::transfer::table_eval) trait AfterEnum {
    fn value_after(&self, consumed: usize) -> EnumValue;
}

impl<E: SchemaEnum> EnumTest for &dyn Fn(E) -> bool {
    fn fits(&self, value: EnumValue) -> bool {
        value.get::<E>().is_some_and(self)
    }
}

impl<E: SchemaEnum> EnumRank for &[E] {
    fn rank(&self, value: EnumValue) -> Option<usize> {
        let value = value.get::<E>()?;
        self.iter().position(|candidate| *candidate == value)
    }

    fn absent_rank(&self) -> usize {
        self.len()
    }
}

pub enum EnumIn<'a, E: SchemaEnum> {
    Value(E),
    Fits(&'a dyn Fn(E) -> bool),
    Order(&'a [E]),
}

impl<E: SchemaEnum> ColumnIn for EnumIn<'_, E> {
    fn input(&self) -> ColumnInput<'_> {
        match self {
            EnumIn::Value(value) => ColumnInput::Enum(EnumValue::of(*value)),
            EnumIn::Fits(fits) => ColumnInput::EnumFits(fits),
            EnumIn::Order(order) => ColumnInput::EnumOrder(order),
        }
    }
}

pub struct EnumAfterIn<'a, E: SchemaEnum>(pub &'a dyn Fn(usize) -> E);

impl<E: SchemaEnum> AfterEnum for EnumAfterIn<'_, E> {
    fn value_after(&self, consumed: usize) -> EnumValue {
        EnumValue::of((self.0)(consumed))
    }
}

impl<E: SchemaEnum> ColumnIn for EnumAfterIn<'_, E> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::EnumAfter(self)
    }
}

impl ColumnIn for TokenIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Token(*self)
    }
}

impl ColumnIn for TextIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Text(self)
    }
}

impl ColumnIn for FramesIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        ColumnInput::Frames(self)
    }
}

impl<E: SchemaEnum> ColumnIn for FactsIn<'_, E> {
    fn input(&self) -> ColumnInput<'_> {
        let (lemma, head, class) = (self.lemma, self.head, self.class);
        ColumnInput::Facts(FactInput { lemma, head, fact: &self.fact, class })
    }
}

impl ColumnIn for LexemeIn<'_> {
    fn input(&self) -> ColumnInput<'_> {
        let (lemma, class) = (self.lemma, self.class);
        ColumnInput::Facts(FactInput { lemma, head: None, fact: &NoFact, class })
    }
}

pub trait ShapeInputs {
    fn with_columns<'s, R>(&'s self, read: impl FnOnce(&Columns<'s, '_>) -> R) -> R;
}

pub trait TwoPhaseInputs: TwoPhaseShape {
    fn with_choose<'s, R>(
        choose: &'s Self::Choose<'_>,
        read: impl FnOnce(&Columns<'s, '_>) -> R,
    ) -> R;

    fn with_both<'s, R>(
        choose: &'s Self::Choose<'_>,
        require: &'s Self::Require<'_>,
        read: impl FnOnce(&Columns<'s, '_>) -> R,
    ) -> R;
}

pub struct PhasedIn<'a, S: TwoPhaseShape> {
    pub choose: S::Choose<'a>,
    pub require: S::Require<'a>,
}

impl<'a, S: TwoPhaseInputs> ShapeInputs for PhasedIn<'a, S> {
    fn with_columns<'s, R>(&'s self, read: impl FnOnce(&Columns<'s, '_>) -> R) -> R {
        S::with_both(&self.choose, &self.require, read)
    }
}

pub struct Columns<'a, 'b> {
    inputs: &'b [ColumnInput<'a>],
}

impl<'a, 'b> Columns<'a, 'b> {
    pub(in crate::transfer::table_eval) fn new(inputs: &'b [ColumnInput<'a>]) -> Columns<'a, 'b> {
        Columns { inputs }
    }

    pub(in crate::transfer::table_eval) fn inputs(&self) -> &[ColumnInput<'a>] {
        self.inputs
    }
}

pub struct ProbeColumns<'p, S: Shape, const N: usize> {
    inputs: [ColumnInput<'p>; N],
    requested: [usize; N],
    count: usize,
    shape: PhantomData<fn() -> S>,
}

impl<'p, S: Shape, const N: usize> ProbeColumns<'p, S, N> {
    pub(in crate::transfer::table_eval) fn of(
        columns: [Option<ColumnInput<'p>>; N],
    ) -> ProbeColumns<'p, S, N> {
        let mut requested = [0; N];
        let mut count = 0;
        let mut index = 0;
        let inputs = columns.map(|column| {
            if column.is_some() {
                requested[count] = index;
                count += 1;
            }
            index += 1;
            column.unwrap_or(ColumnInput::Derived)
        });
        ProbeColumns { inputs, requested, count, shape: PhantomData }
    }

    pub(in crate::transfer::table_eval) fn inputs(&self) -> &[ColumnInput<'p>] {
        &self.inputs
    }

    pub(in crate::transfer::table_eval) fn requested(&self) -> &[usize] {
        &self.requested[..self.count]
    }
}

pub trait ShapeProbe<S: Shape, const N: usize> {
    fn prepare<'p>(&'p self) -> ProbeColumns<'p, S, N>;
}
