use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use crate::semantic_class::{self, SemClass};

pub fn split_segments(
    segments: &mut Vec<Bunsetsu>,
    split: impl Fn(Option<&Bunsetsu>, &Bunsetsu) -> Option<[Bunsetsu; 2]>,
) {
    let mut index = 0;
    while index < segments.len() {
        let previous = index.checked_sub(1).map(|before| &segments[before]);
        let Some([head, tail]) = split(previous, &segments[index]) else {
            index += 1;
            continue;
        };
        segments[index] = head;
        segments.insert(index + 1, tail);
        index += 2;
    }
}

pub fn split_nante_exclamation(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| nante_exclamation_halves(tokens, bunsetsu));
    segments
}

fn nante_exclamation_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let end = bunsetsu.span.end;
    let splits = matches!(bunsetsu.kind, BunsetsuKind::Nominal | BunsetsuKind::Predicate)
        && end >= bunsetsu.span.start + 3
        && bunsetsu.function.start + 3 <= end
        && tokens[end - 1].is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
        && tokens[end - 2].is_surface(pos::CASE_PARTICLE, "に")
        && tokens[end - 3].is_lemma(pos::NOMINALIZING_PARTICLE, "の")
        && tokens.get(end).is_some_and(|next| {
            next.is(pos::ADJECTIVE) || next.is(pos::ADJECTIVAL_NOUN) || next.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        });
    if !splits {
        return None;
    }
    Some([
        Bunsetsu {
            construction: bunsetsu.own_construction_before(end),
            ..bunsetsu.head_half(end - 1)
        },
        Bunsetsu::one_token_content(
            end - 1,
            end,
            BunsetsuKind::Independent,
            SegRule::OrphanFunction,
        ),
    ])
}

fn toka_len_at(tokens: &[Token], at: usize) -> Option<usize> {
    let first = tokens.get(at)?;
    if first.is_lemma(pos::ADVERBIAL_PARTICLE, "とか") {
        return Some(1);
    }
    let is_to = first.is_enumeration_to();
    let second = tokens.get(at + 1)?;
    (is_to && (second.is_surface(pos::ADVERBIAL_PARTICLE, "か") || second.is_surface(pos::FINAL_PARTICLE, "か"))).then_some(2)
}

fn is_closing_final_particle(tokens: &[Token], at: usize) -> bool {
    let token = &tokens[at - 1];
    if !token.is(pos::FINAL_PARTICLE) || token.has_wave_dash() {
        return false;
    }
    match token.lemma.as_ref() {
        _ if semantic_class::has_exact_lemma(token, SemClass::SplitClosingFinalLemma) => true,
        "な" => at >= 2 && tokens[at - 2].is(pos::CONJUNCTIVE_PARTICLE),
        _ => false,
    }
}

fn find_toka_after_final(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<usize> {
    if bunsetsu.merged_from.is_some() || !matches!(bunsetsu.kind, BunsetsuKind::Nominal | BunsetsuKind::Predicate) {
        return None;
    }
    let first_at = bunsetsu.content.end.max(bunsetsu.span.start + 1);
    (first_at..bunsetsu.span.end)
        .find(|&at| is_closing_final_particle(tokens, at) && toka_len_at(tokens, at).is_some())
}

pub fn split_toka_after_final_particle(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| toka_after_final_particle_halves(tokens, bunsetsu));
    segments
}

fn toka_after_final_particle_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let at = find_toka_after_final(tokens, bunsetsu)?;
    Some([
        Bunsetsu {
            construction: bunsetsu.own_construction_before(at),
            ..bunsetsu.head_half(at)
        },
        Bunsetsu::orphan_tail(at, bunsetsu.span.end),
    ])
}

pub fn split_interjection_tteba(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| interjection_tteba_halves(tokens, bunsetsu));
    segments
}

