use super::*;
use crate::token::CopulaForm;
use jk_trans_rules_ir::chain_ir::StageFn;

pub fn explanation_no_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    match function {
        StageFn::ExplanationNoProhibitiveNJanai => prohibitive_n_janai(state, input),
        StageFn::ExplanationNoKaQuestion => no_ka_question(state, input),
        StageFn::ExplanationNoNiTteQuote => no_ni_tte_quote(state, input),
        StageFn::ExplanationNoDeWaWonder => no_de_wa_wonder(state, input),
        StageFn::ExplanationNoJaTopic => no_ja_topic(state, input),
        StageFn::ExplanationNoNounClauseParticle => noun_clause_particle(state, input),
        StageFn::ExplanationNoNounClauseTail => noun_clause_tail(state, input),
        StageFn::ExplanationNoKamoConjecture => no_kamo_conjecture(state, input),
        StageFn::ExplanationNoPastNominalRecall => past_nominal_recall(state, input),
        StageFn::ExplanationNoDattaTa => datta_ta_explanation(state, input),
        StageFn::ExplanationNoTail => explanation_tail(state, input),
        StageFn::ExplanationNoDattaGeoNegative => datta_geo_negative(state, input),
        StageFn::ExplanationNoDattaRegretRecall => datta_regret_recall(state, input),
        StageFn::ExplanationTeruDa => teru_da_explanation(state, input),
        _ => None,
    }
}

fn no_ni_tte_quote(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    Some(Proposal::done_note_to_end(state, input, ir::TENDE_QUOTE, "chain.no_ni_tte", "NoNiTte"))
}

fn no_de_wa_wonder(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let layer = Layer::new(LayerOp::Negate(NegKind::Ji), Join::Go, "지 않", state.stem.kind);
    let negated = Stem::layered_regular(&state.stem, layer);
    Some(Proposal::done_note_with_stem(
        negated,
        state,
        FrameEnding::WONDER,
        "chain.no_de_wa_wonder",
        input.tokens.len(),
        "NoDeWaWonder",
    ))
}

fn no_ja_topic(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let token = &input.tokens[state.cursor];
    if let [ja] = &input.tokens[state.cursor + 1..]
        && ja.has_ja_surface()
        && (ja.is_da_aux() || ja.is_lemma(pos::CASE_PARTICLE, "で"))
        && if token.surface.as_ref() == "ん" {
            matches!(
                input.ctx.next.kind(),
                Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal | BunsetsuKind::Adverbial)
            ) && !input.next_first().is_some_and(|t| {
                semantic_class::has_sym(t.lemma.untagged_sym(), SemClass::NonexistenceAdjective)
            })
        } else {
            input.ctx.next.next_is_evaluative()
        }
    {
        let ending = if token.surface.as_ref() == "ん" {
            ir::relation_focus(Rel::Sequence, Particle::Topic)
        } else {
            ir::NOUN_CLAUSE_BY_TOPIC
        };
        return Some(Proposal::done_note_to_end(
            state,
            input,
            ending,
            "chain.noun_clause",
            "NoJaTopic",
        ));
    }
    None
}

fn noun_clause_particle(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    if let Some((particle, consumed)) =
        noun_clause_particle_from(&input.tokens[state.cursor + 1..])
        && state.cursor + 1 + consumed == input.tokens.len()
    {
        let particle = if particle == ir::Particle::Subject && input.ctx.pair.object_ga() {
            ir::Particle::Object
        } else {
            particle
        };
        return Some(Proposal::done_note_to_end(
            state,
            input,
            ir::noun_clause(particle),
            "chain.noun_clause",
            "NounClause",
        ));
    }
    None
}

fn noun_clause_tail(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    if let Some(tail) = noun_clause_tail_from(&input.tokens[state.cursor + 1..])
        && !(tail.ends_with("하고") && (wonder_to_context(input, true) || input.ctx.next.kind() == Some(BunsetsuKind::Predicate)))
    {
        return Some(Proposal::done_note_to_end(
            state,
            input,
            ir::noun_clause_tail(tail),
            "chain.noun_clause_tail",
            "NounClauseTail",
        ));
    }
    None
}

