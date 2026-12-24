use super::*;
use crate::token::pos;
use crate::transfer::context::punct::is_tilde_surface;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MarkJoin {
    Spaced,
    LoanwordDot,
    RangeWave,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum RangeEndpoint {
    Quantity,
    Place,
}

impl RangeEndpoint {
    fn of(token: &Token) -> Option<Self> {
        if token.is(pos::NOUN_NUMERAL) {
            Some(Self::Quantity)
        } else if token.is(pos::NOUN_PROPER_PLACE) {
            Some(Self::Place)
        } else {
            None
        }
    }
}

fn trails_endpoint(token: &Token) -> bool {
    token.is(pos::SUFFIX) || token.is(pos::COUNTER) || token.is(pos::SYMBOL_CHARACTER)
}

fn leads_endpoint(token: &Token) -> bool {
    token.is(pos::PREFIX) || token.is(pos::SYMBOL_CHARACTER)
}

fn endpoint_ending_at(line: Line, last: usize) -> Option<RangeEndpoint> {
    let tokens = line.tokens();
    let mut at = last;
    loop {
        if let Some(endpoint) = RangeEndpoint::of(&tokens[at]) {
            return Some(endpoint);
        }
        if at == 0 || !trails_endpoint(&tokens[at]) || line.gap_before(at) {
            return None;
        }
        at -= 1;
    }
}

fn endpoint_starting_at(line: Line, first: usize) -> Option<RangeEndpoint> {
    let tokens = line.tokens();
    let mut at = first;
    while let Some(token) = tokens.get(at) {
        if let Some(endpoint) = RangeEndpoint::of(token) {
            return Some(endpoint);
        }
        if !leads_endpoint(token) || line.gap_before(at + 1) {
            return None;
        }
        at += 1;
    }
    None
}

fn wave_joins_range(line: Line, span: &NormalizedSpan, first_surface: &str) -> bool {
    span.end == span.start + 1
        && span.start > 0
        && span.end < line.tokens().len()
        && is_tilde_surface(first_surface)
        && !line.gap_before(span.start)
        && !line.gap_before(span.end)
        && endpoint_ending_at(line, span.start - 1)
            .is_some_and(|left| endpoint_starting_at(line, span.end) == Some(left))
}

pub(super) fn mark_join_of(
    line: Line,
    spelled: &[std::ops::Range<usize>],
    span: &NormalizedSpan,
    first_surface: &str,
) -> MarkJoin {
    if dot_joins_loanwords(line, spelled, span, first_surface) {
        MarkJoin::LoanwordDot
    } else if wave_joins_range(line, span, first_surface) {
        MarkJoin::RangeWave
    } else {
        MarkJoin::Spaced
    }
}
