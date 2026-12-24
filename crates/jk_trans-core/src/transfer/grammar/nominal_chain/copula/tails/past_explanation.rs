use super::*;
use super::super::super::guard::copula_past_explanation;
use super::super::super::stages::first_hit;
use super::super::guard::CopulaSite;
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark;

pub fn copula_past_explanation(input: CopulaInput<'_>, state: &mut CopulaState) -> CopulaStep {
    if state.ending.is_some() {
        return Ok(());
    }
    first_hit!(site = &CopulaSite::at_cursor(&input, &*state),
        |member| { member(&input, &mut *state); state.ending.is_some() };
        copula_past_explanation::HAZU_ADNOMINAL => hazu_adnominal,
        copula_past_explanation::NOMINAL_HEAD_ADNOMINAL => nominal_head_adnominal,
        copula_past_explanation::NEGATIVE_ADNOMINAL => negative_adnominal,
        copula_past_explanation::DE_WA_ARU_EXPLANATION => de_wa_aru_explanation,
        copula_past_explanation::EMBEDDED_QUESTION => embedded_question,
        copula_past_explanation::NO_KA_TAIL => no_ka_tail,
        copula_past_explanation::PAST_EXPLANATION => past_explanation,
        copula_past_explanation::PAST_DAROU => past_darou,
        copula_past_explanation::PAST_REMINDER => past_reminder,
    );
    Ok(())
}

fn hazu_adnominal(_input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaState { polarity, tense, .. } = *state;
    if tense == Tense::Past || polarity == Polarity::Negative {
        state.ending = Some(FrameEnding::ADNOMINAL_DAKE);
        state.rule_id = "chain.copula_hazu_adnominal";
        state.tag = CopulaTag::Other;
    }
}

fn nominal_head_adnominal(input: &CopulaInput<'_>, state: &mut CopulaState) {
    if state.ending.is_some() || state.tag != CopulaTag::Other {
        return;
    }
    let quote_next = input.quote_next;
    let tagged_adnominal = input.slice.last().is_some_and(|last| last.form.is_plain(JaForm::Adnominal));
    if !(tagged_adnominal || quote_next.next_is_resemblance_stem()) {
        return;
    }
    if quote_next.next_is_before_head() {
        state.tense = Tense::NonPast;
    }
    let ending = match state.tense {
        Tense::Past if quote_next.next_is_time_head() || quote_next.next_is_presumptive_head() => {
            FrameEnding::ADNOMINAL_DAKE
        }
        Tense::NonPast if quote_next.next_is_before_head() => FrameEnding::NOMINALIZED,
        Tense::NonPast if quote_next.next_is_time_head() => FrameEnding::ADNOMINAL_PROSPECTIVE,
        _ => FrameEnding::ADNOMINAL,
    };
    state.ending = Some(ending);
    state.rule_id = "chain.copula_nominal_head_adnominal";
}

fn negative_adnominal(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, .. } = *input;
    let (ending, rule_id) = if !quote_next.next_is_time_head() {
        (FrameEnding::ADNOMINAL, "chain.copula_neg_adnominal")
    } else if state.tense == Tense::Past {
        (FrameEnding::ADNOMINAL_DAKE, "chain.copula_neg_time_adnominal")
    } else {
        (FrameEnding::ADNOMINAL_PROSPECTIVE, "chain.copula_neg_adnominal_prospective")
    };
    state.ending = Some(ending);
    state.rule_id = rule_id;
    state.tag = CopulaTag::Other;
}

fn de_wa_aru_explanation(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *input;
    let CopulaState { cursor, tense, polite, .. } = *state;
    if let [no, after_no @ ..] = &slice[cursor..]
        && no.is(pos::NOMINALIZING_PARTICLE)
        && let Some((tail_ending, tail_polite)) = explanation_tail_ending(after_no, &quote_next, &quote_next.quote)
        .and_then(|(tail_ending, tail_polite, negate)| {
            (!negate
                && (ir::is_relation(tail_ending, Rel::Background)
                    || ir::is_relation(tail_ending, Rel::Concessive)
                    || ir::is_trail(tail_ending)
                    || matches!(tail_ending, FrameEnding::ASSERTIVE | FrameEnding::QUESTION)))
            .then_some((tail_ending, tail_polite))
        })
        .or_else(|| {
            let plain_tail = match after_no {
                [_] => true,
                [_, last] => last.is_final_particle_of(SemClass::CopulaFinalKaNeLemma),
                _ => false,
            };
            plain_tail
                .then(|| explanation_darou_tail(after_no, tense == Tense::Past, sentence_final, quote_next, head))
                .flatten()
        })
    {
        state.cursor = slice.len();
        state.polite = polite || tail_polite;
        state.ending = Some(tail_ending);
    }
}

