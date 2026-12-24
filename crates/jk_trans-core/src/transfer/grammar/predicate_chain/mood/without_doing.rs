use crate::conjugate::Negator;
use crate::transfer::grammar::AfterBreakMood;
use super::*;

#[derive(Clone, Copy)]
struct DoingShape {
    is_naide: bool,
    is_zu_renyou: bool,
    zu_topic: bool,
    naide_topic: bool,
    zu_even: bool,
    consumed: usize,
}

#[derive(Clone, Copy)]
struct WithoutDoingProbe<'a> {
    state: &'a ChainState,
    input: &'a ChainInput<'a>,
    shape: DoingShape,
}

type DoingStage = fn(&WithoutDoingProbe) -> Option<Proposal>;

static PRE_PATCH_STAGES: [(&str, DoingStage); 2] = [
    ("naide_iru_lexical", try_naide_iru_lexical),
    ("naide_quote", try_naide_quote),
];

static POST_PATCH_STAGES: [(&str, DoingStage); 10] = [
    ("naide_auxiliary", try_naide_auxiliary),
    ("naide_benefactive", try_naide_benefactive),
    ("naide_ending", try_naide_ending),
    ("unconsumed_tail", try_unconsumed_tail),
    ("lexical_negation_and", try_lexical_negation_and),
    ("without_even", try_without_even),
    ("potential_topic", try_potential_topic),
    ("potential_negation", try_potential_negation),
    ("before_request", try_before_request),
    ("plain", try_plain_without_doing),
];

impl<'a> WithoutDoingProbe<'a> {
    fn token_after(&self, offset: usize) -> Option<&'a Token> {
        self.input.tokens.get(self.state.cursor + offset)
    }

    fn naide_affirmative(&self) -> bool {
        self.shape.is_naide && self.state.polarity == Polarity::Affirmative
    }

    fn lexical_negation(&self) -> Option<Stem> {
        lexical_negation_stem(&self.state.stem, UnknownStem::Moreu)
    }

    fn topic_relation(&self) -> FrameEnding {
        if self.shape.zu_topic || self.shape.naide_topic {
            ir::relation_focus(Rel::And, Particle::Topic)
        } else {
            ir::relation(Rel::And)
        }
    }

    fn done(&self, stem: Stem, inflection: Inflection, end: usize, op: &'static str) -> Proposal {
        Proposal::Done(stem, inflection, vec![Note::new(self.state.cursor, end, op)])
    }

    fn done_consumed(&self, stem: Stem, inflection: Inflection, op: &'static str) -> Proposal {
        self.done(stem, inflection, self.state.cursor + self.shape.consumed, op)
    }
}

fn is_naide_directional(aux: &Token) -> bool {
    aux.is(pos::VERB_NON_INDEPENDENT) && semantic_class::has_sym(aux.lemma.sym(), SemClass::PcTryDirectional)
}

fn naide_at(tokens: &[Token], index: usize) -> bool {
    matches!(tokens.get(index..index + 2), Some([nai, de])
        if nai.is_lemma(pos::AUX_VERB, "ない")
            && de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で")
            && de.lemma.as_ref() == "て")
}

pub fn closes_on_naide(tokens: &[Token]) -> bool {
    tokens.len().checked_sub(2).is_some_and(|index| naide_at(tokens, index))
}