fn interjection_tteba_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let end = bunsetsu.span.end;
    let splits = bunsetsu.kind == BunsetsuKind::Independent
        && !bunsetsu.content.is_empty()
        && bunsetsu.function.end == end
        && bunsetsu.function.start + 2 == end
        && tokens[bunsetsu.content.start].is(pos::INTERJECTION)
        && semantic_class::has_sym(
            tokens[bunsetsu.content.start].surface.sym(),
            SemClass::SplitAddressInterjectionSurface,
        )
        && (tokens[end - 2].is_tte_quote())
        && tokens[end - 1].is_surface(pos::CONJUNCTIVE_PARTICLE, "ば");
    if !splits {
        return None;
    }
    Some([bunsetsu.head_half(end - 2), Bunsetsu::orphan_tail(end - 2, end)])
}

pub fn merge_quote_tte_before_nominal(
    tokens: &[Token],
    mut segments: Vec<Bunsetsu>,
) -> Vec<Bunsetsu> {
    let mut index = 0;
    while index + 2 < segments.len() {
        let previous = &segments[index];
        let tte = &segments[index + 1];
        let next = &segments[index + 2];
        let head = tokens.get(next.content.start);
        let basic_shape = previous.kind == BunsetsuKind::Predicate
            && previous.merged_from.is_none()
            && previous.span.end == tte.span.start
            && tte.kind == BunsetsuKind::Independent
            && tte.rule_id == SegRule::OrphanFunction
            && tte.span.end == tte.span.start + 1
            && tte.span.end == next.span.start
            && tte.content.start == tte.span.start
            && tte.content.end == tte.span.end
            && tte.function.is_empty()
            && tokens[tte.span.start].is_tsuu_aux()
            && tokens[tte.span.start].surface.as_ref() == "って"
            && next.kind == BunsetsuKind::Nominal
            && head.is_some_and(|token| {
                token.is(pos::NOUN)
                    && semantic_class::has_sense_free(&token.lemma, SemClass::SplitMoodNounLemma)
            });
        if !basic_shape {
            index += 1;
            continue;
        }

        let host = previous
            .span
            .end
            .checked_sub(1)
            .and_then(|at| tokens.get(at));
        let unsupported_quote_host = has_tehoshii_with_object(tokens, &segments, index)
            || has_topic_ikenai_host(tokens, &segments, index)
            || has_positive_past_potential(tokens, previous)
            || has_negative_resultative_completion(tokens, previous);
        let licensed = !unsupported_quote_host
            && host.is_some_and(|token| {
                (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
                    && (token.form.is(JaForm::Terminal)
                        || token.form.is(JaForm::Adnominal))
            });
        if !licensed {
            index += 1;
            continue;
        }

        let tte = segments.remove(index + 1);
        let previous = &mut segments[index];
        previous.span.end = tte.span.end;
        previous.function.end = tte.span.end;
    }
    segments
}

fn has_tehoshii_with_object(
    tokens: &[Token],
    segments: &[Bunsetsu],
    predicate_index: usize,
) -> bool {
    let predicate = &segments[predicate_index];
    let host = &tokens[predicate.span.start..predicate.span.end];
    let has_tehoshii = host.windows(2).any(|pair| {
        pair[0].is_lemma(pos::CONJUNCTIVE_PARTICLE, "て") && pair[1].is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
    });
    if !has_tehoshii {
        return false;
    }

    let mut clause_start = predicate_index;
    while clause_start > 0 {
        let left = &segments[clause_start - 1];
        let right = &segments[clause_start];
        if left.span.end != right.span.start
            || matches!(
                left.kind,
                BunsetsuKind::Predicate | BunsetsuKind::Independent | BunsetsuKind::Symbol
            )
        {
            break;
        }
        clause_start -= 1;
    }
    tokens[segments[clause_start].span.start..predicate.span.end]
        .iter()
        .any(|token| token.is_lemma(pos::CASE_PARTICLE, "を"))
}

fn has_topic_ikenai_host(tokens: &[Token], segments: &[Bunsetsu], predicate_index: usize) -> bool {
    let predicate = &segments[predicate_index];
    let host = &tokens[predicate.span.start..predicate.span.end];
    let has_ikenai = host.windows(2).any(|pair| {
        pair[0].is(pos::VERB) && pair[0].lemma_untagged() == "行く"
            && semantic_class::has_sym(pair[0].surface.sym(), SemClass::SplitIkuImperativeSurface)
            && pair[0].form.is(JaForm::Irrealis)
            && pair[1].is_lemma(pos::AUX_VERB, "ない")
    });
    if !has_ikenai || predicate_index == 0 {
        return false;
    }

    let mut left_index = predicate_index;
    while left_index > 0 {
        let left = &segments[left_index - 1];
        let right = &segments[left_index];
        if left.span.end != right.span.start
            || matches!(
                left.kind,
                BunsetsuKind::Predicate | BunsetsuKind::Independent | BunsetsuKind::Symbol
            )
        {
            return false;
        }
        if left.kind == BunsetsuKind::Nominal
            && left
                .function(tokens)
                .iter()
                .any(|token| token.is_lemma(pos::BINDING_PARTICLE, "は"))
        {
            return true;
        }
        if !matches!(left.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial) {
            return false;
        }
        left_index -= 1;
    }
    false
}

fn has_positive_past_potential(tokens: &[Token], predicate: &Bunsetsu) -> bool {
    let host = &tokens[predicate.span.start..predicate.span.end];
    host.windows(2).any(|pair| {
        is_godan_potential_renyou(&pair[0])
            && pair[1].is_ta_aux()
            && pair[1].form.is(JaForm::Terminal)
    })
}

fn is_godan_potential_renyou(token: &Token) -> bool {
    token.form.is(JaForm::Continuative) && token.is_godan_potential_verb()
}

fn has_negative_resultative_completion(tokens: &[Token], predicate: &Bunsetsu) -> bool {
    if predicate.rule_id != SegRule::CompoundVerb {
        return false;
    }
    let host = &tokens[predicate.span.start..predicate.span.end];
    host.windows(3).any(|triple| {
        triple[0].is_lemma(pos::VERB, "切る")
            && triple[0].surface.ends_with('れ')
            && ((triple[1].is_lemma(pos::CONJUNCTIVE_PARTICLE, "て"))
                || (triple[1].is_lemma(pos::AUX_VERB, "てる") && triple[1].surface.as_ref() == "て"))
            && (triple[2].is_nai())
    })
}

pub fn split_dake_nominal(
    tokens: &[Token],
    origins: Origins,
    mut segments: Vec<Bunsetsu>,
) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| dake_halves(tokens, origins, bunsetsu));
    segments
}

