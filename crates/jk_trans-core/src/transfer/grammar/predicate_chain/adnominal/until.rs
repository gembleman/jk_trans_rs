use crate::token::joined_surface;
use super::*;

static UNTIL_STAGES: [(&str, Stage); 16] = [
    ("cause_and_shi", cause_and_shi),
    ("cause_na_no", cause_na_no),
    ("cause_certain_kimatteru", cause_certain_kimatteru),
    ("certain_future", certain_future),
    ("until_time_bare", until_time_bare),
    ("until_deadline", until_deadline),
    ("until_time_particle", until_time_particle),
    ("until_condition", until_condition),
    ("parenthetical_gundae", parenthetical_gundae),
    ("noun_ge_koshita", noun_ge_koshita),
    ("dake_no_use", dake_no_use),
    ("mo_closed", mo_closed),
    ("shika_bare", shika_bare),
    ("shika_except", shika_except),
    ("until_aida", until_aida),
    ("until_no_nominal", until_no_nominal),
];

tail_stage!(pub fn adnominal_tail_until(input, state, rest) {
    run_stages(&UNTIL_STAGES, input, state, rest)
});

tail_stage!(fn cause_and_shi(_input, _state, rest) {
    if let [kara, da, shi, tail @ ..] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && da.is_da_or_desu_aux()
        && shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し")
        && finals_or_empty(tail)
    {
        return TailStep::claim_polite(rest.len(), ir::CAUSE_AND, da.has_desu_lemma());
    }
    TailStep::Pass
});

tail_stage!(fn cause_na_no(_input, _state, rest) {
    if let [kara, na, no] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is(pos::PARTICLE)
        && no.surface.as_ref() == "の"
    {
        return TailStep::claim(3, ir::cause_mood(FrameEnding::ASSERTIVE));
    }
    TailStep::Pass
});

tail_stage!(fn cause_certain_kimatteru(input, _state, rest) {
    if let [kara, ni] = rest
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && ni.is_ni_case_or_copula()
        && input.ctx.next.follow.next_is_kimatteru()
    {
        return TailStep::claim(2, ir::CAUSE_CERTAIN);
    }
    TailStep::Pass
});

tail_stage!(fn certain_future(input, _state, rest) {
    if let [ni] = rest
        && ni.is_ni_case_or_copula()
        && input.ctx.next.follow.next_is_kimatteru()
    {
        return TailStep::claim(1, ir::CERTAIN_FUTURE);
    }
    TailStep::Pass
});

tail_stage!(fn until_time_bare(_input, state, rest) {
    if state.tense.source() != Tense::Past
        && let [only] = rest
        && only.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
    {
        return TailStep::claim(1, ir::UNTIL_TIME);
    }
    TailStep::Pass
});

tail_stage!(fn until_deadline(input, state, rest) {
    if state.tense.source() != Tense::Past
        && let [until, ni] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && ni.is_ni_case_or_copula()
        && input.content.last().is_some_and(|head| head.is(pos::VERB))
        && !input.ctx.next.made_ni_extent()
    {
        return TailStep::claim(2, ir::UNTIL_DEADLINE);
    }
    TailStep::Pass
});

tail_stage!(fn until_time_particle(input, state, rest) {
    if state.tense.source() != Tense::Past
        && let [until, particle] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && particle.is(pos::PARTICLE)
        && !(particle.surface.as_ref() == "に" && input.content.last().is_some_and(|head| head.is(pos::ADJECTIVE)))
    {
        let suffix = match particle.surface.as_ref() {
            "は" | "なんて" | "なんか" => Some("는"),
            "に" => Some(""),
            "も" => Some("도"),
            _ => None,
        };
        if let Some(suffix) = suffix {
            return TailStep::claim(2, ir::until_time_particle(suffix));
        }
    }
    TailStep::Pass
});

tail_stage!(fn until_condition(_input, state, rest) {
    let conditional = match rest {
        [until, nara] => until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで") && nara.is_surface(pos::AUX_VERB, "なら"),
        [until, copula, tara] => until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
            && copula.is_da_or_desu_aux()
            && tara.is_surface(pos::AUX_VERB, "たら"),
        _ => false,
    };
    if conditional && state.tense.source() != Tense::Past {
        return TailStep::claim(rest.len(), ir::UNTIL_IF);
    }
    TailStep::Pass
});

tail_stage!(fn parenthetical_gundae(input, state, rest) {
    if state.cursor == 0
        && state.tense.source() != Tense::Past
        && state.polarity == Polarity::Affirmative
        && let [ni] = rest
        && ni.is(pos::PARTICLE)
        && ni.surface.as_ref() == "に"
        && input.content.last().is_some_and(|head| {
            head.form.is(JaForm::Terminal) || head.form.is(JaForm::Adnominal)
        })
        && input.closes_comma_or_symbol()
        && (input.content.last().is_some_and(|head| {
            head.is(pos::VERB) && semantic_class::has_sym(head.lemma.sym(), SemClass::PcParentheticalGundae)
        }) || semantic_class::has(
            &joined_surface(input.content),
            SemClass::GuessVerbText,
        ))
    {
        return TailStep::claim(1, FrameEnding::PARENTHETICAL_GUNDAE);
    }
    TailStep::Pass
});