fn doing_shape(state: &ChainState, input: &ChainInput<'_>) -> Option<DoingShape> {
    let token = &input.tokens[state.cursor];
    let after = |offset: usize| input.tokens.get(state.cursor + offset);
    let is_naide = naide_at(input.tokens, state.cursor);
    if is_naide && after(2).is_some_and(Token::has_permission_lemma) {
        return None;
    }
    let is_zu_renyou =
        token.is_lemma(pos::AUX_VERB, "ず") && token.form.is_plain(JaForm::Continuative);
    let zu_next = after(1);
    let zu_ni = is_zu_renyou && zu_next.is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "に"));
    let is_topic_wa = after(2).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は"));
    let zu_topic = zu_ni && is_topic_wa;
    let naide_topic = is_naide && is_topic_wa;
    let zu_even = is_zu_renyou && zu_next.is_some_and(|t| t.surface.as_ref() == "とも");
    let zu_de = is_zu_renyou && zu_next.is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "で"));
    let consumed = if zu_topic {
        3
    } else if zu_even || zu_de || zu_ni {
        2
    } else if naide_topic {
        3
    } else if is_naide {
        2
    } else {
        return None;
    };
    Some(DoingShape { is_naide, is_zu_renyou, zu_topic, naide_topic, zu_even, consumed })
}

fn late_stem_state(probe: &WithoutDoingProbe) -> Option<ChainState> {
    if !probe.naide_affirmative() {
        return None;
    }
    let late_base = unnegated_late_stem(&probe.state.stem)?;
    let aux = probe.token_after(2)?;
    if aux.is(pos::VERB_NON_INDEPENDENT) && aux.lemma.as_ref() != "居る" {
        return Some(ChainState { stem: late_base, ..probe.state.clone() });
    }
    None
}

pub fn without_doing(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(shape) = doing_shape(state, input) else {
        return Proposal::NoMatch;
    };
    let probe = WithoutDoingProbe { state, input, shape };
    for (_, stage) in PRE_PATCH_STAGES.iter() {
        if let Some(proposal) = stage(&probe) {
            return proposal;
        }
    }
    let patched = late_stem_state(&probe);
    let probe = WithoutDoingProbe { state: patched.as_ref().unwrap_or(state), input, shape };
    for (_, stage) in POST_PATCH_STAGES.iter() {
        if let Some(proposal) = stage(&probe) {
            return proposal;
        }
    }
    Proposal::NoMatch
}

fn try_naide_iru_lexical(probe: &WithoutDoingProbe) -> Option<Proposal> {
    if !probe.naide_affirmative() || !probe.token_after(2)?.is_lemma(pos::VERB, "居る") {
        return None;
    }
    let new_stem = probe.lexical_negation()?;
    Transition::new(
        probe.state,
        probe.input,
        1,
        vec![
            Edit::Stem(new_stem),
            Edit::Rule(RULE_LEXICAL_NEGATION, ChainTag::LexicalNegation),
        ],
        "NaideIruLexical",
    )
    .map(Proposal::Apply)
}

fn try_naide_quote(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let (state, input) = (probe.state, probe.input);
    if !probe.naide_affirmative() || probe.lexical_negation().is_some() {
        return None;
    }
    let tail = quote_tail_from(input.tokens, state.cursor + 2)?;
    if tail.has_ka
        || tail.is_tte
        || state.cursor + 2 + tail.consumed != input.tokens.len()
        || !(tail.followed_by_iu || input.ctx.next.quote.licenses_tte_quote())
    {
        return None;
    }
    let ending = if tail.followed_by_iu {
        ir::quote_adnominal(QuoteMood::Imperative)
    } else {
        ir::quotative(QuoteMood::Imperative)
    };
    let inflection = state.inflection(ending, "chain.quote_request");
    Some(probe.done(prohibit_stem(&state.stem), inflection, input.tokens.len(), "NaideQuote"))
}

fn try_naide_auxiliary(probe: &WithoutDoingProbe) -> Option<Proposal> {
    if !probe.naide_affirmative() {
        return None;
    }
    let aux = probe.token_after(2)?;
    if probe.lexical_negation().is_none() || is_naide_directional(aux) {
        return match_naide_auxiliary(probe.state, probe.input, aux);
    }
    None
}