fn no_kamo_conjecture(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let shireru = input.ctx.next.kamo_shireru();
    if let Some(shape) = kamo_shape(&input.tokens[state.cursor..], KamoHead::Pred, shireru)
        .filter(|shape| shape.prefix == KamoPrefix::No && shape.ka_lemma)
        && (input.ctx.next.is_final()
            || input.ctx.next.is_comma()
            || (matches!(shape.tail, [to] if to.is_surface(pos::CASE_PARTICLE, "と"))
                && wonder_to_context(input, false)))
    {
        let was_past = state.tense.effective() == Tense::Past;
        let base = conjecture_base(state);
        let (join, tail) = if was_past {
            (Join::Go, "는지도 모르")
        } else if base.kind == PredKind::Descriptive {
            (Join::Eu, "ㄴ지도 모르")
        } else {
            (Join::Go, "는지도 모르")
        };
        let new_stem = Stem::layered(&base, Layer::phrase(join, tail, PredKind::Action))
            .lexical_negated(KNOW_LEMMA);
        let (ending, polite) = match shape.tail_kind() {
            KamoTail::Empty => (FrameEnding::DECLARATIVE, state.polite),
            KamoTail::Table(tail_ending, tail_polite) => {
                (tail_ending, state.polite || tail_polite)
            }
            KamoTail::Other => return Some(Proposal::NoMatch),
        };
        return Some(Proposal::Done(
            new_stem,
            Inflection::plain(ending, "chain.no_kamo_conjecture").with_polite(polite),
            vec![Note::new(state.cursor, input.tokens.len(), "NoKamoConjecture")],
        ));
    }
    None
}

fn past_nominal_recall(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    Some(Proposal::done_note_to_end(
        state,
        input,
        FrameEnding::RECALL,
        "chain.explanation_past_recall",
        "ExplanationPastRecall",
    ))
}

fn tail_mood(input: &ChainInput<'_>, tail: &[Token]) -> Option<FrameEnding> {
    if tail.is_empty() {
        return Some(FrameEnding::ASSERTIVE);
    }
    final_particle_mood(
        mood_token_before(input.tokens, input.tokens.len() - tail.len()),
        tail,
        MoodSite::Predicate { after_verb_terminal: false },
    )
    .filter(|&(_, consumed)| consumed == tail.len())
    .map(|(mood, _)| mood)
}

fn datta_ta_explanation(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let token = &input.tokens[state.cursor];
    if let [_, _, tail @ ..] = &input.tokens[state.cursor + 1..] {
        let recall_mood = match tail {
            [p] if p.is_lemma(pos::FINAL_PARTICLE, "な") && !p.has_wave_dash() => {
                Some(FrameEnding::CONFIRM)
            }
            [p] if p.is_lemma(pos::PARTICLE, "か") && !p.has_wave_dash() => Some(FrameEnding::RECALL),
            [ka, na]
                if ka.is_lemma(pos::PARTICLE, "か")
                    && na.is_lemma(pos::FINAL_PARTICLE, "な")
                    && !na.has_wave_dash() =>
            {
                Some(FrameEnding::RECALL)
            }
            _ => None,
        };
        let past_stem = state.tense.source() == Tense::Past;
        let mood = recall_mood.or_else(|| tail_mood(input, tail));
        if !past_stem {
            let recall_tail = recall_mood.is_some()
                || tail.last().is_some_and(|p| {
                    (p.is_lemma(pos::FINAL_PARTICLE, "け") && p.surface.ends_with("っけ"))
                        || (p.is_lemma(pos::FINAL_PARTICLE, "ね") && !p.has_wave_dash())
                });
            if recall_tail
                && let Some(mood) = mood
            {
                return Some(Proposal::Done(
                    state.stem.clone(),
                    state
                        .inflection(mood, "chain.explanation_datta")
                        .with_tense(Tense::Past),
                    vec![Note::new(state.cursor, input.tokens.len(), "ExplanationDattaRecall")],
                ));
            }
            if tail.is_empty()
                && token.surface.as_ref() == "の"
                && input.ctx.next.is_final()
                && !state.polite
                && state.polarity == Polarity::Affirmative
            {
                return Some(Proposal::done_note_to_end(
                    state,
                    input,
                    ir::NO_DATTA_STORY,
                    "chain.no_datta_story",
                    "NoDattaStory",
                ));
            }
        }
        let mood = if past_stem { mood } else { None };
        if let Some(mood) = mood {
            return Some(Proposal::done_note_to_end(
                state,
                input,
                mood,
                "chain.explanation_datta",
                "ExplanationDatta",
            ));
        }
    }
    None
}

