use crate::semantic_class::{self, SemClass};
use crate::token::joined_surface;
use super::*;

fn mo_closed_before_whatever(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first, .. } = *site;
    if is_mo_closed_predicate(tokens, first)
        && let Some(second) = segments.get(at + 1)
    {
        let joined = joined_surface(span_tokens(tokens, &second.span));
        let is_whatever = second.kind == BunsetsuKind::Nominal
            && semantic_class::has(&joined, SemClass::MoClosedWord);
        let is_yoshi = second.kind == BunsetsuKind::Predicate
            && second.function.is_empty()
            && only_token(tokens, &second.content)
                .is_some_and(|token| token.is(pos::ADJECTIVE) && token.surface.as_ref() == "よし");
        if is_whatever || is_yoshi {
            return Some(2);
        }
    }

    None
}

fn shika_before_aru(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if shika_prefix_ok(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(aru) = only_token(tokens, &second.content)
        && aru.lemma.as_ref() == "有る"
        && match second.function(tokens) {
            [masu, zu, ..] => masu.is_masu() && zu.is_lemma(pos::AUX_VERB, "ず"),
            [mai, ..] => mai.is_lemma(pos::AUX_VERB, "まい"),
            [] => false,
        }
    {
        return Some(2);
    }

    None
}

fn made_no_aida(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let [.., until, no] = first_function
        && until.is_lemma(pos::ADVERBIAL_PARTICLE, "まで")
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && !first_function.iter().any(|t| t.is_ta_aux())
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Nominal)
        && let Some(aida) = only_token(tokens, &second.content)
        && aida.lemma.as_ref() == "間"
        && aida.is(pos::NOUN)
        && match second.function(tokens) {
            [] => true,
            [particle] => {
                particle.is(pos::PARTICLE)
                    && semantic_class::has_sym(particle.surface.sym(), SemClass::NegatedHostParticleSurface)
            }
            [da, tail @ ..] => {
                da.is(pos::AUX_VERB)
                    && semantic_class::has_sym(da.surface.sym(), SemClass::DaDesuSurface)
                    && tail.iter().all(|t| {
                        t.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::FinalYoNeSaSurface)
                    })
            }
        }
    {
        return Some(2);
    }

    None
}

fn shika_before_nai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if shika_prefix_ok(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(nai) = only_token(tokens, &second.content)
        && nai.is_nai_adjective()
    {
        if nai.form.is_plain(JaForm::Stem)
            && second.function(tokens).is_empty()
            && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Nominal)
            && let Some(sou) = only_token(tokens, &third.content)
            && sou.is_appearance_sou()
        {
            return Some(3);
        }
        return Some(2);
    }

    None
}

fn chau_before_nai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if let [only] = first_function
        && only.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(only, SemClass::ChauJauLemma)
        && only.form.is_plain(JaForm::Continuative)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(nai) = second.content(tokens).first()
        && nai.is_nai_adjective()
        && nai.form.is_plain(JaForm::Terminal)
        && nai.has_nai_spelling()
    {
        return Some(2);
    }

    None
}

fn cha_before_inai(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first_function, .. } = *site;
    if is_cha_only_function(first_function)
        && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
        && let Some(i) = second.content(tokens).first()
        && i.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        && i.surface.as_ref() == "い"
        && i.form.is_plain(JaForm::Irrealis)
        && let Some(nai) = second.function(tokens).first()
        && nai.is_lemma(pos::AUX_VERB, "ない")
        && nai.has_nai_spelling()
        && (nai.form.is_plain(JaForm::Terminal)
            || (nai.form.is_plain(JaForm::Adnominal)
                && second.function(tokens).get(1).is_some_and(|no| no.is(pos::PARTICLE) && no.surface.as_ref() == "の")))
    {
        return Some(2);
    }

    None
}

fn ha_after_adjective_ku(site: &MergeSite) -> Option<usize> {
    let MergeSite { tokens, segments, at, first, first_function, .. } = *site;
    if first_function.len() == 1
        && first_function[0].is_lemma(pos::BINDING_PARTICLE, "は")
    {
        let is_adjective_ku = first.content(tokens).last().is_some_and(|token| {
            token.is(pos::ADJECTIVE) && token.form.is_plain(JaForm::Continuative)
        });
        if is_adjective_ku
            && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
            && let Some(aru) = only_token(tokens, &second.content)
            && aru.lemma.as_ref() == "有る"
            && aru.form.is_stem_continuative()
            && matches!(
                second.function(tokens),
                [masu, n, ..] if masu.is_masu() && n.is_lemma(pos::AUX_VERB, "ず")
            )
        {
            return Some(2);
        }
        if is_adjective_ku
            && let Some(second) = seg_at(segments, at + 1, BunsetsuKind::Predicate)
            && let Some(nai) = only_token(tokens, &second.content)
            && nai.is_nai_adjective()
        {
            let nai_form = nai.form;
            if nai_form.function.ends_clause() {
                return Some(2);
            }
            if nai_form == CForm::CONTINUATIVE_SOKUONBIN
                && second.function(tokens).first().is_some_and(|ta| ta.is_ta_aux())
            {
                return Some(2);
            }
            if nai_form.is_plain(JaForm::Stem)
                && second.function(tokens).is_empty()
                && let Some(third) = seg_at(segments, at + 2, BunsetsuKind::Nominal)
                && let Some(sou) = only_token(tokens, &third.content)
                && sou.is_appearance_sou()
            {
                return Some(3);
            }
        }
    }

    None
}

const NEGATION_CONJECTURE_STAGES: [MergeStage; 6] = [
    mo_closed_before_whatever,
    shika_before_aru,
    made_no_aida,
    shika_before_nai,
    chau_before_nai,
    cha_before_inai,
];

const NEGATION_CONJECTURE_STAGES_AFTER_FRAME: [MergeStage; 3] = [
    table_stage::<{ MergeSlot::NakuMoBeforeNai as u8 }>,
    table_stage::<{ MergeSlot::HokaBeforeNai as u8 }>,
    ha_after_adjective_ku,
];

pub(super) fn construction_merge_negation_conjecture(site: &MergeSite) -> Option<FoundMerge> {
    len_only(first_stage_len(&NEGATION_CONJECTURE_STAGES, site))
        .or_else(|| frame_merge(site.tokens, site.segments, site.at, site.context))
        .or_else(|| len_only(first_stage_len(&NEGATION_CONJECTURE_STAGES_AFTER_FRAME, site)))
}