fn kureru_request(probe: &WithoutDoingProbe, aux: &Token, rest: &[Token]) -> Option<Proposal> {
    let (state, input) = (probe.state, probe.input);
    if aux.lemma.as_ref() == "呉れる"
        && aux.form.function.ends_clause()
        && rest.is_empty()
        && !state.polite
        && state.tense.source() == Tense::NonPast
        && !input.ctx.next.is_question_punct()
        && (input.ctx.next.is_final() || input.ctx.next.is_closing_bracket_only())
    {
        let stem = Stem::layered_regular(
            &prohibit_stem(&state.stem),
            Layer::phrase(Join::Text, "아 줄래", PredKind::Action).asking(),
        );
        let inflection = Inflection::plain(FrameEnding::QUESTION, "chain.naide_kureru_request");
        return Some(probe.done(stem, inflection, input.tokens.len(), "NaideKureruRequest"));
    }
    None
}

fn benefactive_is_imperative(probe: &WithoutDoingProbe, aux: &Token, rest: &[Token]) -> bool {
    let is_request_verb = |t: &Token| crate::transfer::rewrite_table::CommonList::RequestBenefactiveVerbs.contains(t.lemma_before_choice());
    aux.is_lemma(pos::VERB, "頂く")
        || aux.form.is(JaForm::Imperative)
        || rest.first().is_some_and(|t| t.lemma_untagged() == "給う" && t.form.is(JaForm::Imperative))
        || (aux.form.is(JaForm::Volitional)
            && !rest.is_empty()
            && rest.iter().all(|t| t.is_final_particle_of(SemClass::NeYoLemma)))
        || rest.first().is_some_and(|t| t.is_te_de())
            && (only_request_trailing(&rest[1..]) || rest.get(1).is_some_and(is_request_verb))
        || is_kure_question_request(aux, rest, probe.input)
}

fn try_naide_benefactive(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let state = probe.state;
    if !probe.naide_affirmative() || probe.lexical_negation().is_some() {
        return None;
    }
    let aux = probe.token_after(2)?;
    if !aux.is(pos::VERB_NON_INDEPENDENT)
        || !crate::transfer::rewrite_table::CommonList::NaideBenefactiveVerbs.contains(aux.lemma_before_choice())
    {
        return None;
    }
    let rest = &probe.input.tokens[state.cursor + 3..];
    if let Some(request) = kureru_request(probe, aux, rest) {
        return Some(request);
    }
    let new_stem = if benefactive_is_imperative(probe, aux, rest) {
        prohibit_stem(&state.stem)
    } else {
        negate_text_stem(&state.stem, PredKind::Action)
    };
    Transition::new(
        state,
        probe.input,
        1,
        vec![Edit::Stem(new_stem), Edit::Rule(RULE_NEGATIVE, ChainTag::Negative)],
        "NaideBenefactive",
    )
    .map(Proposal::Apply)
}

struct NaideEnding {
    yo_na: bool,
    ends_sentence: bool,
    stops_doing: bool,
    plain_negation: bool,
}