fn dake_halves(tokens: &[Token], origins: Origins, bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let split_at = find_dake_split(tokens, origins, bunsetsu)?;
    let shaped_naru_parts = match bunsetsu.merged_from.as_deref() {
        Some([head, naru])
            if bunsetsu.construction.as_ref().and_then(|c| c.adj_follow()).is_some_and(|found| {
                matches!(
                    found.op,
                    ConstructionOp::AdjFollow {
                        source: AdjSource::Shaped | AdjSource::Adjective,
                        follow: AdjFollowKind::Naru,
                        ..
                    }
                )
                    && found.tail.start == naru.content.start
            }) =>
        {
            let mut piece = naru.clone();
            piece.span = NormalizedSpan::new(piece.span.start, split_at);
            piece.function = NormalizedSpan::new(piece.function.start, split_at);
            piece.construction = inherit_construction(&piece.span, &[naru]);
            Some(vec![head.clone(), piece])
        }
        _ => None,
    };
    let head = bunsetsu.head_half(split_at);
    let construction = inherit_construction(&head.span, &[bunsetsu]);
    let first = Bunsetsu {
        kind: if bunsetsu.kind == BunsetsuKind::Nominal { BunsetsuKind::Nominal } else { BunsetsuKind::Predicate },
        rule_id: if shaped_naru_parts.is_some() {
            if bunsetsu.rule_id == SegRule::AdjNaru { SegRule::AdjNaru } else { SegRule::ShapedNaru }
        } else if bunsetsu.kind == BunsetsuKind::Nominal {
            bunsetsu.rule_id
        } else {
            SegRule::DakeSplitPredicate
        },
        merged_from: shaped_naru_parts,
        construction,
        frame_match: None,
        ..head
    };
    let second = Bunsetsu::one_token_content(
        split_at,
        bunsetsu.span.end,
        BunsetsuKind::Nominal,
        SegRule::DakeSplitNominal,
    );
    Some([first, second])
}