fn teru_da_explanation(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let (ending, new_polite, negate) =
        explanation_tail_ending(input.tokens.get(state.cursor..)?, &input.ctx.next, &input.ctx.next.quote)?;
    let polarity = if negate { Polarity::Negative } else { state.polarity };
    let inflection = state
        .inflection(ending, "chain.explanation_ten")
        .with_polarity(polarity)
        .with_polite(state.polite || new_polite);
    Some(Proposal::Done(
        state.stem.clone(),
        inflection,
        vec![Note::new(state.cursor, input.tokens.len(), "ExplanationTen")],
    ))
}

fn explanation_tail(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let token = &input.tokens[state.cursor];
    if let Some((ending, new_polite, negate)) = explanation_tail_ending(
        &input.tokens[state.cursor + 1..],
        &input.ctx.next, &input.ctx.next.quote,
    )
    {
        let ending = match ending {
            e if e == ir::NOUN_CLAUSE_DE_ATTA && token.surface.as_ref() == "ん" => {
                ir::NOUN_CLAUSE_DE_ATTA_CASUAL
            }
            other if ir::is_relation(other, Rel::Sequence) && state.tense.source() == Tense::Past => {
                ir::relation(Rel::Reason)
            }
            other if ir::is_relation_final(other, Rel::Sequence) && state.tense.source() == Tense::Past => {
                ir::relation_final(Rel::Reason)
            }
            other => other,
        };
        let ending = haeche_zo_explanation(ending, token, &input.tokens[state.cursor + 1..]);
        let site = ExplanationSite {
            next: input.ctx.next.site,
            modal_stem: carries_modal_layer(&state.stem),
        };
        let ending = polite_yo_explanation(ending, &input.tokens[state.cursor + 1..], site);
        let polarity = if negate { Polarity::Negative } else { state.polarity };
        return Some(Proposal::Done(
            state.stem.clone(),
            state
                .inflection(ending, "chain.explanation")
                .with_polarity(polarity)
                .with_polite(state.polite || new_polite),
            vec![Note::new(state.cursor, input.tokens.len(), "Explanation")],
        ));
    }
    None
}

fn remembered_plan(state: &ChainState, input: &ChainInput<'_>, stem: &Stem, mood: FrameEnding) -> Proposal {
    let before_noun = state.cursor + 3 == input.tokens.len() && input.ctx.next.head_is_nominal;
    let mood = if before_noun {
        adnominal_dake_choice(input, "chain.hazu_adnominal", "chain.bare_adnominal").0
    } else {
        mood
    };
    let layer = Layer::phrase(Join::Adnominal { past: false }, " 거이", PredKind::Descriptive);
    let inflection = state.inflection(mood, "chain.explanation_datta_geo");
    Proposal::Done(
        Stem::layered_regular(stem, layer),
        inflection.with_polarity(Polarity::Affirmative).with_tense(Tense::Past),
        vec![Note::new(state.cursor, input.tokens.len(), "ExplanationDattaGeo")],
    )
}

fn datta_geo_negative(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    if let [_, _, tail @ ..] = &input.tokens[state.cursor + 1..]
        && let Some(mood) = tail_mood(input, tail)
    {
        return Some(remembered_plan(state, input, &state.baked_stem(), mood));
    }
    None
}

