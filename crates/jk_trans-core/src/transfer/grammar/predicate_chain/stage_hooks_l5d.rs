use super::*;

pub fn after_sou(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let tokens = input.tokens;
    let cursor = state.cursor;
    cursor >= 1
        && (tokens[cursor - 1].is_appearance_sou()
            || (cursor >= 2 && tokens[cursor - 1].is_da_aux() && tokens[cursor - 2].is_appearance_sou()))
}

pub fn plain_predicate_before(token: &Token) -> bool {
    (token.is(pos::AUX_VERB) || token.is(pos::VERB_NON_INDEPENDENT) || token.is(pos::ADJECTIVE_NON_INDEPENDENT))
        && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal))
}

pub fn mai_or_masu_irrealis(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && token.lemma.as_ref() == "まい"
        || token.is_masu() && token.form.is(JaForm::Irrealis)
}

fn bare_ja_nakute_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let (ending, new_polite, negate) =
        explanation_tail_ending(input.tokens.get(state.cursor..)?, &input.ctx.next, &input.ctx.next.quote)?;
    if !ir::is_not_that(ending) {
        return None;
    }
    let polarity = if negate { Polarity::Negative } else { state.polarity };
    Some(
        state
            .inflection(ending, "chain.bare_ja_nakute")
            .with_polarity(polarity)
            .with_polite(state.polite || new_polite),
    )
}

fn kamo_tail_inflection(
    state: &ChainState,
    tail: Option<&[Token]>,
    rule_id: &'static str,
) -> Option<Inflection> {
    let tail = tail.filter(|tail| !tail.is_empty())?;
    let (ending, polite) = kamo_tail_ending(tail)?;
    Some(Inflection::plain(ending, rule_id).with_polite(state.polite || polite))
}

fn dake_kamo_tail_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    kamo_tail_inflection(state, input.tokens.get(state.cursor + 3..), "chain.dake_kamo_tail")
}

fn bare_kamo_tail_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    kamo_tail_inflection(state, input.tokens.get(state.cursor + 2..), "chain.bare_kamo_tail")
}

fn kamo_stem(state: &ChainState, join: Join, text: &'static str) -> Stem {
    let base = state.baked_tensed_stem();
    Stem::layered(&base, Layer::phrase(join, text, PredKind::Action)).lexical_negated(KNOW_LEMMA)
}

fn bare_kamo_stem(state: &ChainState) -> Stem {
    kamo_stem(state, Join::Eu, "ㄹ지도 모르")
}

fn lead_is_kara(lead: &Token) -> bool {
    lead.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
}

fn dake_kamo_stem(state: &ChainState, lead: &Token) -> Stem {
    if lead_is_kara(lead) {
        kamo_stem(state, Join::Go, "기 때문일지도 모르")
    } else {
        kamo_stem(state, Join::Eu, "ㄹ 뿐일지도 모르")
    }
}

fn kamo_apply(
    state: &ChainState,
    input: &ChainInput<'_>,
    consumed: usize,
    stem: Stem,
    rule_id: &'static str,
    label: &'static str,
) -> Proposal {
    let edits = vec![
        Edit::Stem(stem),
        Edit::Polarity(Polarity::Affirmative),
        Edit::Tense(Tense::NonPast),
        Edit::Other(rule_id),
    ];
    Proposal::apply(state, input, consumed, edits, label)
}

pub fn bare_ja_nakute(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    bare_ja_nakute_inflection(state, input).map_or(Proposal::NoMatch, |inflection| {
        Proposal::done_inflected_to_end(state.stem.clone(), inflection, state, input, "BareJaNakute")
    })
}

pub fn bare_kamo_apply(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    kamo_apply(state, input, 2, bare_kamo_stem(state), "chain.bare_kamo", "BareKamo")
}

pub fn bare_kamo_tail(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let inflection = bare_kamo_tail_inflection(state, input)?;
    Some(Proposal::done_inflected_to_end(bare_kamo_stem(state), inflection, state, input, "BareKamoTail"))
}

pub fn dake_kamo_merged(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(lead) = input.tokens.get(state.cursor) else {
        return Proposal::NoMatch;
    };
    kamo_apply(state, input, 4, dake_kamo_stem(state, lead), "chain.dake_kamo_merged", "DakeKamoMerged")
}

pub fn dake_kamo_shape(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let lead = input.tokens.get(state.cursor)?;
    let stem = dake_kamo_stem(state, lead);
    if input.tokens.len() == state.cursor + 3 {
        return Some(kamo_apply(state, input, 3, stem, "chain.dake_kamo", "DakeKamo"));
    }
    let inflection = dake_kamo_tail_inflection(state, input)?;
    Some(Proposal::done_inflected_to_end(stem, inflection, state, input, "DakeKamoTail"))
}

pub fn negate_ji_layer(base: &Stem) -> Stem {
    let layer = Layer::new(LayerOp::Negate(NegKind::Ji), Join::Go, "지 않", base.kind);
    Stem::layered_regular(base, layer)
}
