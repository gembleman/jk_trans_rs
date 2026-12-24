use super::*;

const TSUKI_SURFACE: &str = "つき";
const GENITIVE_NO: &str = "の";
const NI_STEM: &str = "に";
const QUANTITY_RUN: usize = 2;

fn has_respectful_suffix(content: &[Token]) -> bool {
    content.last().is_some_and(|suffix| {
        suffix.is(pos::SUFFIX_NOMINAL_GENERAL)
            && semantic_class::has_sym(suffix.surface.sym(), SemClass::SamaDonoTitle)
    })
}

fn quantity_tail_len(content: &[Token]) -> Option<usize> {
    if ends_in_numeral_counter(content) {
        return Some(QUANTITY_RUN);
    }
    let (_, without_suffix) = content.split_last()?;
    (has_respectful_suffix(content) && ends_in_numeral_counter(without_suffix))
        .then_some(QUANTITY_RUN + 1)
}

fn is_nominal_head_run(content: &[Token]) -> bool {
    content.last().is_some_and(|head| {
        head.is(pos::NOUN) || head.is(pos::SUFFIX_NOMINAL) || head.is(pos::PRONOUN)
    })
}

fn is_genitive(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, GENITIVE_NO)
}

fn is_joined_and_boundary_free(origins: Origins<'_>, run: std::ops::Range<usize>) -> bool {
    origins.run_is_joined(run.clone()) && origins.run_is_boundary_free(run)
}

fn direct_quantity(tokens: &[Token], host: &Bunsetsu, origins: Origins<'_>) -> bool {
    quantity_tail_len(span_tokens(tokens, &host.content)).is_some_and(|len| {
        is_joined_and_boundary_free(origins, host.content.end - len..host.content.end)
    })
}

fn quantity_inside_content(tokens: &[Token], host: &Bunsetsu, origins: Origins<'_>) -> bool {
    let content = span_tokens(tokens, &host.content);
    let Some(genitive_at) = content.iter().rposition(is_genitive) else { return false };
    let (quantity, modified) = (&content[..genitive_at], &content[genitive_at + 1..]);
    quantity_tail_len(quantity).is_some()
        && is_nominal_head_run(modified)
        && is_joined_and_boundary_free(origins, host.content.start..host.content.end)
}

fn quantity_in_previous_segment(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    origins: Origins<'_>,
) -> bool {
    let Some(modifier) = at.checked_sub(1).map(|previous| &segments[previous]) else {
        return false;
    };
    let host = &segments[at];
    matches!(span_tokens(tokens, &modifier.function), [genitive] if is_genitive(genitive))
        && modifier.span.end == host.span.start
        && quantity_tail_len(span_tokens(tokens, &modifier.content)).is_some()
        && is_nominal_head_run(span_tokens(tokens, &host.content))
        && is_joined_and_boundary_free(origins, modifier.span.start..host.content.end)
}

pub(super) fn distributive_quantity(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    origins: Origins<'_>,
) -> bool {
    let host = &segments[at];
    direct_quantity(tokens, host, origins)
        || quantity_inside_content(tokens, host, origins)
        || quantity_in_previous_segment(tokens, segments, at, origins)
}

fn continues_lexical_predicate(next: Option<&Token>) -> bool {
    next.is_some_and(|token| {
        token.is(pos::AUX_VERB)
            || token.is(pos::SUFFIX_ADJECTIVAL)
            || token.is(pos::SUFFIX_VERBAL)
            || token.is(pos::CONJUNCTIVE_PARTICLE)
    })
}

pub(super) fn tsuki_postposition(
    tokens: &[Token],
    first: &Bunsetsu,
    second: &Bunsetsu,
    origins: Origins<'_>,
) -> bool {
    let [verb] = span_tokens(tokens, &second.content) else { return false };
    let Some(stem) = span_tokens(tokens, &first.function).last() else { return false };
    first.kind == BunsetsuKind::Nominal
        && first.content.end > first.content.start
        && verb.is(pos::VERB)
        && verb.surface.as_ref() == TSUKI_SURFACE
        && verb.form.is_stem_continuative()
        && span_tokens(tokens, &second.function).is_empty()
        && stem.surface.as_ref() == NI_STEM
        && !continues_lexical_predicate(tokens.get(second.span.end))
        && is_joined_and_boundary_free(origins, first.function.end - 1..second.content.end)
}

pub fn tsuki_after_quantity(tokens: &[Token], at: usize, origins: Origins<'_>) -> bool {
    let (Some(verb), Some(ni)) = (tokens.get(at), at.checked_sub(1).and_then(|i| tokens.get(i)))
    else {
        return false;
    };
    verb.is(pos::VERB)
        && verb.surface.as_ref() == TSUKI_SURFACE
        && verb.form.is_stem_continuative()
        && ni.is_surface(pos::CASE_PARTICLE, NI_STEM)
        && ends_in_numeral_counter(&tokens[..at - 1])
        && is_joined_and_boundary_free(origins, at - 1..at + 1)
}
