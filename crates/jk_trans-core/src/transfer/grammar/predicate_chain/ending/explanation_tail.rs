use crate::transfer::grammar::QuoteFollow;
use super::copula_tail::copula_tail_ending;
use super::*;
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark as is_ka_final_plain;

pub type TailEnding = (FrameEnding, bool, bool);

enum TailStep {
    Pass,
    Done(Option<TailEnding>),
}

pub struct TailQuery<'a> {
    pub quote: QuoteFollow<'a>,
    pub rest: &'a [Token],
    pub first: &'a Token,
    pub next: ClauseSite,
}

type TailStage = fn(&TailQuery<'_>) -> TailStep;

const TAIL_STAGES: &[TailStage] = &[
    try_wonder_nominalized,
    try_quote_ka_toka,
    try_wonder_exclaim,
    try_de_wa_sentence_final,
    try_de_wa_to,
    try_de_are_ba,
    try_de_ne_reason,
    try_de_aru,
    try_polite_not_that,
    try_desu_ka_ja,
    try_fused_aru_mai,
    try_ja_or_de_ha_nai,
    try_conditional_da,
    try_conditional_tara,
    try_deshou_forms,
    try_de_conjunction,
    try_polite_past_ta,
    try_copula_tail,
];

pub fn explanation_tail_ending<'a>(
    rest: &'a [Token],
    next: &ClauseSite,
    quote: &QuoteFollow<'a>,
) -> Option<TailEnding> {
    let query = TailQuery { rest, first: rest.first()?, next: *next, quote: *quote };
    for stage in TAIL_STAGES {
        if let TailStep::Done(ending) = stage(&query) {
            return ending;
        }
    }
    None
}

fn done_plain(ending: FrameEnding) -> TailStep {
    TailStep::Done(Some((ending, false, false)))
}

fn is_ka_na_without_wave(ka: &Token, na: &Token) -> bool {
    ka.is_surface(pos::FINAL_PARTICLE, "か")
        && na.is_lemma(pos::FINAL_PARTICLE, "な")
        && !na.has_wave_dash()
}

fn try_wonder_nominalized(query: &TailQuery<'_>) -> TailStep {
    if let [ka, na, tte] = query.rest
        && is_ka_na_without_wave(ka, na)
        && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
    {
        return done_plain(ir::WONDER_NOMINALIZED);
    }
    TailStep::Pass
}

fn try_quote_ka_toka(query: &TailQuery<'_>) -> TailStep {
    let ka_toka = match query.rest {
        [da, tail @ ..] if da.is_da_or_desu_aux() => tail,
        _ => query.rest,
    };
    if (matches!(ka_toka, [ka, toka] if ka.is_ka_particle()
        && toka.is_lemma(pos::ADVERBIAL_PARTICLE, "とか"))
        || matches!(
            ka_toka,
            [ka, to, ka2]
                if ka.is_ka_particle() && to.is_surface(pos::CASE_PARTICLE, "と")
                    && ka2.is_lemma(pos::ADVERBIAL_PARTICLE, "か")
        ))
        && !ka_toka[0].has_wave_dash()
    {
        return done_plain(ir::QUOTE_KA_TOKA);
    }
    TailStep::Pass
}

fn try_wonder_exclaim(query: &TailQuery<'_>) -> TailStep {
    let exclaim = query.first.is_copula(CopulaForm::Plain)
        && match &query.rest[1..] {
            [na, to] => na.is_na_final_without_wave_mark() && to.is_surface(pos::CASE_PARTICLE, "と"),
            [yo, na, to] => {
                yo.is_surface(pos::FINAL_PARTICLE, "よ")
                    && na.is_na_final_without_wave_mark()
                    && to.is_surface(pos::CASE_PARTICLE, "と")
            }
            _ => false,
        };
    if exclaim { done_plain(ir::WONDER_EXCLAIM) } else { TailStep::Pass }
}

fn try_de_wa_sentence_final(query: &TailQuery<'_>) -> TailStep {
    if query.next.is_final()
        && let [de, wa] = query.rest
        && de.is_de_copula_or_case()
        && wa.is_lemma(pos::BINDING_PARTICLE, "は")
    {
        return TailStep::Done(not_that_tail_ending(
            &[],
            false,
            false,
            query.next.is_final(),
            query.next.is_question_punct(),
        ));
    }
    TailStep::Pass
}

