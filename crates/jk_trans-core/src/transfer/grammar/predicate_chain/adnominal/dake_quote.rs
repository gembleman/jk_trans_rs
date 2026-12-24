use super::*;

static DAKE_QUOTE_STAGES: [(&str, Stage); 28] = [
    ("command_only_quote", command_only_quote),
    ("only_with", only_with),
    ("only_quote_da_to", only_quote_da_to),
    ("only_quote_tte", only_quote_tte),
    ("quote_dake", quote_dake),
    ("only_nante", only_nante),
    ("only_darou", only_darou),
    ("only_da_final", only_da_final),
    ("just_did_confirm", just_did_confirm),
    ("just_did_da_kara", just_did_da_kara),
    ("just_did_da_mono", just_did_da_mono),
    ("just_did_adnominal", just_did_adnominal),
    ("just_did_na_no_de", just_did_na_no_de),
    ("just_did_na_no_ni", just_did_na_no_ni),
    ("just_did_da_kedo", just_did_da_kedo),
    ("just_did_na_no_tail", just_did_na_no_tail),
    ("just_did_na_no_deshou", just_did_na_no_deshou),
    ("just_did_past_copula", just_did_past_copula),
    ("just_did_da_final", just_did_da_final),
    ("just_did_past_finals", just_did_past_finals),
    ("just_did_jan", just_did_jan),
    ("just_did_de", just_did_de),
    ("just_did_darou_ga", just_did_darou_ga),
    ("just_did_na_mon_de", just_did_na_mon_de),
    ("just_did_da_shi", just_did_da_shi),
    ("just_did_bare", just_did_bare),
    ("just_did_topic", just_did_topic),
    ("just_did_not_that", just_did_not_that),
];

tail_stage!(pub fn adnominal_tail_dake_quote(input, state, rest) {
    run_stages(&DAKE_QUOTE_STAGES, input, state, rest)
});

tail_stage!(fn command_only_quote(input, state, rest) {
    if let [limit] = rest
        && (limit.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") || limit.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり"))
        && state.nucleus_form(input) == JaForm::Imperative
        && input.ctx.next.quote.licenses_tte_quote()
    {
        return TailStep::claim(1, ir::quote_focus_of(QuoteMood::Imperative, Particle::Only));
    }
    TailStep::Pass
});

tail_stage!(fn only_with(_input, _state, rest) {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is_de_copula_or_case()
    {
        return TailStep::claim(2, ir::ONLY_WITH);
    }
    TailStep::Pass
});

tail_stage!(fn only_quote_da_to(input, _state, rest) {
    if let [a, b, to] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && ((b.is_da_aux() && semantic_class::has_sym(b.surface.sym(), SemClass::DaJaSurface))
            || b.is_surface(pos::CASE_PARTICLE, "じゃ"))
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && input.ctx.next.quote.licenses_tte_quote()
    {
        return TailStep::claim(3, ir::ONLY_QUOTE);
    }
    TailStep::Pass
});

tail_stage!(fn only_quote_tte(input, _state, rest) {
    if let [a, tte] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && is_tte_or_tsuu(tte)
    {
        if input.ctx.next.head_is_nominal {
            return TailStep::claim(2, ir::ONLY_QUOTE_ADNOMINAL);
        }
        if input.ctx.next.quote.licenses_tte_quote() || input.ctx.next.is_comma() || input.ctx.next.is_final() {
            return TailStep::claim(2, ir::ONLY_QUOTE);
        }
    }
    TailStep::Pass
});

