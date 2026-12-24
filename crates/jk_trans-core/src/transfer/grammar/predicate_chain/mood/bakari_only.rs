use crate::token::{CopulaForm, pos};
use jk_trans_rules_ir::chain_ir::StageFn;
use super::*;

#[derive(Clone, Copy)]
struct BakariProbe<'a> {
    state: &'a ChainState,
    input: &'a ChainInput<'a>,
    tail: &'a [Token],
}

pub fn is_bakari(t: &Token) -> bool {
    t.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり") && !t.has_wave_dash()
}

impl BakariProbe<'_> {
    fn done(&self, inflection: Inflection, op: &'static str) -> Option<Proposal> {
        let notes = vec![Note::new(self.state.cursor, self.input.tokens.len(), op)];
        Some(Proposal::Done(bakari_stem(&self.state.stem), inflection, notes))
    }
}

pub fn bakari_stage(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let tail = bakari_tail_after(&input.tokens[state.cursor..]);
    let probe = BakariProbe { state, input, tail };
    match function {
        StageFn::BakariOnlyTopic => try_topic(&probe),
        StageFn::BakariOnlyNotThat => try_not_that(&probe),
        StageFn::BakariOnlyGuess => try_guess(&probe),
        StageFn::BakariOnlyCondition => try_condition(&probe),
        StageFn::BakariOnlyPast => try_past(&probe),
        StageFn::BakariOnlyPlain => try_plain(&probe),
        _ => None,
    }
}

pub fn bakari_follows_clause_end(state: &ChainState, input: &ChainInput<'_>) -> bool {
    last_token_before(input, state.cursor)
        .is_some_and(|prev| {
            prev.form.function.ends_clause()
                && (prev.is(pos::VERB) || prev.is(pos::AUX_VERB) || prev.is(pos::ADJECTIVE))
                && !prev.is_ta_aux()
        })
}

fn bakari_tail_after(rest: &[Token]) -> &[Token] {
    match rest {
        [te, bakari, tail @ ..] if te.is_te_de() && is_bakari(bakari) => tail,
        [bakari, tail @ ..] => {
            debug_assert!(is_bakari(bakari));
            tail
        }
        [] => rest,
    }
}

fn try_topic(probe: &BakariProbe) -> Option<Proposal> {
    let tail = probe.tail;
    if bakari_ja_or_dewa_len(tail) == tail.len() && !tail.is_empty() {
        let ending = ir::relation_focus(Rel::Sequence, Particle::Topic);
        return probe.done(Inflection::plain(ending, "chain.bakari_only_topic"), "BakariOnlyTopic");
    }
    None
}

fn try_not_that(probe: &BakariProbe) -> Option<Proposal> {
    let negative = bakari_not_that_tail(probe.tail, probe.input)?;
    let ending = if let Some(question) = negative.legacy_question {
        ir::bakari_not_that(ir::BakariNotThat {
            just_did: false,
            polite: negative.polite,
            asks: question,
            ironic: false,
        })
    } else if negative.rhetorical_no {
        FrameEnding::REMINDER
    } else {
        ir::bakari_negative_closing(false, negative.polite, negative.closing)
    };
    let inflection = Inflection::plain(ending, "chain.bakari_only_not_that")
        .with_polite((negative.rhetorical_no || negative.closing.trail) && negative.polite);
    probe.done(inflection, "BakariOnlyNotThat")
}

fn try_guess(probe: &BakariProbe) -> Option<Proposal> {
    let inflection = Inflection::plain(ir::BAKARI_GUESS, "chain.bakari_only_guess");
    probe.done(inflection, "BakariOnlyGuess")
}

fn try_condition(probe: &BakariProbe) -> Option<Proposal> {
    let inflection = Inflection::plain(ir::relation(Rel::Condition), "chain.bakari_only_condition");
    probe.done(inflection, "BakariOnlyCondition")
}

fn past_copula_ending(
    input: &ChainInput<'_>,
    tail: &[Token],
) -> Option<(FrameEnding, bool)> {
    let [d, ta, after @ ..] = tail else {
        return None;
    };
    if !((is_ta_aux_plain_terminal(ta) || (ta.is_ta_aux() && ta.form.is_plain(JaForm::Adnominal)))
        && (d.is_copula(CopulaForm::PlainPast) || d.is_copula(CopulaForm::PolitePast)))
    {
        return None;
    }
    let found = if after.is_empty() {
        if is_ta_aux_plain_terminal(ta) {
            Some((FrameEnding::ASSERTIVE, false))
        } else if ta.is_ta_aux()
            && ta.form.is_plain(JaForm::Adnominal)
            && input.ctx.next.head_is_nominal
            && !input
                .next_first()
                .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::PcPastCopulaEnding))
        {
            Some((FrameEnding::ADNOMINAL, false))
        } else {
            None
        }
    } else {
        kamo_tail_ending(after).or_else(|| bakari_past_copula_tail(after))
    };
    found.map(|(ending, polite)| (ending, polite || d.has_desu_lemma()))
}

fn try_past(probe: &BakariProbe) -> Option<Proposal> {
    let (ending, polite) = past_copula_ending(probe.input, probe.tail)?;
    let inflection = Inflection::plain(ending, "chain.bakari_only_past")
        .with_tense(Tense::Past)
        .with_polite(polite);
    probe.done(inflection, "BakariOnlyPast")
}

fn try_plain(probe: &BakariProbe) -> Option<Proposal> {
    let is_da = |t: &Token| t.is_copula(CopulaForm::Plain);
    let (ending, polite) = match probe.tail {
        [] if probe.input.closes_or_comma() => (FrameEnding::ASSERTIVE, false),
        [no] if no.is_surface(pos::CASE_PARTICLE, "の") && probe.input.ctx.next.head_is_nominal => {
            (FrameEnding::ADNOMINAL, false)
        }
        [de] if de.is_de_copula_or_case() => (ir::relation(Rel::Sequence), false),
        [da] if is_da(da) => (FrameEnding::ASSERTIVE, false),
        [da, light @ ..] if is_da(da) && trailing_final_particles_only(light) => {
            (FrameEnding::ASSERTIVE, false)
        }
        tail => kamo_tail_ending(tail)?,
    };
    probe.done(Inflection::plain(ending, "chain.bakari_only").with_polite(polite), "BakariOnly")
}
