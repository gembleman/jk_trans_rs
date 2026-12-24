use crate::token::{pos, CopulaForm};
use super::*;

static BAKARI_KARA_STAGES: [(&str, Stage); 20] = [
    ("bakari_cause", bakari_cause),
    ("bakari_ka_bare", bakari_ka_bare),
    ("bakari_ka_mood", bakari_ka_mood),
    ("bakari_ka", bakari_ka),
    ("just_did_da_to", just_did_da_to),
    ("only_but_also_de_nai", only_but_also_de_nai),
    ("only_but_also_tail", only_but_also_tail),
    ("like_to_point", like_to_point),
    ("kara_darou_ni", kara_darou_ni),
    ("kara_darou", kara_darou),
    ("kara_na_no_darou", kara_na_no_darou),
    ("kara_da_tail", kara_da_tail),
    ("reason_then_so", reason_then_so),
    ("cause_de_aru", cause_de_aru),
    ("since_topic", since_topic),
    ("reason_maliya", reason_maliya),
    ("reason_to", reason_to),
    ("cause_koso", cause_koso),
    ("cause_wonder", cause_wonder),
    ("cause_maybe", cause_maybe),
];

tail_stage!(pub fn adnominal_tail_bakari_kara(input, state, rest) {
    run_stages(&BAKARI_KARA_STAGES, input, state, rest)
});

tail_stage!(fn bakari_cause(input, state, rest) {
    if let Some([ni]) = after_bakari(rest)
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && !(state.cursor > 0 && input.tokens[state.cursor - 1].surface.as_ref() == "ん")
        && !(input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && input.next_first().is_some_and(|t| t.has_naru_suru_lemma()))
    {
        return TailStep::claim(2, ir::BAKARI_CAUSE);
    }
    TailStep::Pass
});

tail_stage!(fn bakari_ka_bare(input, state, rest) {
    if state.tense.source() == Tense::Past
        && state.polarity == Polarity::Affirmative
        && let Some([ka]) = after_bakari(rest)
        && ka.is(pos::ADVERBIAL_PARTICLE)
        && ka.surface.as_ref() == "か"
        && input.closes_or_terminal_punct()
    {
        return TailStep::claim(2, ir::BAKARI_KA_FINAL);
    }
    TailStep::Pass
});

tail_stage!(fn bakari_ka_mood(input, state, rest) {
    if state.tense.source() == Tense::Past
        && state.polarity == Polarity::Affirmative
        && let Some(tail) = after_bakari(rest)
        && input.closes_or_terminal_punct()
        && let Some((mood, used)) = final_particle_mood(
            mood_token_before(input.tokens, state.cursor + 1),
            tail,
            MoodSite::Predicate { after_verb_terminal: false },
        )
        && used == tail.len()
        && (mood == FrameEnding::QUESTION || mood == FrameEnding::WONDER)
    {
        return TailStep::claim(1 + used, ir::BAKARI_KA_FINAL);
    }
    TailStep::Pass
});

tail_stage!(fn bakari_ka(_input, _state, rest) {
    if let Some([ka]) = after_bakari(rest)
        && ka.is(pos::ADVERBIAL_PARTICLE)
        && ka.surface.as_ref() == "か"
    {
        return TailStep::claim(2, ir::BAKARI_KA);
    }
    TailStep::Pass
});

