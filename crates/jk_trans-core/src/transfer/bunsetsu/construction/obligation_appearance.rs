use super::*;

fn obligation2_before_ikenai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first, .. } = *site;
    if is_obligation2_trigger(tokens, &first.function)
        && let Some(second) = segments.get(at + 1)
    {
        let second_content = second.content(tokens);
        let second_function = second.function(tokens);
        let is_ikenai = second.kind == BunsetsuKind::Predicate
            && second_content
                .first()
                .is_some_and(|token| is_ikeru_or_naru(token, IkaForm::Accept))
            && second_function
                .first()
                .is_some_and(|token| is_negation_lemma(token) || token.is_masu());
        let is_dame = second.kind == BunsetsuKind::Nominal
            && second_content.len() == 1
            && second_content[0].is_lemma(pos::NOUN, "駄目");
        if is_ikenai || is_dame {
            return Some(2);
        }
    }

    None
}

fn obligation_before_ikenai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first, .. } = *site;
    if is_obligation_trigger(tokens, &first.function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && second
            .content(tokens)
            .first()
            .is_some_and(|token| {
                let ika_n = second.function(tokens).first().is_some_and(|t| t.surface.as_ref() == "ん");
                is_ikeru_or_naru(token, IkaForm::accept_when(ika_n))
            })
        && second
            .function(tokens)
            .first()
            .is_some_and(|token| is_negation_lemma(token) || token.is_masu())
    {
        return Some(2);
    }

    None
}

fn yoi_merge_len(site: &MergeSite, yoi: &Bunsetsu) -> usize {
    let MergeSite { tokens, segments, at, .. } = *site;
    let appearance_follows = yoi.function(tokens).is_empty()
        && seg_at(segments, at + 2, BunsetsuKind::Nominal)
            .and_then(|third| only_token(tokens, &third.content))
            .is_some_and(|sou| sou.is_appearance_sou());
    if appearance_follows { 3 } else { 2 }
}

fn te_mo_before_yoi(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let [.., _, _] = first_function
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && te_mo_permission_head_at(tokens, second.content.start)
    {
        return Some(yoi_merge_len(site, second));
    }

    None
}

fn prohibition_before_ikenai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if (is_prohibition_b_trigger(first_function) || ends_with_prohibition_trigger(first_function))
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
    {
        let second_content = second.content(tokens);
        let second_function = second.function(tokens);
        let ika_n = second_function.first().is_some_and(|token| token.surface.as_ref() == "ん");
        if second_content
            .first()
            .is_some_and(|token| is_ikeru_or_naru(token, IkaForm::accept_when(ika_n)))
            && second_function
                .first()
                .is_some_and(|token| is_negation_lemma(token) || token.is_masu())
        {
            if second_function.last().is_some_and(|t| t.surface.as_ref() == "と")
                && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Predicate)
                && let Some(iu) = only_token(tokens, &third.content)
                && iu.is_say_verb()
                && third.function(tokens).is_empty()
                && seg_at(segments, at + 3, BunsetsuKind::Nominal).is_some()
            {
                return Some(3);
            }
            return Some(2);
        }
    }

    None
}

fn appearance_ni_naru(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if appearance_prefix_ok(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(sou) = only_token(tokens, &second.content)
        && sou.is_appearance_sou()
        && let Some(ni) = only_token(tokens, &second.function)
        && ni.is_da_aux()
        && ni.form == CForm::CONTINUATIVE_NI
        && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Predicate)
        && third
            .content(tokens)
            .first()
            .is_some_and(|t| t.lemma.as_ref() == "成る")
    {
        return Some(3);
    }

    None
}

fn appearance_mo_nai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if appearance_prefix_ok(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(sou) = only_token(tokens, &second.content)
        && sou.is_appearance_sou()
        && let Some(mo) = Some(second.function(tokens))
        && (matches!(mo, [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も"))
            || matches!(mo, [ni] if ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI)
            || matches!(mo, [ni, particle]
                if ni.is_da_aux()
                    && ni.form == CForm::CONTINUATIVE_NI
                    && particle.is_ha_or_mo()))
        && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Predicate)
        && third
            .content(tokens)
            .first()
            .is_some_and(|t| t.is_nai_adjective())
    {
        return Some(3);
    }

    None
}

fn hearsay_sou(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    let ends_with_aux_verb = first_function.last().is_some_and(|t| {
        (t.is(pos::VERB_NON_INDEPENDENT) || t.is_lemma(pos::AUX_VERB, "てる"))
            && (t.form.is(JaForm::Terminal) || t.form.is(JaForm::Adnominal))
    });
    if (first_function.is_empty() || is_bare_past_function(first_function) || ends_with_aux_verb || ends_with_terminal_aux(first_function))
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(sou) = only_token(tokens, &second.content)
        && sou.is_lemma(pos::NOUN_AUX_STEM, "そう-伝聞")
    {
        return Some(2);
    }

    None
}

fn opens_with_hearsay_sou(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.content(tokens).first().is_some_and(|t| t.is_lemma(pos::NOUN_AUX_STEM, "そう-伝聞"))
}

fn quote_before_iu(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let Some(last) = first_function.last()
        && last.is_quote_particle()
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(iu) = only_token(tokens, &second.content)
        && iu.is_say_verb()
        && !iu.form.is(JaForm::Continuative)
        && second.function(tokens).is_empty()
        && (seg_at(segments, at + 2, BunsetsuKind::Nominal)
            .is_some_and(|noun| !opens_with_hearsay_sou(tokens, noun))
            || comma_then_nominal(tokens, segments, at + 2))
    {
        return Some(2);
    }

    None
}

const OBLIGATION_APPEARANCE_STAGES: [ConstructionStage; 12] = [
    |site| len_only(obligation2_before_ikenai(site)),
    |site| len_only(obligation_before_ikenai(site)),
    |site| len_only(te_mo_before_yoi(site)),
    |site| len_only(prohibition_before_ikenai(site)),
    table_found_stage::<{ MergeSlot::ProhibitionBeforeDame as u8 }>,
    table_found_stage::<{ MergeSlot::NecessityBeforeMai as u8 }>,
    |site| len_only(appearance_ni_naru(site)),
    |site| len_only(appearance_mo_nai(site)),
    table_found_stage::<{ MergeSlot::AppearanceAfterFunction as u8 }>,
    |site| len_only(hearsay_sou(site)),
    |site| len_only(quote_before_iu(site)),
    table_found_stage::<{ MergeSlot::MitaiYou as u8 }>,
];

pub(super) fn construction_merge_obligation_appearance(site: &MergeSite) -> Option<FoundMerge> {
    OBLIGATION_APPEARANCE_STAGES.iter().find_map(|stage| stage(site))
}