impl NaideEnding {
    fn new(probe: &WithoutDoingProbe) -> Self {
        let (state, input) = (probe.state, probe.input);
        let next = &input.ctx.next;
        let consumed = probe.shape.consumed;
        let comma_request = next.is_comma() && state.cursor + consumed < input.tokens.len();
        let tail_after = &input.tokens[(state.cursor + consumed).min(input.tokens.len())..];
        let yo_na = matches!(tail_after, [yo, na]
            if yo.is_surface(pos::FINAL_PARTICLE, "よ") && na.is_surface(pos::FINAL_PARTICLE, "な"));
        let request_tail = !tail_after.is_empty()
            && (only_request_trailing(tail_after)
                || yo_na
                || (tail_after.first().is_some_and(|t| {
                    semantic_class::has_exact_lemma(t, SemClass::KudasaruKureruLemma) && t.form.is(JaForm::Imperative)
                }) && only_request_trailing(&tail_after[1..]))
                || naide_kudasaru_len(tail_after)
                    .is_some_and(|n| only_request_trailing(&tail_after[n..])));
        let symbol_final = tail_after.is_empty()
            && !next.is_comma()
            && next
                .content_first_token
                .is_some_and(|t| t.is(pos::SUPPLEMENTARY_SYMBOL) && !t.is(pos::BRACKET));
        let bracket_final = tail_after.is_empty() && next.is_closing_bracket_only();
        let comma_mood = (!probe.shape.naide_topic && next.is_comma() && tail_after.is_empty())
            .then(|| match next.after_soft_break() {
                Some(after) => Some(after.mood()),
                None => next.symbols_to_end().then_some(AfterBreakMood::Fragment),
            })
            .flatten()
            .filter(|_| !stem_is_potential_text(&state.stem));
        let after_progressive =
            state.cursor > 0 && input.tokens[state.cursor - 1].is_lemma(pos::AUX_VERB, "てる");
        let stops_doing = match comma_mood {
            Some(AfterBreakMood::Request) => true,
            Some(AfterBreakMood::Statement) => after_progressive,
            Some(AfterBreakMood::Fragment | AfterBreakMood::Narration | AfterBreakMood::Reason)
            | None => false,
        };
        let comma_closes_sentence = match comma_mood {
            Some(AfterBreakMood::Fragment | AfterBreakMood::Reason) => true,
            Some(AfterBreakMood::Request | AfterBreakMood::Statement | AfterBreakMood::Narration)
            | None => false,
        };
        let ends_sentence = next.is_final()
            || comma_request
            || request_tail
            || symbol_final
            || bracket_final
            || comma_closes_sentence;
        let plain_negation =
            probe.lexical_negation().is_none() || is_late_negation_stem(&state.stem);
        NaideEnding { yo_na, ends_sentence, stops_doing, plain_negation }
    }

    fn comma_prohibition(&self, probe: &WithoutDoingProbe) -> Option<Proposal> {
        if !(self.stops_doing && self.plain_negation) {
            return None;
        }
        Some(stop_doing(probe, "chain.prohibitive_naide_comma", "ProhibitiveComma"))
    }

    fn prohibition(&self, probe: &WithoutDoingProbe) -> Option<Proposal> {
        if probe.shape.naide_topic || !self.ends_sentence || !self.plain_negation {
            return None;
        }
        let (state, input) = (probe.state, probe.input);
        let base_stem = unnegated_late_stem(&state.stem).unwrap_or_else(|| state.stem.clone());
        let rest = &input.tokens[state.cursor + probe.shape.consumed..];
        let forces_polite = if only_request_trailing(rest) || self.yo_na {
            !self.yo_na && base_stem.is_honorific_si()
        } else if naide_kudasaru_len(rest).is_some_and(|n| only_request_trailing(&rest[n..])) {
            true
        } else if rest.first().is_some_and(|t| {
            t.lemma.as_ref() == "呉れる" && t.form.is(JaForm::Imperative)
        }) && only_request_trailing(&rest[1..])
        {
            false
        } else {
            return None;
        };
        let inflection = state.inflection(FrameEnding::PROHIBITIVE, "chain.prohibitive_naide");
        let inflection = if forces_polite { inflection.with_polite(true) } else { inflection };
        Some(probe.done(base_stem, inflection, input.tokens.len(), "Prohibitive"))
    }
}

fn try_naide_ending(probe: &WithoutDoingProbe) -> Option<Proposal> {
    if !probe.shape.is_naide {
        return None;
    }
    let ending = NaideEnding::new(probe);
    ending.comma_prohibition(probe).or_else(|| ending.prohibition(probe))
}

pub fn naide_te_ending(
    state: &ChainState,
    input: &ChainInput<'_>,
    consumed: usize,
) -> Option<Proposal> {
    let shape = DoingShape {
        is_naide: true,
        is_zu_renyou: false,
        zu_topic: false,
        naide_topic: false,
        zu_even: false,
        consumed,
    };
    try_naide_ending(&WithoutDoingProbe { state, input, shape })
}