tail_stage!(fn just_did_da_to(input, state, rest) {
    if let Some([da, to, tail @ ..]) = after_past_bakari(state, rest)
        && da.is_copula(CopulaForm::Plain)
        && (to.is_quote_particle())
    {
        let is_iu = |t: &Token| t.is(pos::VERB) && t.lemma.as_ref() == "言う" && t.surface.as_ref() == "いう";
        match tail {
            [] if input.ctx.next.quote.licenses_tte_quote() => {
                return TailStep::claim(3, ir::JUST_DID_QUOTE);
            }
            [iu, no, ni]
                if to.is_surface(pos::CASE_PARTICLE, "と")
                    && is_iu(iu)
                    && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                    && ni.is_surface(pos::CASE_PARTICLE, "に") =>
            {
                return TailStep::claim(6, ir::JUST_DID_BACKGROUND_PLAIN);
            }
            [iu] if to.is_surface(pos::CASE_PARTICLE, "と")
                && is_iu(iu)
                && input.ctx.next.head_is_nominal =>
            {
                return TailStep::claim(4, ir::JUST_DID_QUOTE_ADNOMINAL);
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn only_but_also_de_nai(_input, state, rest) {
    if state.tense.source() != Tense::Past
        && let Some([de, nai]) = after_bakari(rest)
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && nai.is_nai_adjective()
    {
        return TailStep::claim(3, ir::ONLY_BUT_ALSO);
    }
    TailStep::Pass
});

tail_stage!(fn only_but_also_tail(_input, state, rest) {
    if state.tense.source() != Tense::Past
        && let Some(tail) = after_bakari(rest)
        && let Some(consumed) = bakari_but_also_tail(tail)
    {
        return TailStep::claim(1 + consumed, ir::ONLY_BUT_ALSO);
    }
    TailStep::Pass
});

tail_stage!(fn like_to_point(input, state, rest) {
    if state.cursor > 0
        && (input.tokens[state.cursor - 1].is_lemma(pos::AUX_VERB, "ず")
            || input.tokens[state.cursor - 1].is_lemma(pos::AUX_VERB, "ぬ"))
        && input.tokens[state.cursor - 1].surface.as_ref() == "ん"
        && let Some([particle]) = after_bakari(rest)
    {
        if particle.is_surface(pos::CASE_PARTICLE, "の")
            && input.ctx.next.head_is_nominal
        {
            let kind = ir::like_to_point(false);
            return TailStep::claim(2, kind);
        }
        if particle.is_surface(pos::CASE_PARTICLE, "に") {
            let kind = ir::like_to_point(true);
            return TailStep::claim(2, kind);
        }
    }
    TailStep::Pass
});

tail_stage!(fn kara_darou_ni(_input, _state, rest) {
    if let [kara, da, ni] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && da.is(pos::AUX_VERB)
        && da.form.is(JaForm::Volitional)
        && da.has_da_or_desu_lemma()
        && ni.is_surface(pos::CASE_PARTICLE, "に")
    {
        return TailStep::claim_polite(3, ir::CAUSE_GUESS_CONTRAST, da.has_desu_lemma());
    }
    TailStep::Pass
});

fn conjectured_reason(mood: FrameEnding) -> FrameEnding {
    ir::cause_mood(mood).with_reason_close(ir::ReasonClose::Conjecture)
}

fn copula_reason(mood: FrameEnding) -> FrameEnding {
    ir::cause_mood(mood).with_reason_close(ir::ReasonClose::Copula)
}

tail_stage!(fn kara_darou(input, _state, rest) {
    if let [kara, da, tail @ ..] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && let Some((used, mood, polite)) = darou_noun_tail(da, tail, DarouSite::of(input))
    {
        let kind = mood.map_or(ir::CAUSE_GUESS, conjectured_reason);
        return TailStep::claim_polite(2 + used, kind, polite);
    }
    TailStep::Pass
});

tail_stage!(fn kara_na_no_darou(input, _state, rest) {
    if let [kara, na, no, da, tail @ ..] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
        && let Some((used, mood, polite)) = darou_noun_tail(da, tail, DarouSite::of(input))
    {
        let kind = mood.map_or(ir::CAUSE_GUESS, conjectured_reason);
        return TailStep::claim_polite(4 + used, kind, polite);
    }
    TailStep::Pass
});

tail_stage!(fn kara_da_tail(input, _state, rest) {
    if let [kara, jan] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && jan.is_lemma(pos::FINAL_PARTICLE, "じゃん")
    {
        return TailStep::claim(2, conjectured_reason(FrameEnding::REMINDER));
    }
    if let [kara, da, tail @ ..] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
    {
        let extra_polite = da.has_desu_lemma();
        let is_yo = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "よ");
        let is_zo = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "ぞ") || t.is_lemma(pos::FINAL_PARTICLE, "ぜ");
        let is_ne = |t: &Token| t.is_final_particle_of(SemClass::NeNaFinalLemma);
        let kind = match tail {
            [] => Some(ir::CAUSE_FINAL.with_reason_close(ir::ReasonClose::Copula)),
            [t] if is_yo(t) || is_zo(t) => Some(copula_reason(FrameEnding::ASSERTIVE)),
            [t] if is_ne(t) => Some(copula_reason(FrameEnding::EXCLAMATIVE)),
            [a, b] if is_yo(a) && is_ne(b) => Some(copula_reason(FrameEnding::CONFIRM)),
            [to] if !extra_polite
                && to.is_enumeration_to()
                && (input.ctx.next.quote.licenses_tte_quote()
                    || input.ctx.next.quote.quote_after_break()
                    || input.ctx.next.is_final()) =>
            {
                Some(ir::CAUSE_QUOTE)
            }
            [t] if extra_polite && t.is_lemma(pos::FINAL_PARTICLE, "か") => {
                Some(ir::cause_mood(FrameEnding::QUESTION))
            }
            [t] if extra_polite && t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") => Some(ir::CAUSE_BUT),
            _ => None,
        };
        if let Some(kind) = kind {
            return TailStep::claim_polite(2 + tail.len(), kind, extra_polite);
        }
    }
    TailStep::Pass
});

tail_stage!(fn reason_then_so(input, _state, rest) {
    if let [kara, da, kara2] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && da.is_copula(CopulaForm::Plain)
        && kara2.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && input.ctx.next.kind().is_some()
    {
        return TailStep::claim(3, ir::REASON_THEN_SO);
    }
    TailStep::Pass
});

tail_stage!(fn cause_de_aru(_input, _state, rest) {
    if let [kara, de, aru] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && de.is_da_aux()
        && de.surface.as_ref() == "で"
        && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && aru.surface.as_ref() == "ある"
    {
        return TailStep::claim(3, ir::CAUSE_FINAL);
    }
    TailStep::Pass
});

tail_stage!(fn since_topic(_input, _state, rest) {
    if let [kara, ni, ha] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && ha.is_lemma(pos::BINDING_PARTICLE, "は")
    {
        return TailStep::claim(3, ir::SINCE_TOPIC);
    }
    TailStep::Pass
});

tail_stage!(fn reason_maliya(input, _state, rest) {
    if let [kara, no] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && no.is(pos::PARTICLE)
        && no.surface.as_ref() == "の"
        && input.closes_or_terminal_punct()
    {
        return TailStep::claim(2, ir::REASON_MALIYA);
    }
    TailStep::Pass
});

tail_stage!(fn reason_to(input, _state, rest) {
    if let [kara, to] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && !input.ctx.next.head_is_nominal
    {
        let kind =
            if input.ctx.next.quote.licenses_tte_quote() { ir::REASON_TO_RAGO } else { ir::REASON_TO_HAGO };
        return TailStep::claim(2, kind);
    }
    TailStep::Pass
});

tail_stage!(fn cause_koso(input, _state, rest) {
    if let [kara, koso] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && koso.is_surface(pos::BINDING_PARTICLE, "こそ")
    {
        let ending = if input.closes_or_bracket() { ir::CAUSE_FINAL } else { ir::CAUSE_KOSO };
        return TailStep::claim(2, ending);
    }
    TailStep::Pass
});

tail_stage!(fn cause_wonder(_input, _state, rest) {
    if let [kara, ka, na] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
        && na.is_lemma(pos::FINAL_PARTICLE, "な")
        && !na.has_wave_dash()
    {
        return TailStep::claim(3, ir::CAUSE_WONDER);
    }
    TailStep::Pass
});

tail_stage!(fn cause_maybe(input, _state, rest) {
    if let [kara, ka] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
        && !input.ctx.next.is_final()
    {
        return TailStep::claim(2, ir::CAUSE_MAYBE);
    }
    TailStep::Pass
});
