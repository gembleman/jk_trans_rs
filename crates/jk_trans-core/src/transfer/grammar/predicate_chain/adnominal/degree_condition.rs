use super::*;

static DEGREE_CONDITION_STAGES: [(&str, Stage); 12] = [
    ("until_limit", until_limit),
    ("past_until_no", past_until_no),
    ("hodo_negated_comparison", hodo_negated_comparison),
    ("hodo", adnominal_tail_hodo),
    ("hodo_alone", hodo_alone),
    ("hodo_no", hodo_no),
    ("good_would_have", good_would_have),
    ("degree_demo_condition", degree_demo_condition),
    ("condition", condition),
    ("tara_na_to", tara_na_to),
    ("tara_to", tara_to),
    ("hodo_ni", hodo_ni),
];

tail_stage!(pub fn adnominal_tail_degree_condition(input, state, rest) {
    run_stages(&DEGREE_CONDITION_STAGES, input, state, rest)
});

fn is_na_final(t: &Token) -> bool {
    t.is(pos::FINAL_PARTICLE) && t.lemma.as_ref() == "な"
}

fn until_limit(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if state.tense.source() != Tense::Past
        && let [until, tail @ ..] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
    {
        let time_limit = matches!(tail, [na] if is_na_final(na))
            || (input.content.last().is_some_and(|head| semantic_class::has_sym(head.lemma.untagged_sym(), SemClass::PcUntilTimeVerb))
                && !input.ctx.before.condition_cue());
        let kind = if time_limit { ir::UNTIL_FINAL } else { ir::only_mood(FrameEnding::DECLARATIVE) };
        match tail {
            [da, more @ ..]
                if da.is(pos::AUX_VERB)
                    && semantic_class::has_sym(da.surface.sym(), SemClass::DaDesuSurface)
                    && finals_or_empty(more) =>
            {
                return TailStep::claim_polite(rest.len(), kind, da.has_desu_lemma());
            }
            [_, ..] if trailing_final_particles_only(tail) && !tail[0].is_surface(pos::FINAL_PARTICLE, "ぞ") => {
                return TailStep::claim(rest.len(), kind);
            }
            _ => {}
        }
    }
    TailStep::Pass
}

fn past_until_no(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if state.tense.source() == Tense::Past
        && let [until, no] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && input.ctx.next.next_is_nominal()
        && input
            .next_first()
            .is_some_and(|head| semantic_class::has_exact_lemma(head, SemClass::KotoHanashiLemma))
    {
        return TailStep::claim(2, ir::ONLY_ADNOMINAL);
    }
    TailStep::Pass
}

fn is_proportional_scale(token: &Token) -> bool {
    semantic_class::has_base(&token.lemma, SemClass::ProportionalScale)
}