fn embedded_question(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    let rest = &slice[state.cursor..];
    let after_no = match rest {
        [no, tail @ ..]
            if no.is_explanatory_no() =>
        {
            tail
        }
        _ => rest,
    };
    if let Some(particle) = copula_embedded_question_particle(after_no, &input.quote_next) {
        state.cursor = slice.len();
        state.ending = Some(ir::embedded_question(false, particle));
        state.rule_id = "chain.copula_embedded_question";
        state.tag = CopulaTag::Other;
    }
}

fn no_ka_tail(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, sentence_final, .. } = *input;
    let cursor = state.cursor;
    if let [no, after_no @ ..] = &slice[cursor..]
        && no.is(pos::NOMINALIZING_PARTICLE)
        && let Some(tail_ending) = copula_no_ka_tail(after_no, true, quote_next, sentence_final)
    {
        state.cursor = slice.len();
        state.ending = Some(tail_ending);
        state.rule_id = "chain.copula_no_ka_tail";
        state.tag = CopulaTag::Other;
    }
}

fn past_explanation_tail(
    run_before: Option<&Token>,
    rest: &[Token],
    input: &CopulaInput<'_>,
) -> Option<(FrameEnding, bool, bool)> {
    let CopulaInput { quote_next, head, sentence_final, .. } = *input;
    match rest {
        [ka, na]
            if ka.is_surface(pos::FINAL_PARTICLE, "か")
                && na.is_lemma(pos::FINAL_PARTICLE, "な")
                && !na.has_wave_dash() =>
        {
            Some((FrameEnding::WONDER, false, false))
        }
        rest @ ([jan] | [jan, _]) if jan.is_lemma(pos::FINAL_PARTICLE, "じゃん") => {
            let site = MoodSite::Copula { bare: false, interrogative_head: false };
            final_particle_mood(run_before, rest, site)
                .filter(|&(_, consumed)| consumed == rest.len())
                .map(|(mood, _)| (mood, false, false))
        }
        rest => explanation_tail_ending(rest, &quote_next, &quote_next.quote)
        .or_else(|| {
            let site = MoodSite::Copula {
                bare: false,
                interrogative_head: is_interrogative_pronoun_head(head),
            };
            final_particle_mood(run_before, rest, site)
                .filter(|&(_, consumed)| consumed == rest.len())
                .map(|(mood, _)| (mood, false, false))
        })
        .or_else(|| {
            explanation_darou_tail(rest, true, sentence_final, quote_next, head)
                .map(|(tail_ending, tail_polite)| (tail_ending, tail_polite, false))
        }),
    }
}

fn past_explanation(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { slice, head, .. } = *input;
    let CopulaState { cursor, polite, .. } = *state;
    if let Some(no) = slice.get(cursor)
        && no.is(pos::NOMINALIZING_PARTICLE)
        && let Some((tail_ending, tail_polite, tail_negate)) =
            past_explanation_tail(mood_token_before(slice, cursor + 1), &slice[cursor + 1..], input)
    {
        state.cursor = slice.len();
        state.polite = polite || tail_polite;
        if tail_negate {
            state.polarity = Polarity::Negative;
        }
        state.ending = Some(mark_bare_noun_if_formal(tail_ending, head));
        state.rule_id = "chain.past_explanation";
        state.tag = CopulaTag::Other;
    }
}

fn past_darou(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let CopulaInput { quote_next, slice, head, sentence_final, .. } = *input;
    let CopulaState { cursor, polite, .. } = *state;
    if let Some(deshou) = slice.get(cursor)
        && deshou.is_copula_volitional()
        && let Some(found) = nominal_darou_tail(
            DarouPlace::CopulaPast,
            deshou,
            &slice[cursor + 1..],
            polite,
            sentence_final,
            quote_next,
            head,
        )
    {
        state.cursor = cursor + 1 + found.consumed;
        state.polite = found.polite;
        state.ending = Some(found.ending);
    }
}

fn reminder_tail_polite(rest: &[Token]) -> Option<bool> {
    match rest {
        [] => Some(false),
        [ka] if is_ka_final_lemma_without_wave_mark(ka) => Some(false),
        [no] if no.is_lemma(pos::FINAL_PARTICLE, "の") && !no.has_wave_dash() => Some(false),
        [desu] if desu.is_copula(CopulaForm::Polite) => Some(true),
        [desu, ka] if desu.is_desu_aux() && is_ka_final_lemma_without_wave_mark(ka) => Some(true),
        _ => None,
    }
}

fn past_reminder(input: &CopulaInput<'_>, state: &mut CopulaState) {
    let slice = input.slice;
    let cursor = state.cursor;
    if let [ja, nai, rest @ ..] = &slice[cursor..]
        && ja.is_fused_copula()
        && nai.is_nai_adjective()
        && (nai.form.is(JaForm::Terminal) || nai.form.is(JaForm::Adnominal))
        && let Some(tail_polite) = reminder_tail_polite(rest)
    {
        state.cursor = slice.len();
        state.polite = tail_polite;
        state.ending = Some(FrameEnding::REMINDER);
        state.rule_id = "chain.copula_past_reminder";
        state.tag = CopulaTag::Other;
    }
}