fn try_de_wa_to(query: &TailQuery<'_>) -> TailStep {
    if let [de, wa, to] = query.rest
        && de.is_de_copula_or_case()
        && wa.is_lemma(pos::BINDING_PARTICLE, "は")
        && to.is_surface(pos::CASE_PARTICLE, "と")
    {
        return done_plain(ir::not_that(true, ir::NotThatEnd::QUOTE_WONDER, false));
    }
    TailStep::Pass
}

fn try_de_are_ba(query: &TailQuery<'_>) -> TailStep {
    if let [de, are, ba] = query.rest
        && de.is_de_copula_or_case()
        && are.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && are.surface.as_ref() == "あれ"
        && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
    {
        return done_plain(ir::relation(Rel::CondDeclarative));
    }
    TailStep::Pass
}

fn try_de_ne_reason(query: &TailQuery<'_>) -> TailStep {
    if let [de, ne] = query.rest
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && ne.is_plain_final_particle(SemClass::FinalNeNaSaLemma)
        && query.next.is_final()
    {
        return done_plain(ir::relation(Rel::Reason));
    }
    TailStep::Pass
}

fn try_de_aru(query: &TailQuery<'_>) -> TailStep {
    if let [de, aru] = query.rest
        && de.is_de_copula_or_case()
        && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
    {
        match aru.surface.as_ref() {
            "ある" if query.next.is_final() => return done_plain(ir::NOUN_CLAUSE_DE_ARU),
            "あり" => return done_plain(ir::NOUN_CLAUSE_DE_ARI),
            _ => {}
        }
    }
    TailStep::Pass
}

fn polite_not_that_kind(ari_tail: &[Token]) -> Option<ir::NotThatEnd> {
    match ari_tail {
        [] => Some(ir::NotThatEnd::POLITE),
        [ka] if is_ka_final_plain(ka) => Some(ir::NotThatEnd::POLITE),
        [deshi, ta] | [deshi, ta, _]
            if deshi.is_copula(CopulaForm::PolitePast)
                && ta.is_ta_aux()
                && ari_tail.get(2).is_none_or(|ka| ka.is_lemma(pos::FINAL_PARTICLE, "か")) =>
        {
            Some(ir::NotThatEnd::POLITE_PAST)
        }
        _ if not_that_particles_only(ari_tail) => Some(ir::NotThatEnd::POLITE),
        _ => None,
    }
}

fn try_polite_not_that(query: &TailQuery<'_>) -> TailStep {
    let Some((formal, ari_tail)) = polite_not_that_head(query.rest) else {
        return TailStep::Pass;
    };
    TailStep::Done(
        polite_not_that_kind(ari_tail).map(|kind| (ir::not_that(formal, kind, false), true, false)),
    )
}

fn try_desu_ka_ja(query: &TailQuery<'_>) -> TailStep {
    if let [desu, ka, after @ ..] = query.rest
        && desu.is_desu_aux()
        && is_explanation_desu(desu)
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
        && after.first().is_some_and(|ja| ja.surface.as_ref() == "じゃ")
        && let Some((ending, polite, negate)) = explanation_tail_ending(after, &query.next, &query.quote)
        && let Some(parts) = ir::not_that_parts(ending).filter(|parts| !parts.formal)
    {
        return TailStep::Done(Some((ir::question_not_that(parts.tail), polite, negate)));
    }
    TailStep::Pass
}

fn try_fused_aru_mai(query: &TailQuery<'_>) -> TailStep {
    if query.first.is_fused_copula()
        && let [_, aru, mai, more @ ..] = query.rest
        && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && aru.surface.as_ref() == "ある"
        && mai.is_lemma(pos::AUX_VERB, "まい")
        && finals_or_empty(more)
    {
        return done_plain(ir::not_that(false, ir::NotThatEnd::CASUAL_GUESS, false));
    }
    TailStep::Pass
}