fn scales_with_degree(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let sahen_only = input.content.iter().all(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"));
    state.tense.source() != Tense::Past
        && state.polarity == Polarity::Affirmative
        && (input.content.iter().any(is_proportional_scale)
            || (sahen_only && input.ctx.previous_content_last_token.is_some_and(is_proportional_scale)))
}

fn hodo_negated_comparison(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [hodo, tail @ ..] = rest
        && hodo.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")
        && input.token_before_or_none(state.cursor).is_some_and(Token::is_ta_aux)
        && input.ctx.next.hodo_negated_ahead()
    {
        match tail {
            [] => return TailStep::claim(1, ir::AS_MUCH_AS),
            [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => {
                return TailStep::claim(2, ir::AS_MUCH_TOPIC);
            }
            _ => {}
        }
    }
    TailStep::Pass
}

fn hodo_alone(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [only] = rest
        && only.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")
    {
        let kind = if input.ctx.prev.previous_is_same_verb_with_ba() || scales_with_degree(input, state) {
            ir::EVER_MORE
        } else {
            ir::degree_of(false)
        };
        return TailStep::claim(1, kind);
    }
    TailStep::Pass
}

fn hodo_no(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")
        && b.is_surface(pos::CASE_PARTICLE, "の")
        && (input.ctx.next.head_is_nominal
            || (input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && input.ctx.next.content_first_token.is_some_and(|t| {
                    t.is(pos::ADJECTIVE) && t.form.is(JaForm::Adnominal)
                })))
    {
        return TailStep::claim(2, ir::degree_of(true));
    }
    TailStep::Pass
}

fn good_would_have(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if input.ctx.prev.previous_ends_conditional()
        && state.cursor == 0
        && input.content.last().is_some_and(|last| last.is(pos::ADJECTIVE) && last.lemma.as_ref() == "良い")
        && let [ta, tail @ ..] = rest
        && ta.is_ta_aux()
        && !ta.form.is_plain(JaForm::Conditional)
        && input.closes_or_comma()
    {
        let after = match tail {
            [no, ni, after @ ..]
                if semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
                    && no.is(pos::NOMINALIZING_PARTICLE)
                    && ni.is_surface(pos::CASE_PARTICLE, "に") =>
            {
                after
            }
            other => other,
        };
        if finals_or_empty(after) {
            return TailStep::claim(rest.len(), ir::GOOD_WOULD_HAVE);
        }
    }
    TailStep::Pass
}

fn degree_demo_condition(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [cond, tail @ ..] = rest
        && !tail.is_empty()
        && state.tense.source() == Tense::NonPast
        && cond.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
        && input.ctx.prev.previous_degree_demo()
        && input.ctx.next.is_final()
        && matches!(tail, [na] if is_na_final(na))
    {
        return TailStep::claim(rest.len(), ir::cond_condition("그렇지"));
    }
    TailStep::Pass
}

fn condition_site(state: &ChainState, cond: &Token, tail: &[Token]) -> Option<(CondSite, bool)> {
    let cond_ba = cond.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば");
    let cond_tara = cond.is_lemma(pos::AUX_VERB, "たら") && cond.form.is_plain(JaForm::Conditional);
    let obligation = cond_ba
        && state.polarity == Polarity::Negative
        && tail.first().is_some_and(Token::is_quote_particle);
    if obligation {
        None
    } else if cond_ba || cond_tara {
        Some((CondSite::Plain, cond_ba))
    } else if cond.is_da_aux() && cond.form.is_plain(JaForm::Conditional) {
        Some((CondSite::Nara, true))
    } else {
        None
    }
}

fn condition(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [cond, tail @ ..] = rest
        && !tail.is_empty()
        && state.tense.source() == Tense::NonPast
        && let Some((site, tte_ok)) = condition_site(state, cond, tail)
        && let Some(kind) = cond_tail_kind(
            site,
            tail,
            CondTailContext {
                is_final: input.ctx.next.is_final(),
                is_comma: input.ctx.next.is_comma(),
                quote_ok: input.ctx.next.quote.licenses_tte_quote(),
                tte_ok,
                quote_after_comma: input.ctx.next.quote.quote_after_comma(),
                wishful_stem: state_wishes_before_plain_na(state),
            },
        )
    {
        return TailStep::claim(rest.len(), kind);
    }
    TailStep::Pass
}

fn tara_na_to(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    if let [tara, na, to, iu @ ..] = rest
        && tara.is_lemma(pos::AUX_VERB, "たら")
        && tara.form.is_plain(JaForm::Conditional)
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && to.is_surface(pos::CASE_PARTICLE, "と")
    {
        match iu {
            [say] if say.is_say_verb() => {
                return TailStep::claim(4, ir::cond_wish("하는"));
            }
            [] if input.ctx.next.quote.licenses_tte_quote() => {
                return TailStep::claim(3, ir::cond_wish("하고"));
            }
            _ => {}
        }
    }
    TailStep::Pass
}

fn tara_to(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    if let [tara, to] = rest
        && tara.is_lemma(pos::AUX_VERB, "たら")
        && tara.form.is_plain(JaForm::Conditional)
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && (input.ctx.next.quote.licenses_tte_quote() || input.ctx.next.quote_cue(crate::transfer::grammar::QuoteCue::WishVerb))
    {
        return TailStep::claim(2, ir::cond_wish("하고"));
    }
    TailStep::Pass
}

fn hodo_ni(_input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")
        && b.is_surface(pos::CASE_PARTICLE, "に")
    {
        return TailStep::claim(2, ir::degree_of(false));
    }
    TailStep::Pass
}