tail_stage!(fn quote_dake(input, state, rest) {
    if let [tte, dake, tail @ ..] = rest
        && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && prev_is_quote_form(state, input)
        && state.you_ni_quote.is_none()
    {
        match tail {
            [] => return TailStep::claim(2, ir::QUOTE_DAKE_BARE),
            [da] if da.is(pos::AUX_VERB)
                && da.has_bare_copula_spelling() =>
            {
                return TailStep::claim_polite(
                    3, ir::QUOTE_DAKE_FINAL, da.has_desu_lemma(),
                );
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn only_nante(input, _state, rest) {
    if let [dake, nante_tail @ ..] = rest
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && !input.ctx.next.quote.nante_quote()
        && !input.ctx.next.quote.licenses_tte_quote()
        && nante_tail_kind(nante_tail) == Some(FrameEnding::NANTE)
    {
        return TailStep::claim(rest.len(), ir::ONLY_NANTE);
    }
    TailStep::Pass
});

tail_stage!(fn only_darou(input, _state, rest) {
    if let [a, da, tail @ ..] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && let Some((used, mood, polite)) = darou_noun_tail(da, tail, DarouSite::of(input))
    {
        let kind = mood.map_or(ir::ONLY_GUESS, ir::only_mood);
        return TailStep::claim_polite(2 + used, kind, polite);
    }
    TailStep::Pass
});

tail_stage!(fn only_da_final(_input, _state, rest) {
    if let [a, b, tail @ ..] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is(pos::AUX_VERB)
        && b.has_bare_copula_spelling()
        && (tail.is_empty()
            || (tail.len() == 1
                && tail[0].is_final_particle_of(SemClass::NeYoLemma)))
    {
        let extra_polite = b.has_desu_lemma();
        return TailStep::claim_polite(
            2 + tail.len(), ir::only_mood(FrameEnding::DECLARATIVE), extra_polite,
        );
    }
    TailStep::Pass
});

tail_stage!(fn just_did_confirm(_input, _state, rest) {
    if let Some([deshou]) = after_bakari(rest)
        && deshou.is_desu_volitional()
    {
        return TailStep::claim_polite(2, ir::JUST_DID_CONFIRM, true);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_da_kara(input, state, rest) {
    if let Some([da, kara, light @ ..]) = after_past_bakari(state, rest)
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && finals_or_empty(light)
    {
        return just_did_reason(input, rest, 3 + light.len(), da);
    }
    TailStep::Pass
});

fn just_did_reason(
    input: &ChainInput<'_>,
    rest: &[Token],
    consumed: usize,
    copula: &Token,
) -> TailStep {
    let ending = finalize_at_utterance_end(ir::JUST_DID_REASON, rest, &input.ctx.next);
    TailStep::claim_polite(consumed, ending, copula.has_desu_lemma())
}

tail_stage!(fn just_did_da_mono(input, _state, rest) {
    if let Some([da, mon, tail @ ..]) = after_bakari(rest)
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && mon.is_lemma(pos::FINAL_PARTICLE, "もの")
        && !mon.has_wave_dash()
        && finals_or_empty(tail)
    {
        return just_did_reason(input, rest, 3 + tail.len(), da);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_adnominal(input, state, rest) {
    if let Some([no]) = after_past_bakari(state, rest)
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && (input.ctx.next.head_is_nominal || input.ctx.next.is_comma())
    {
        return TailStep::claim(2, ir::JUST_DID_ADNOMINAL);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_na_no_de(input, state, rest) {
    if let Some([na, no, de, light @ ..]) = after_past_bakari(state, rest)
        && na.is_da_aux()
        && na.form.is_plain(JaForm::Adnominal)
        && no.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
        && (de.is_surface(pos::CASE_PARTICLE, "で")
            || de.is_surface(pos::AUX_VERB, "で") && de.lemma.as_ref() == "だ")
        && !input.after_token.is_some_and(|next| next.is_lemma(pos::BINDING_PARTICLE, "は"))
        && finals_or_empty(light)
    {
        return TailStep::claim(4 + light.len(), ir::JUST_DID_CONNECTIVE);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_na_no_ni(_input, state, rest) {
    if let Some([na, no, ni, light @ ..]) = after_past_bakari(state, rest)
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && finals_or_empty(light)
    {
        return TailStep::claim(4 + light.len(), ir::JUST_DID_BACKGROUND);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_da_kedo(_input, state, rest) {
    if let Some([da, kedo]) = after_past_bakari(state, rest)
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && kedo.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(kedo.surface.sym(), SemClass::KeredoKeredomoGaSurface)
    {
        let extra_polite = da.has_desu_lemma();
        return TailStep::claim_polite(3, ir::JUST_DID_CONCESSIVE, extra_polite);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_na_no_tail(_input, state, rest) {
    if let Some([na, no, tail @ ..]) = after_past_bakari(state, rest)
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && (no.is(pos::NOMINALIZING_PARTICLE) || no.is(pos::FINAL_PARTICLE))
        && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
    {
        let copula = tail.first().filter(|t| {
            t.is(pos::AUX_VERB)
                && t.has_bare_copula_spelling()
        });
        let extra_polite = copula.is_some_and(|t| t.has_desu_lemma());
        let after = &tail[usize::from(copula.is_some())..];
        if copula.is_some()
            && let [kara, light @ ..] = after
            && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
            && finals_or_empty(light)
        {
            return TailStep::claim_polite(3 + tail.len(), ir::JUST_DID_REASON, extra_polite);
        }
        if copula.is_some()
            && let [kedo] = after
            && kedo.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(kedo.surface.sym(), SemClass::KeredoKeredomoGaSurface)
        {
            return TailStep::claim_polite(3 + tail.len(), ir::JUST_DID_CONCESSIVE, extra_polite);
        }
        if finals_or_empty(after) {
            return TailStep::claim_polite(3 + tail.len(), ir::JUST_DID, extra_polite);
        }
    }
    TailStep::Pass
});

tail_stage!(fn just_did_na_no_deshou(_input, _state, rest) {
    if let Some([na, no, deshou]) = after_bakari(rest)
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
        && deshou.is_desu_volitional()
    {
        return TailStep::claim_polite(4, ir::JUST_DID_CONFIRM, true);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_past_copula(_input, state, rest) {
    if let Some([copula, ta, tail @ ..]) = after_past_bakari(state, rest)
        && is_past_copula_pair(copula, ta)
    {
        let polite = copula.has_desu_lemma();
        match tail {
            [kara, light @ ..]
                if kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                    && finals_or_empty(light) =>
            {
                return TailStep::claim_polite(3 + tail.len(), ir::JUST_DID_REASON, polite);
            }
            _ if finals_or_empty(tail) => {
                return TailStep::claim_polite(3 + tail.len(), ir::JUST_DID, polite);
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn just_did_da_final(_input, _state, rest) {
    if let Some([da, tail @ ..]) = after_bakari(rest)
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && finals_or_empty(tail)
    {
        let extra_polite = da.has_desu_lemma();
        return TailStep::claim_polite(2 + tail.len(), ir::JUST_DID, extra_polite);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_past_finals(_input, state, rest) {
    if let Some(light) = after_past_bakari(state, rest)
        && trailing_final_particles_only(light)
    {
        return TailStep::claim(1 + light.len(), ir::JUST_DID);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_jan(_input, state, rest) {
    if let Some([jan, light @ ..]) = after_past_bakari(state, rest)
        && jan.is_lemma(pos::FINAL_PARTICLE, "じゃん")
        && !jan.has_wave_dash()
        && finals_or_empty(light)
    {
        return TailStep::claim(2 + light.len(), ir::JUST_DID_TOLD);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_de(_input, state, rest) {
    if let Some([de, light @ ..]) = after_past_bakari(state, rest)
        && de.is_de_copula_or_case()
        && finals_or_empty(light)
    {
        return TailStep::claim(2 + light.len(), ir::JUST_DID_CONNECTIVE);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_darou_ga(_input, state, rest) {
    if let Some([da, ga, light @ ..]) = after_past_bakari(state, rest)
        && da.is_da_aux()
        && da.surface.as_ref() == "だろう"
        && ga.is(pos::PARTICLE)
        && ga.surface.as_ref() == "が"
        && finals_or_empty(light)
    {
        return TailStep::claim(3 + light.len(), ir::JUST_DID_TOLD);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_na_mon_de(_input, state, rest) {
    if let Some([na, mon, de, light @ ..]) = after_past_bakari(state, rest)
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && mon.is(pos::NOUN)
        && semantic_class::has_sym(mon.surface.sym(), SemClass::NominalMonMonoSurface)
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && finals_or_empty(light)
    {
        return TailStep::claim(4 + light.len(), ir::JUST_DID_BECAUSE);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_da_shi(input, state, rest) {
    if let Some([da, shi, tail @ ..]) = after_past_bakari(state, rest)
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && shi.is_lemma(pos::CONJUNCTIVE_PARTICLE, "し")
        && finals_or_empty(tail)
    {
        return just_did_reason(input, rest, 3 + tail.len(), da);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_bare(input, state, rest) {
    if let Some([]) = after_past_bakari(state, rest)
        && input.closes_or_comma()
    {
        return TailStep::claim(1, ir::JUST_DID_BARE);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_topic(_input, state, rest) {
    if let Some(tail) = after_past_bakari(state, rest)
        && !tail.is_empty()
        && bakari_ja_or_dewa_len(tail) == tail.len()
    {
        return TailStep::claim(rest.len(), ir::JUST_DID_TOPIC);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_not_that(input, state, rest) {
    if let Some(tail) = after_past_bakari(state, rest)
        && let Some(negative) = bakari_not_that_tail(tail, input)
    {
        let ending = if let Some(question) = negative.legacy_question {
            ir::bakari_not_that(ir::BakariNotThat {
                just_did: true,
                polite: negative.polite,
                asks: question,
                ironic: question && input.closes_or_terminal_punct(),
            })
        } else if negative.rhetorical_no {
            ir::bakari_not_that(ir::BakariNotThat { just_did: true, polite: negative.polite, asks: false, ironic: true })
        } else {
            ir::bakari_negative_closing(true, negative.polite, negative.closing)
        };
        return TailStep::claim_polite(
            1 + negative.consumed, ending, negative.polite && negative.closing.trail,
        );
    }
    TailStep::Pass
});

fn is_past_copula_pair(copula: &Token, ta: &Token) -> bool {
    is_ta_aux_plain_terminal(ta)
        && copula.is(pos::AUX_VERB)
        && matches!(
            (copula.lemma.as_ref(), copula.surface.as_ref()),
            ("だ", "だっ") | ("です", "でし")
        )
}