fn try_unconsumed_tail(probe: &WithoutDoingProbe) -> Option<Proposal> {
    if probe.state.cursor + probe.shape.consumed != probe.input.tokens.len() {
        return Some(Proposal::fail());
    }
    None
}

fn try_lexical_negation_and(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let new_stem = probe.lexical_negation()?;
    let conn = if probe.shape.zu_even {
        ir::relation(Rel::Even)
    } else {
        probe.topic_relation()
    };
    let inflection = probe.state.inflection(conn, RULE_LEXICAL_NEGATION);
    Some(probe.done_consumed(new_stem, inflection, "LexicalNegationAnd"))
}

fn try_without_even(probe: &WithoutDoingProbe) -> Option<Proposal> {
    if !probe.shape.zu_even {
        return None;
    }
    let stem = negate_text_stem(&probe.state.stem, PredKind::Action);
    let inflection = probe.state.inflection(ir::relation(Rel::Even), "chain.without_doing_even");
    Some(probe.done_consumed(stem, inflection, "WithoutDoingEven"))
}

fn try_potential_topic(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let state = probe.state;
    if !probe.shape.naide_topic
        || state.polarity != Polarity::Affirmative
        || !stem_is_potential_text(&state.stem)
    {
        return None;
    }
    let base = state.stem.text.strip_suffix('있')?;
    let inflection = state.inflection(
        ir::relation_focus(Rel::And, Particle::Topic),
        "chain.without_doing_potential",
    );
    let stem = Stem::new(format!("{base}없"), PredKind::Existence).derived_from(&state.stem);
    Some(probe.done_consumed(stem, inflection, "WithoutDoingPotentialTopic"))
}

fn try_potential_negation(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let state = probe.state;
    if state.polarity != Polarity::Affirmative || !stem_is_potential_text(&state.stem) {
        return None;
    }
    let negated = ((probe.shape.is_zu_renyou && !probe.input.ctx.phrase_stem)
        .then(|| potential_ji_mot_stem(&state.stem))
        .flatten())
    .or_else(|| naku_negated_base(&state.stem))?;
    let inflection = state.inflection(probe.topic_relation(), "chain.without_doing_potential");
    Some(probe.done_consumed(negated, inflection, "WithoutDoingPotential"))
}

fn stop_doing(probe: &WithoutDoingProbe, rule_id: &'static str, op: &'static str) -> Proposal {
    let state = probe.state;
    let base_stem = unnegated_late_stem(&state.stem).unwrap_or_else(|| state.stem.clone());
    let inflection = state.inflection(ir::relation(Rel::And), rule_id);
    probe.done_consumed(prohibit_stem(&base_stem), inflection, op)
}

fn try_before_request(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let topic = probe.shape.zu_topic || probe.shape.naide_topic;
    let next = &probe.input.ctx.next;
    if topic
        || probe.state.polarity != Polarity::Affirmative
        || probe.state.stem.negator() == Negator::Mot
        || next.is_comma()
        || !next.is_single_request()
    {
        return None;
    }
    Some(stop_doing(probe, "chain.prohibitive_before_request", "ProhibitiveBeforeRequest"))
}

fn try_plain_without_doing(probe: &WithoutDoingProbe) -> Option<Proposal> {
    let topic = probe.shape.zu_topic || probe.shape.naide_topic;
    let cannot = !topic && probe.state.stem.negator() == Negator::Mot;
    let conn = match (topic, cannot) {
        (true, _) => ir::WITHOUT_DOING_TOPIC,
        (false, true) => ir::relation(Rel::And),
        (false, false) => ir::WITHOUT_DOING,
    };
    let mut inflection = probe.state.inflection(conn, "chain.without_doing");
    if cannot {
        inflection.polarity = Polarity::Negative;
    }
    Some(probe.done_consumed(probe.state.stem.clone(), inflection, "WithoutDoing"))
}