pub fn split_kurai_kiri_nominal(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| kurai_kiri_halves(tokens, bunsetsu));
    segments
}

fn kurai_kiri_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    copula_kurai_kiri_halves(tokens, bunsetsu)
        .or_else(|| predicate_kurai_kiri_halves(tokens, bunsetsu))
}

fn copula_kurai_kiri_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let end = bunsetsu.span.end;
    if bunsetsu.kind == BunsetsuKind::Nominal
        && matches!(bunsetsu.rule_id, SegRule::CopulaAux | SegRule::CompoundNoun)
        && bunsetsu.merged_from.is_none()
        && bunsetsu.function.start + 3 <= end
        && let [kurai_kiri, de, rest] = &tokens[bunsetsu.function.start..bunsetsu.function.start + 3]
        && kurai_kiri.is(pos::ADVERBIAL_PARTICLE)
        && semantic_class::has_sym(kurai_kiri.surface.sym(), SemClass::SplitKuraiKiriSurface)
        && bunsetsu.function.start == bunsetsu.content.end
        && de.is_de_copula_or_case()
        && (rest.is(pos::VERB) || rest.is(pos::ADJECTIVE))
    {
        let cut = bunsetsu.function.start + 2;
        let rule_id = match bunsetsu.rule_id {
            SegRule::CopulaAux => SegRule::Nominal,
            other => other,
        };
        return Some([
            Bunsetsu { kind: BunsetsuKind::Nominal, rule_id, ..bunsetsu.head_half(cut) },
            Bunsetsu::one_token_content(cut, end, BunsetsuKind::Predicate, SegRule::Predicate),
        ]);
    }
    None
}

fn predicate_kurai_kiri_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let end = bunsetsu.span.end;
    let k = (bunsetsu.kind == BunsetsuKind::Predicate
        && bunsetsu.merged_from.is_none()
        && end >= bunsetsu.content.end + 2)
        .then(|| end - 2)
        .filter(|&k| is_kurai_kiri_de_at(tokens, bunsetsu, k))?;
    Some([
        Bunsetsu { kind: BunsetsuKind::Predicate, ..bunsetsu.head_half(k) },
        Bunsetsu {
            construction: Some(ConstructionMatch::own(
                1,
                NormalizedSpan::new(k, k + 1),
                ConstructionOp::KuraiKiriDe { kiri: tokens[k].surface.as_ref() == "きり" },
            )),
            ..Bunsetsu::one_token_content(
                k,
                end,
                BunsetsuKind::Nominal,
                SegRule::KuraiKiriSplitNominal,
            )
        },
    ])
}

fn is_kurai_kiri_de_at(tokens: &[Token], bunsetsu: &Bunsetsu, k: usize) -> bool {
    let kurai = &tokens[k];
    let de = &tokens[k + 1];
    let is_de = de.is_de_copula_or_case();
    if k <= bunsetsu.content.start || !kurai.is(pos::ADVERBIAL_PARTICLE) || !is_de {
        return false;
    }
    let before = &tokens[k - 1];
    let inflected_end = before.form.is(JaForm::Adnominal)
        || before.form.is(JaForm::Terminal);
    match kurai.surface.as_ref() {
        _ if semantic_class::has_sym(kurai.surface.sym(), SemClass::KuraiSurface) => {
            k >= bunsetsu.content.end && inflected_end
        }
        "きり" => before.is_ta_aux() && inflected_end,
        _ => false,
    }
}