tail_stage!(fn noun_ge_koshita(input, _state, rest) {
    if input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.ctx.next.content_first_token.is_some_and(|head| head.lemma.as_ref() == "越す")
        && input.ctx.next.function_first_token.is_some_and(Token::is_ta_aux)
    {
        match rest {
            [ni] if ni.is_ni_case_or_copula() => {
                return TailStep::claim(1, ir::NOUN_GE);
            }
            [no, ni] if no.is_surface(pos::NOMINALIZING_PARTICLE, "の") && ni.is_ni_case_or_copula() => {
                return TailStep::claim(2, ir::NOUN_GE);
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn dake_no_use(input, _state, rest) {
    if let [dake] = rest
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && let Some(head) = input.ctx.next.lone_head_noun()
    {
        match head.lemma.as_ref() {
            word if semantic_class::has(word, SemClass::MudaSonLemma) => return TailStep::claim(1, ir::NO_USE_EVEN_IF),
            "増し" if semantic_class::has_sym(head.surface.sym(), SemClass::PcDakeNoUse) => {
                return TailStep::claim(1, ir::ONLY_WITH_ALSO);
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn mo_closed(input, state, rest) {
    if let [mo, rest_tail @ ..] = rest
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && mo_closed_here(input, state)
    {
        if !rest_tail.is_empty() {
            let joined = joined_surface(rest_tail);
            if semantic_class::has(&joined, SemClass::MoClosedWord) {
                return TailStep::claim(rest.len(), FrameEnding::AND_WHATEVER);
            }
            if let [yoshi] = rest_tail
                && yoshi.is(pos::ADJECTIVE)
                && yoshi.surface.as_ref() == "よし"
            {
                return TailStep::claim(2, ir::good_too(input.ctx.next.is_comma()));
            }
        } else if input.ctx.next.next_mo_closed() || input.ctx.prev.previous_mo_closed() {
            return TailStep::claim(1, ir::relation(Rel::And));
        }
    }
    TailStep::Pass
});

tail_stage!(fn shika_bare(input, state, rest) {
    if state.tense.source() != Tense::Past
        && state.polarity == Polarity::Affirmative
        && let [shika] = rest
        && shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか")
        && (input.ctx.next.punct.ellipsis_only_next
            || input.ctx.next.is_terminal_punct()
            || (input.ctx.next.is_comma()
                && input.ctx.next.next_next_content_first_token.is_some_and(|nai| {
                    nai.is_nai_adjective() || nai.is_lemma_untagged(pos::ADJECTIVE, "無い")
                })))
    {
        return TailStep::claim(1, ir::SHIKA_BARE);
    }
    TailStep::Pass
});

tail_stage!(fn shika_except(input, state, rest) {
    if state.tense.source() != Tense::Past
        && state.polarity == Polarity::Affirmative
        && let [shika] = rest
        && shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか")
        && input.ctx.next.next_is_nominal()
        && input.ctx.next.next_next_kind == Some(BunsetsuKind::Predicate)
        && input.ctx.next.next_next_content_first_token.is_some_and(|nai| {
            nai.is_nai_adjective() || nai.is_lemma_untagged(pos::ADJECTIVE, "無い")
        })
    {
        return TailStep::claim(1, ir::SHIKA_EXCEPT);
    }
    TailStep::Pass
});

tail_stage!(fn until_aida(_input, state, rest) {
    if state.tense.source() != Tense::Past
        && let [until, no, aida, tail @ ..] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && aida.is(pos::NOUN)
        && aida.lemma.as_ref() == "間"
    {
        match tail {
            [] => return TailStep::claim(3, ir::UNTIL_TIME),
            [particle] if particle.is(pos::PARTICLE) => {
                let suffix = match particle.surface.as_ref() {
                    "は" => Some("는"),
                    _ if semantic_class::has_sym(particle.surface.sym(), SemClass::NiDeParticleSurface) => {
                        Some("")
                    }
                    "の" => Some("의"),
                    "が" => Some("가"),
                    "を" => Some("를"),
                    "も" => Some("도"),
                    _ => None,
                };
                if let Some(suffix) = suffix {
                    return TailStep::claim(4, ir::until_time_particle(suffix));
                }
            }
            [da, more @ ..]
                if da.is(pos::AUX_VERB)
                    && semantic_class::has_sym(da.surface.sym(), SemClass::DaDesuSurface)
                    && finals_or_empty(more) =>
            {
                return TailStep::claim_polite(
                    3 + tail.len(), ir::UNTIL_FINAL, da.has_desu_lemma(),
                );
            }
            _ => {}
        }
    }
    TailStep::Pass
});

tail_stage!(fn until_no_nominal(input, state, rest) {
    if state.tense.source() != Tense::Past
        && let [until, no] = rest
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && (input.ctx.next.head_is_nominal || input.next_first().is_some_and(|next| next.is(pos::ADNOMINAL)))
    {
        if input.content.last().is_some_and(|head| head.is(pos::ADJECTIVE)) {
            return TailStep::claim(2, ir::degree_of(true));
        }
        return TailStep::claim(2, ir::until_time_particle("의"));
    }
    TailStep::Pass
});