fn ja_or_de_ha_nai<'a>(rest: &'a [Token], first: &Token) -> Option<(bool, bool, &'a [Token])> {
    if first.is_fused_copula() {
        return rest
            .get(1)
            .filter(|t| t.is_nai_adjective())
            .map(|nai| (false, nai.form.is_stem_continuative(), &rest[2..]));
    }
    if first.is_de_copula_or_case() {
        let is_wa = rest.get(1).is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は"));
        if is_wa && let Some(nai) = rest.get(2).filter(|t| t.is_nai_adjective()) {
            return Some((true, nai.form.is_stem_continuative(), &rest[3..]));
        }
    }
    None
}

fn try_ja_or_de_ha_nai(query: &TailQuery<'_>) -> TailStep {
    let Some((formal, nai_renyou, tail)) = ja_or_de_ha_nai(query.rest, query.first) else {
        return TailStep::Pass;
    };
    let nai_past = query
        .rest
        .iter()
        .find(|t| t.is_nai_adjective())
        .is_some_and(|nai| nai.form == CForm::CONTINUATIVE_SOKUONBIN);
    if nai_past {
        return TailStep::Done(
            not_that_past_tail(tail).map(|kind| (ir::not_that(formal, kind, false), false, false)),
        );
    }
    TailStep::Done(not_that_tail_ending(
        tail,
        formal,
        nai_renyou,
        query.next.is_final(),
        query.next.is_question_punct(),
    ))
}

fn is_conditional_tara(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "たら") && token.form.is_plain(JaForm::Conditional)
}

fn try_conditional_da(query: &TailQuery<'_>) -> TailStep {
    match query.rest {
        [na] if na.is_plain_conditional_da() => done_plain(ir::relation(Rel::CondDeclarative)),
        [na, ba] if na.is_plain_conditional_da() && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => {
            done_plain(ir::relation(Rel::CondDeclarative))
        }
        _ => TailStep::Pass,
    }
}

fn try_conditional_tara(query: &TailQuery<'_>) -> TailStep {
    match query.rest {
        [de, tara] if de.is_copula(CopulaForm::PolitePast) && is_conditional_tara(tara) => {
            done_plain(ir::relation(Rel::CondDeclarative))
        }
        [datta, tara]
            if datta.is_da_aux()
                && datta.form == CForm::CONTINUATIVE_SOKUONBIN
                && is_conditional_tara(tara) =>
        {
            done_plain(ir::relation(Rel::CondDeclarative))
        }
        _ => TailStep::Pass,
    }
}

fn try_deshou_forms(query: &TailQuery<'_>) -> TailStep {
    match query.rest {
        [deshou] if deshou.is_desu_volitional() => {
            TailStep::Done(Some((FrameEnding::CONFIRM, !is_short_deshou(deshou), false)))
        }
        [deshou, ka] if deshou.is_desu_volitional() && is_ka_final_plain(ka) => {
            TailStep::Done(Some((FrameEnding::WONDER, true, false)))
        }
        [desu, ta, ke]
            if desu.is_copula(CopulaForm::PolitePast)
                && ta.is_ta_aux()
                && ke.is_lemma(pos::FINAL_PARTICLE, "け")
                && ke.surface.ends_with("っけ") =>
        {
            TailStep::Done(Some((FrameEnding::RECALL, true, false)))
        }
        _ => TailStep::Pass,
    }
}

fn try_de_conjunction(query: &TailQuery<'_>) -> TailStep {
    let rest = query.rest;
    if query.first.is_de_copula_or_case()
        && let Some((conn, head_len)) = conj_tail_head(&rest[1..])
        && (ir::is_relation(conn, Rel::Background) || ir::is_relation(conn, Rel::Concessive))
        && finals_or_empty(&rest[1 + head_len..])
    {
        return done_plain(finalize_connective(conn, &rest[1..], &query.next));
    }
    TailStep::Pass
}

fn try_polite_past_ta(query: &TailQuery<'_>) -> TailStep {
    if let [deshi, ta] = query.rest
        && deshi.is_copula(CopulaForm::PolitePast)
        && ta.is_ta_aux()
        && ta.form.is_plain(JaForm::Terminal)
    {
        return done_plain(ir::NOUN_CLAUSE_DE_ATTA);
    }
    TailStep::Pass
}

fn try_copula_tail(query: &TailQuery<'_>) -> TailStep {
    TailStep::Done(copula_tail_ending(query))
}
