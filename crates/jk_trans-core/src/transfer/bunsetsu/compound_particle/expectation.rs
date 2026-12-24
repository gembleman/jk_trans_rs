use super::*;
use crate::transfer::grammar::nominal_chain::hazu_followed_by_nai_idiom;
use std::ops::Range;

const HAZU_LEMMA: &str = "筈";
const NEGATIVE_AUX_LEMMA: &str = "ない";

#[derive(Clone, Copy, Eq, PartialEq)]
enum ClauseEnd {
    Sentence,
    Quotation,
    Other,
}

struct Clause {
    tokens: Range<usize>,
    end: ClauseEnd,
}

fn is_clause_boundary(token: &Token) -> bool {
    token.is(pos::COMMA)
        || is_sentence_stop(token)
        || token.is(pos::BRACKET_OPEN)
        || token.is(pos::BRACKET_CLOSE)
        || token.is_quote_particle()
}

fn following_clause(tokens: &[Token], after: usize) -> Clause {
    let skipped_comma = tokens.get(after).is_some_and(|token| token.is(pos::COMMA));
    let start = after + usize::from(skipped_comma);
    let end = start + tokens[start..].iter().take_while(|token| !is_clause_boundary(token)).count();
    let end_kind = match tokens.get(end) {
        None => ClauseEnd::Sentence,
        Some(token) if is_sentence_stop(token) => ClauseEnd::Sentence,
        Some(token) if token.is_quote_particle() => ClauseEnd::Quotation,
        Some(_) => ClauseEnd::Other,
    };
    Clause { tokens: start..end, end: end_kind }
}

fn is_negation_aux(token: &Token) -> bool {
    token.is_zu_n() || token.is_lemma(pos::AUX_VERB, NEGATIVE_AUX_LEMMA)
}

fn is_negation(token: &Token) -> bool {
    token.is_nai_adjective() || is_negation_aux(token)
}

fn is_clause_tail(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) || token.is_da_or_desu_aux() || token.is_ta_aux()
}

fn is_plainly_negated(clause: &[Token]) -> bool {
    let negations = clause.iter().filter(|token| is_negation(token)).count();
    let last_content = clause.iter().rev().find(|token| !is_clause_tail(token));
    negations == 1 && last_content.is_some_and(is_negation)
}

fn is_anaphoric_phrase(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    let phrase = host_phrase_start(tokens, segments, at)..segments[at].content.end;
    tokens[phrase].iter().any(|token| token.is(pos::ADNOMINAL) || token.is(pos::PRONOUN))
}

fn marks_subject(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && span_tokens(tokens, &segment.function).iter().any(|particle| {
            particle.is_surface(pos::CASE_PARTICLE, "が") || particle.is(pos::BINDING_PARTICLE)
        })
}

fn has_other_subject(tokens: &[Token], segments: &[Bunsetsu], clause: &Clause) -> bool {
    segments.iter().enumerate().any(|(at, segment)| {
        clause.tokens.start <= segment.span.start
            && segment.span.end <= clause.tokens.end
            && marks_subject(tokens, segment)
            && !is_anaphoric_phrase(tokens, segments, at)
    })
}

fn is_negated_main_clause(tokens: &[Token], segments: &[Bunsetsu], clause: &Clause) -> bool {
    clause.end != ClauseEnd::Other
        && is_plainly_negated(&tokens[clause.tokens.clone()])
        && !has_other_subject(tokens, segments, clause)
}

fn negation_follows(tokens: &[Token], at: usize) -> bool {
    let rest = tokens.get(at..).unwrap_or_default();
    let rest = match rest.split_first() {
        Some((comma, after)) if comma.is(pos::COMMA) => after,
        _ => rest,
    };
    match rest.split_first() {
        Some((next, after)) => {
            next.is_nai_adjective()
                || (next.is_exist_verb()
                    && after
                        .iter()
                        .take_while(|token| token.is(pos::AUX_VERB))
                        .any(is_negation_aux))
        }
        None => false,
    }
}

fn is_hazu_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(span_tokens(tokens, &segment.content), [only] if only.is_lemma(pos::NOUN, HAZU_LEMMA))
}

fn is_negated_hazu_clause(tokens: &[Token], segments: &[Bunsetsu], clause: &Clause) -> bool {
    let in_clause = |segment: &&Bunsetsu| clause.tokens.contains(&segment.content.start);
    let Some(hazu) = segments
        .iter()
        .find(|segment| in_clause(segment) && is_hazu_segment(tokens, segment))
    else {
        return false;
    };
    let preceding = hazu.content.start.checked_sub(1).map(|at| &tokens[at]);
    preceding.is_some_and(|token| {
        clause.tokens.contains(&(hazu.content.start - 1))
            && (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
            && token.form.function.ends_clause()
    }) && hazu_followed_by_nai_idiom(tokens, hazu)
        && negation_follows(tokens, hazu.function.end)
}

pub(super) fn negative_expectation_after(
    tokens: &[Token],
    segments: &[Bunsetsu],
    after: usize,
    origins: Origins<'_>,
) -> bool {
    let clause = following_clause(tokens, after);
    !clause.tokens.is_empty()
        && origins.run_is_boundary_free(clause.tokens.clone())
        && (is_negated_hazu_clause(tokens, segments, &clause)
            || is_negated_main_clause(tokens, segments, &clause))
}
