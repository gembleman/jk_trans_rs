use crate::token::pos;
use crate::ja_form::JaForm;
use super::boundary::BoundaryPurpose;
use super::bunsetsu::{Bunsetsu, BunsetsuKind, SegRule};
use super::phrase::is_punctuation;
use super::token_origins::Origins;
use crate::token::Token;

pub fn adnominal_heads(
    tokens: &[Token],
    origins: Origins,
    segments: &[Bunsetsu],
) -> Vec<Option<usize>> {
    let mut heads = vec![None; segments.len()];
    for (index, segment) in segments.iter().enumerate() {
        if !is_adnominal_type(tokens, segment) || is_said_again(tokens, segment) {
            continue;
        }
        heads[index] = find_adnominal_head(tokens, origins, segments, index + 1);
        if heads[index].is_some_and(|head| is_noun_suru_verb(tokens, &segments[head]))
            && has_masu_auxiliary(tokens, segment)
        {
            heads[index] = None;
        }
    }
    heads
}

const MIN_REPEATED_TOKENS: usize = 2;

pub fn is_said_again(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let end = segment.span.end;
    if segment.kind != BunsetsuKind::Predicate || end >= tokens.len() {
        return false;
    }
    let start = tokens[..end].iter().rposition(is_punctuation).map_or(0, |at| at + 1);
    let stop = tokens[end..].iter().position(is_punctuation).map_or(tokens.len(), |at| end + at);
    let run = &tokens[start..stop];
    let said = end - start;
    stop > end
        && (MIN_REPEATED_TOKENS..=said).any(|unit| {
            said % unit == 0
                && run.len() % unit == 0
                && run.iter().zip(&run[unit..]).all(|(first, again)| first.surface == again.surface)
        })
}

fn find_adnominal_head(
    tokens: &[Token],
    origins: Origins,
    segments: &[Bunsetsu],
    from: usize,
) -> Option<usize> {
    let mut index = from;
    let mut rentaishi_fallback = None;
    let mut genitive_fallback = None;
    let mut skipped_relative_clause = false;
    loop {
        let Some(segment) = segments.get(index) else {
            return rentaishi_fallback.or(genitive_fallback);
        };
        if segment.event().is_some() || origins.segment_bars(tokens, &segment.span, BoundaryPurpose::Dependency) {
            return rentaishi_fallback.or(genitive_fallback);
        }
        if is_adnominal_type(tokens, segment) {
            if segment.kind == BunsetsuKind::Predicate {
                skipped_relative_clause = true;
            }
            if segment.kind == BunsetsuKind::Nominal
                && !skipped_relative_clause
                && tokens[segment.span.end - 1].is_no_case_particle()
            {
                return Some(index);
            }
            if segment.kind == BunsetsuKind::Nominal
                && skipped_relative_clause
                && tokens[segment.span.end - 1].is_no_case_particle()
            {
                genitive_fallback = genitive_fallback.or(Some(index));
            }
            if segment.kind == BunsetsuKind::Independent
                && !segment.content.is_empty()
                && tokens[segment.content.start].is(pos::ADNOMINAL)
            {
                rentaishi_fallback = Some(index);
            }
            index += 1;
            continue;
        }
        if is_noun_suru_verb(tokens, segment) {
            return Some(index);
        }
        match segment.kind {
            BunsetsuKind::Adverbial => {
                index += 1;
                continue;
            }
            BunsetsuKind::Independent if is_filler(tokens, segment) => {
                index += 1;
                continue;
            }
            BunsetsuKind::Nominal => return Some(index),
            BunsetsuKind::Predicate if segment.heads_noun() => return Some(index),
            BunsetsuKind::Symbol | BunsetsuKind::Predicate | BunsetsuKind::Independent => {
                return rentaishi_fallback.or(genitive_fallback);
            }
        }
    }
}

pub fn is_noun_suru_verb(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(segment.rule_id, SegRule::SuruVerb | SegRule::SuruDekiru)
        && segment.kind == BunsetsuKind::Predicate
        && !segment.content.is_empty()
        && tokens[segment.content.start].is(pos::NOUN)
}

fn has_masu_auxiliary(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens[segment.span.start..segment.span.end]
        .iter()
        .any(|token| token.is(pos::AUX_VERB) && token.lemma.as_ref() == "ます")
}

pub fn is_adnominal_type(tokens: &[Token], segment: &Bunsetsu) -> bool {
    if segment.span.is_empty() {
        return false;
    }
    let last = &tokens[segment.span.end - 1];
    match segment.kind {
        BunsetsuKind::Predicate => last.form.is(JaForm::Adnominal),
        BunsetsuKind::Independent => {
            segment.rule_id == SegRule::DemonstrativeIu
                || (!segment.content.is_empty() && tokens[segment.content.start].is(pos::ADNOMINAL))
        }
        BunsetsuKind::Nominal => last.is_no_case_particle() || last.is_na_surface_copula(),
        BunsetsuKind::Adverbial | BunsetsuKind::Symbol => false,
    }
}

fn is_filler(tokens: &[Token], segment: &Bunsetsu) -> bool {
    !segment.content.is_empty() && tokens[segment.content.start].is(pos::INTERJECTION_FILLER)
}