fn datta_regret_recall(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    if let [_, _, tail @ ..] = &input.tokens[state.cursor + 1..] {
        let regret = state.cursor > 0
            && semantic_class::has(input.tokens[state.cursor - 1].surface.as_ref(), SemClass::PcDattaRegretRecall);
        let action_plain = state.stem.kind == PredKind::Action
            && !state.allow_bare_copula
            && state.last == ChainTag::Other
            && !state.stem.outer_is_progressive();
        let recall_kashira =
            matches!(tail, [k] if k.is_lemma(pos::FINAL_PARTICLE, "かしら") && !k.has_wave_dash());
        let quote_to = matches!(tail, [to] if to.is(pos::PARTICLE)
            && to.surface.as_ref() == "と"
            && (input.ctx.next.quote.licenses_tte_quote() || input.ctx.next.head_is_nominal));
        let mood = tail_mood(input, tail);
        if regret && (quote_to || mood.is_some()) {
            let baked = state.baked_stem();
            let layer = Layer::phrase(Join::Eu, "ㄹ걸 그랬", PredKind::Descriptive);
            let stem = Stem::layered_regular(&baked, layer);
            let ending = if quote_to {
                ir::quotative(QuoteMood::Declarative)
            } else {
                mood.unwrap_or(FrameEnding::ASSERTIVE)
            };
            return Some(Proposal::Done(
                stem,
                state.inflection(ending, "chain.explanation_datta_regret").with_polarity(Polarity::Affirmative),
                vec![Note::new(state.cursor, input.tokens.len(), "ExplanationDattaRegret")],
            ));
        }
        if !regret && recall_kashira {
            return Some(Proposal::Done(
                state.stem.clone(),
                state.inflection(FrameEnding::RECALL, "chain.explanation_datta_recall").with_tense(Tense::Past),
                vec![Note::new(state.cursor, input.tokens.len(), "ExplanationDattaRecall")],
            ));
        }
        if !regret && action_plain && let Some(mood) = mood {
            return Some(remembered_plan(state, input, &state.stem, mood));
        }
        if !regret && let Some(mood) = mood {
            return Some(Proposal::Done(
                state.stem.clone(),
                state
                    .inflection(mood, "chain.explanation_datta_recall")
                    .with_tense(Tense::Past),
                vec![Note::new(state.cursor, input.tokens.len(), "ExplanationDattaRecall")],
            ));
        }
    }
    None
}

fn asks_with_adjective_ending(state: &ChainState) -> bool {
    state.stem.kind == PredKind::Descriptive && state.tense.source() == Tense::NonPast
}

fn no_ka_question(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let (desu, ka) = match &input.tokens[state.cursor + 1..] {
        [ka] => (false, ka),
        [desu, ka] if desu.is_copula(CopulaForm::Polite) => {
            (true, ka)
        }
        _ => return None,
    };
    if !ka.is_lemma(pos::FINAL_PARTICLE, "か") || ka.has_wave_dash() {
        return None;
    }
    let next = &input.ctx.next;
    if next.is_question_punct() || next.punct.punct_run_has_question {
        return None;
    }
    if next.is_comma() && !desu {
        return Some(Proposal::done_note_to_end(
            state,
            input,
            ir::EMBEDDED_QUESTION_PLAIN,
            "chain.no_ka_embedded",
            "NoKaEmbedded",
        ));
    }
    if next.is_final() && !next.exclaim_first_in_run() {
        if !(state.polite || desu) && asks_with_adjective_ending(state) {
            return Some(Proposal::done_note_to_end(
                state,
                input,
                FrameEnding::WONDER_THAT,
                "chain.no_ka_adjective",
                "NoKaAdjective",
            ));
        }
        return Some(Proposal::Done(
            state.stem.clone(),
            state
                .inflection(FrameEnding::ASK_NA, "chain.no_ka_wonder")
                .with_polite(state.polite || desu),
            vec![Note::new(state.cursor, input.tokens.len(), "NoKaWonder")],
        ));
    }
    None
}
