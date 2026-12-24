use std::marker::PhantomData;

use jk_trans_rules_ir::nominal_guard::{self, CopulaAtom, CopulaFlag, ExplanationAtom, GuardContext};

use super::*;
use super::super::guard::{GuardSite, quote_holds, tail_holds};

struct CopulaView<'s, 't> {
    input: &'s CopulaInput<'t>,
    state: &'s CopulaState,
    tail: &'s [Token],
}

impl CopulaView<'_, '_> {
    fn holds(&self, atom: CopulaAtom<SemClass>) -> bool {
        match atom {
            CopulaAtom::Tail(field, class) => tail_holds(self.tail, field, class),
            CopulaAtom::TailLen(cmp, expected) => cmp.holds(self.tail.len(), expected),
            CopulaAtom::Flag(flag, polarity) => polarity.agrees_with(self.flag_holds(flag)),
            CopulaAtom::Cursor(cmp, expected) => cmp.holds(self.state.cursor, expected),
            CopulaAtom::Quote(flag, polarity) => polarity.agrees_with(quote_holds(&self.input.quote_next, flag)),
        }
    }

    fn flag_holds(&self, flag: CopulaFlag) -> bool {
        let (input, state) = (self.input, self.state);
        match flag {
            CopulaFlag::Past => state.tense == Tense::Past,
            CopulaFlag::NonPast => state.tense == Tense::NonPast,
            CopulaFlag::Negative => state.polarity == Polarity::Negative,
            CopulaFlag::Affirmative => state.polarity == Polarity::Affirmative,
            CopulaFlag::Polite => state.polite,
            CopulaFlag::Terminal => state.tag == CopulaTag::Terminal,
            CopulaFlag::BareCopula => state.bare_copula,
            CopulaFlag::DeWaAruTag => matches!(state.tag, CopulaTag::DeWaAru | CopulaTag::DeWaAruShaped),
            CopulaFlag::FunctionWordContent => input.is_function_word_content,
            CopulaFlag::PrecededByLocative => input.preceded_by_locative,
            CopulaFlag::SentenceFinal => input.sentence_final,
            CopulaFlag::SentenceFinalOrComma => input.sentence_final || input.quote_next.is_comma(),
        }
    }
}

pub(super) struct CopulaSite<'s, 't, X> {
    view: CopulaView<'s, 't>,
    context: PhantomData<X>,
}

impl<'s, 't> CopulaSite<'s, 't, nominal_guard::CopulaTail> {
    pub(super) fn at_cursor(input: &'s CopulaInput<'t>, state: &'s CopulaState) -> Self {
        let tail = input.slice.get(state.cursor..).unwrap_or(&[]);
        CopulaSite { view: CopulaView { input, state, tail }, context: PhantomData }
    }
}

impl<'s, 't> CopulaSite<'s, 't, nominal_guard::NegativeArm> {
    pub(super) fn negative_arm(input: &'s CopulaInput<'t>, state: &'s CopulaState, tail: &'s [Token]) -> Self {
        CopulaSite { view: CopulaView { input, state, tail }, context: PhantomData }
    }
}

impl<X: GuardContext<Atom<SemClass> = CopulaAtom<SemClass>>> GuardSite for CopulaSite<'_, '_, X> {
    type Context = X;

    fn holds(&self, atom: CopulaAtom<SemClass>) -> bool {
        self.view.holds(atom)
    }
}

pub(super) struct ExplanationSite<'s, 't> {
    view: CopulaView<'s, 't>,
    no_surface: &'s str,
}

impl<'s, 't> ExplanationSite<'s, 't> {
    pub(super) fn new(
        input: &'s CopulaInput<'t>,
        state: &'s CopulaState,
        rest: &'s [Token],
        no_surface: &'s str,
    ) -> Self {
        ExplanationSite { view: CopulaView { input, state, tail: rest }, no_surface }
    }
}

impl GuardSite for ExplanationSite<'_, '_> {
    type Context = nominal_guard::ExplanationNoArm;

    fn holds(&self, atom: ExplanationAtom<SemClass>) -> bool {
        match atom {
            ExplanationAtom::Copula(atom) => self.view.holds(atom),
            ExplanationAtom::NoSurface(class) => semantic_class::has(self.no_surface, class),
        }
    }
}