pub fn find_dake_split(
    tokens: &[Token],
    origins: Origins,
    bunsetsu: &Bunsetsu,
) -> Option<usize> {
    if bunsetsu.kind != BunsetsuKind::Predicate && !is_garu_nominal(tokens, bunsetsu) {
        return None;
    }
    let content: &[Token] = bunsetsu.content(tokens);
    if let [only] = content
        && only.lemma_untagged() == "出来る"
    {
        return None;
    }
    let function_start = bunsetsu.content.end;
    let function_end = bunsetsu.function.end;
    let index = (function_start..function_end).find(|&index| is_dake_ni_candidate(tokens, index))?;
    let rest: &[Token] = &tokens[index + 1..function_end];
    let Some(next) = rest.first() else {
        return (!continues_as_content(tokens, origins, function_end)).then_some(index);
    };
    if !next_starts_copula(next) || dake_exception(tokens, origins, rest, function_end) {
        return None;
    }
    Some(index)
}

fn is_garu_nominal(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu.kind == BunsetsuKind::Nominal
        && bunsetsu.merged_from.is_none()
        && tokens
            .get(bunsetsu.function.start)
            .is_some_and(|garu| garu.is_lemma(pos::SUFFIX_VERBAL, "がる") && garu.surface.starts_with('が'))
}

fn is_dake_ni_candidate(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    token.is(pos::ADVERBIAL_PARTICLE)
        && semantic_class::has_sense_free(&token.lemma, SemClass::ScanOnlyNi)
        && index > 0
        && !tokens[index - 1].form.is_empty()
}

fn continues_as_content(tokens: &[Token], origins: Origins, at: usize) -> bool {
    tokens.get(at).is_some_and(|token| {
        !is_punctuation(token) && !origins.bars(tokens, at, BoundaryPurpose::PhraseEnd)
    })
}

fn next_starts_copula(next: &Token) -> bool {
    let is_copula_aux = next.is(pos::AUX_VERB)
        && ((next.lemma.as_ref() == "だ"
            && semantic_class::has_sym(next.surface.sym(), SemClass::SplitCopulaSurface))
            || next.has_desu_lemma());
    let is_sentence_final_particle = next.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(next.surface.sym(), SemClass::SplitFinalParticleSurface);
    is_copula_aux || is_sentence_final_particle
}

fn dake_exception(tokens: &[Token], origins: Origins, rest: &[Token], function_end: usize) -> bool {
    match rest {
        [ka, to] => {
            let is_ka_to_at_phrase_end = ka.is_lemma(pos::FINAL_PARTICLE, "か")
                && to.is_surface(pos::CASE_PARTICLE, "と")
                && !continues_as_content(tokens, origins, function_end);
            is_ka_to_at_phrase_end || is_de_ja_nai(ka, to)
        }
        [ja] => {
            ja.lemma.as_ref() == "だ"
                && ja.has_ja_surface()
                && !tokens.get(function_end).is_some_and(|next| next.lemma_untagged() == "無い")
        }
        _ => false,
    }
}

fn is_de_ja_nai(ja_de: &Token, nai: &Token) -> bool {
    ja_de.lemma.as_ref() == "だ"
        && semantic_class::has_sym(ja_de.surface.sym(), SemClass::DeJaSurface)
        && nai.is_nai_adjective()
}

pub fn split_toiu_no(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |previous, bunsetsu| toiu_no_halves(tokens, previous, bunsetsu));
    for index in 1..segments.len() {
        if is_no_after_lone_toiu(tokens, &segments[index - 1], &segments[index]) {
            segments[index] = toiu_no_nominal(segments[index].span.clone(), false);
        }
    }
    segments
}

fn is_no_after_lone_toiu(tokens: &[Token], previous: &Bunsetsu, bunsetsu: &Bunsetsu) -> bool {
    let is_orphan = |segment: &Bunsetsu| segment.rule_id == SegRule::OrphanFunction;
    is_orphan(previous)
        && is_orphan(bunsetsu)
        && only_token(tokens, &previous.span).is_some_and(|toiu| toiu.is_surface(pos::CASE_PARTICLE, "という"))
        && toiu_no_function_ok(span_tokens(tokens, &bunsetsu.span))
}

