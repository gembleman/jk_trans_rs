use super::*;

fn desiderative_has_ha(first_function: &[Token]) -> bool {
    matches!(
        first_function,
        [.., tai, ha] if tai.is_lemma(pos::AUX_VERB, "たい") && ha.is_ha_or_mo()
    )
}

fn desiderative_bare(first_function: &[Token]) -> bool {
    first_function
        .last()
        .is_some_and(|tai| tai.is_lemma(pos::AUX_VERB, "たい"))
}

fn is_tai_thought_verb(token: &Token) -> bool {
    crate::transfer::rewrite_table::CommonList::TaiThoughtVerbs.contains_untagged(&token.lemma)
}

fn receives_by_causation(before: &[Token]) -> bool {
    matches!(before, [.., causative, te] if causative.is_causative_aux() && te.is_te_de())
}

fn requests_favor(span: &[Token]) -> bool {
    span.iter().enumerate().any(|(index, token)| {
        token.has_receive_benefactive_lemma() && !receives_by_causation(&span[..index])
    })
}

fn desiderative_renyou(site: &MergeSite) -> bool {
    let span = span_tokens(site.tokens, &site.segments[site.at].span);
    !requests_favor(span)
        && site.first_function.last().is_some_and(|tai| {
            tai.is_lemma(pos::AUX_VERB, "たい") && tai.form.is(JaForm::Continuative)
        })
}

fn ends_with_voice_aux(first_function: &[Token]) -> bool {
    first_function.last().is_some_and(|aux| {
        aux.is(pos::AUX_VERB) && aux.has_voice_lemma() && aux.form.function.ends_clause()
    })
}

fn ends_with_stative_aux(first_function: &[Token]) -> bool {
    first_function.last().is_some_and(|aux| {
        aux.form.function.ends_clause()
            && (aux.is_lemma(pos::AUX_VERB, "ない")
                || aux.is_ta_aux()
                || aux.is_lemma(pos::AUX_VERB, "てる")
                || aux.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
                || aux.is_nai_adjective())
    })
}

fn ends_with_te_auxiliary(first_function: &[Token]) -> bool {
    matches!(
        first_function,
        [.., te, aux]
            if te.is_te_de()
                && aux.is(pos::VERB_NON_INDEPENDENT)
                && aux.form.function.ends_clause()
    )
}

fn tame_after_clause(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if (first_function.is_empty()
        || ends_with_voice_aux(first_function)
        || ends_with_stative_aux(first_function)
        || ends_with_te_auxiliary(first_function))
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(tame) = only_token(tokens, &second.content)
        && tame.is_tame_noun()
    {
        return Some(2);
    }

    None
}

fn repeats_host_verb(site: &MergeSite, verb: &Token) -> bool {
    site.first.content(site.tokens).last().is_some_and(|host| host.lemma == verb.lemma)
}

fn purpose_ni_before_verb(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if first_function.len() == 1
        && first_function[0].is_surface(pos::CASE_PARTICLE, "に")
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && second
            .content(tokens)
            .first()
            .is_some_and(|verb| takes_purpose_ni(verb) && !repeats_host_verb(site, verb))
    {
        return Some(2);
    }

    None
}

fn ni_before_tomaru(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if first_function
        .last()
        .is_some_and(|ni| ni.is_surface(pos::CASE_PARTICLE, "に"))
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && only_token(tokens, &second.content)
            .is_some_and(crate::transfer::construction::is_tomaru_stay_verb)
    {
        return Some(2);
    }

    None
}

fn tai_nai_sou(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if desiderative_bare(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(nai) = only_token(tokens, &second.content)
        && nai.is_nai_adjective()
        && nai.form.is_plain(JaForm::Stem)
        && second.function(tokens).is_empty()
        && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Nominal)
        && let Some(sou) = only_token(tokens, &third.content)
        && sou.is_appearance_sou()
    {
        return Some(3);
    }

    None
}

fn tai_ha_nai_naru(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if desiderative_has_ha(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(nai) = only_token(tokens, &second.content)
        && nai.is_nai_adjective()
        && nai.form.is_plain(JaForm::Continuative)
        && second.function(tokens).is_empty()
        && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Predicate)
        && third.content(tokens).first().is_some_and(|naru| naru.lemma.as_ref() == "成る")
    {
        return Some(3);
    }

    None
}

fn tai_before_negative_or_naru(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    let has_ha = desiderative_has_ha(first_function);
    let bare = desiderative_bare(first_function);
    if (has_ha || bare)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && second.content(tokens).first().is_some_and(|token| {
            token.is_nai_adjective()
                || token.lemma.as_ref() == "成る"
                || (has_ha && token.lemma.as_ref() == "有る")
                || (is_tai_thought_verb(token) && desiderative_renyou(site))
                || (token.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                    && (polite_negative_tail(second.function(tokens))
                        || (bare && affirmative_aru(token, second.function(tokens)))))
        })
    {
        return Some(2);
    }

    None
}

fn te_hoshiku_ha(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let [.., te, hoshiku, ha] = first_function
        && te.is_te_de()
        && hoshiku.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
        && hoshiku.form.is_plain(JaForm::Continuative)
        && ha.is_ha_or_mo()
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && second.content(tokens).first().is_some_and(|token| {
            (token.is_nai_adjective()
                && (token.form.function.ends_clause() || token.form == CForm::CONTINUATIVE_SOKUONBIN))
                || (token.is(pos::VERB)
                    && token.lemma.as_ref() == "有る"
                    && token.form.function.ends_clause())
                || (token.is_lemma(pos::VERB_NON_INDEPENDENT, "有る") && polite_negative_tail(second.function(tokens)))
        })
    {
        return Some(2);
    }

    None
}

static PURPOSE_DESIDERATIVE_STAGES: [MergeStage; 8] = [
    tame_after_clause,
    purpose_ni_before_verb,
    table_stage::<{ MergeSlot::DakeAtte as u8 }>,
    ni_before_tomaru,
    tai_nai_sou,
    tai_ha_nai_naru,
    tai_before_negative_or_naru,
    te_hoshiku_ha,
];

pub(super) fn construction_merge_purpose_desiderative(site: &MergeSite) -> Option<usize> {
    first_stage_len(&PURPOSE_DESIDERATIVE_STAGES, site)
}