fn toiu_no_nominal(span: NormalizedSpan, after_tte: bool) -> Bunsetsu {
    let no = NormalizedSpan::new(span.start, span.start + 1);
    Bunsetsu {
        construction: Some(ConstructionMatch::own(1, no, ConstructionOp::ToiuNo { after_tte })),
        ..Bunsetsu::one_token_content(span.start, span.end, BunsetsuKind::Nominal, SegRule::ToiuNoSplit)
    }
}

fn toiu_no_halves(tokens: &[Token], previous: Option<&Bunsetsu>, bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let follows_quote = previous.is_some_and(|previous| {
        let quote_particle = |token: &Token| {
            token.is_quote_particle()
        };
        match previous.kind {
            BunsetsuKind::Predicate | BunsetsuKind::Nominal => {
                previous.function(tokens).last().is_some_and(quote_particle)
            }
            BunsetsuKind::Independent => {
                previous.rule_id == SegRule::OrphanFunction
                    && matches!(span_tokens(tokens, &previous.span), [only] if quote_particle(only))
            }
            _ => false,
        }
    });
    let splits = follows_quote
        && bunsetsu.kind == BunsetsuKind::Predicate
        && only_token(tokens, &bunsetsu.content).is_some_and(|iu| {
            is_toiu_say_verb(iu) && iu.form.is(JaForm::Adnominal)
        })
        && toiu_no_function_ok(bunsetsu.function(tokens));
    if !splits {
        return None;
    }
    let split_at = bunsetsu.content.end;
    let after_tte = split_at
        .checked_sub(2)
        .and_then(|index| tokens.get(index))
        .is_some_and(|token| token.is_surface(pos::ADVERBIAL_PARTICLE, "って"));
    Some([
        Bunsetsu { kind: BunsetsuKind::Predicate, ..bunsetsu.head_half(split_at) },
        toiu_no_nominal(NormalizedSpan::new(split_at, bunsetsu.span.end), after_tte),
    ])
}

pub fn split_no_de_verb(tokens: &[Token], mut segments: Vec<Bunsetsu>) -> Vec<Bunsetsu> {
    split_segments(&mut segments, |_, bunsetsu| no_de_verb_halves(tokens, bunsetsu));
    segments
}

fn no_de_verb_halves(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<[Bunsetsu; 2]> {
    let split_at = (matches!(bunsetsu.kind, BunsetsuKind::Predicate | BunsetsuKind::Nominal)
        && !bunsetsu.content.is_empty())
        .then(|| {
            let function = bunsetsu.function(tokens);
            function.windows(3).enumerate().find_map(|(offset, window)| {
                let [no, de, verb] = window else {
                    return None;
                };
                let na_before = bunsetsu.kind == BunsetsuKind::Nominal
                    && offset > 0
                    && function[offset - 1].is_da_aux()
                    && function[offset - 1].surface.as_ref() == "な";
                let is_predicate = bunsetsu.kind == BunsetsuKind::Predicate;
                let ok = no.is(pos::NOMINALIZING_PARTICLE)
                    && (no.surface.as_ref() == "の" || (na_before && no.surface.as_ref() == "ん"))
                    && (is_predicate || na_before)
                    && de.is_da_aux()
                    && de.surface.as_ref() == "で"
                    && de.form.is_plain(JaForm::Continuative)
                    && (verb.is(pos::VERB) || (verb.is(pos::ADJECTIVE) && is_predicate))
                    && !semantic_class::has_exact_lemma(verb, SemClass::AruSuruGozaruIruLemma);
                ok.then_some(bunsetsu.function.start + offset + 2)
            })
        })
        .flatten();
    let split_at = split_at?;
    Some([
        Bunsetsu {
            function: NormalizedSpan::new(bunsetsu.function.start, split_at),
            ..bunsetsu.head_half(split_at)
        },
        Bunsetsu::one_token_content(
            split_at,
            bunsetsu.span.end,
            BunsetsuKind::Predicate,
            SegRule::Predicate,
        ),
    ])
}
