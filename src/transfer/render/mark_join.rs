use super::*;
use crate::token::pos;
use crate::transfer::context::punct::{is_tilde_surface, CLOSING_BRACKET_ONLY_PUNCT};
use crate::transfer::surface_marks::is_opening_punctuation;
use jk_trans_rules_ir::char_class::is_kana;
use jk_trans_text::kanji_char::is_unified_kanji;
use jk_trans_text::letters;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum MarkJoin {
    Spaced,
    LoanwordDot,
    RangeWave,
    SourceTouching,
}

const SPACED_AFTER_MARKS: &str = ".,!?:;}‼⁇⁈⁉…—–\"'`「」『』≪≫";
const UNIT_MARKS: &str = "%‰$¥₩€";

#[derive(Clone, Copy, Eq, PartialEq)]
enum MarkKind {
    Joining,
    EndOfSpeech,
    Star,
    Caret,
    Ornament,
    Pictorial,
    Unit,
}

fn is_invisible(mark: char) -> bool {
    matches!(mark, '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FE00}'..='\u{FE0F}')
}

fn mark_kind(mark: char) -> Option<MarkKind> {
    let folded = punct::key(mark)?;
    if is_invisible(mark)
        || SPACED_AFTER_MARKS.contains(folded)
        || CLOSING_BRACKET_ONLY_PUNCT.contains(folded)
        || is_opening_punctuation(folded.encode_utf8(&mut [0; 4]))
    {
        return None;
    }
    let is_unit = || {
        UNIT_MARKS.contains(folded) || lexicon::is_unit_sign_run(mark.encode_utf8(&mut [0; 4]))
    };
    Some(match folded {
        '~' | '-' => MarkKind::EndOfSpeech,
        '★' | '☆' => MarkKind::Star,
        '^' => MarkKind::Caret,
        '\u{2600}'..='\u{27BF}' | '\u{E000}'..='\u{F8FF}' | '\u{1F000}'..='\u{1FAFF}' => {
            MarkKind::Ornament
        }
        '•'
        | '※'
        | '\u{2190}'..='\u{21FF}'
        | '\u{2460}'..='\u{24FF}'
        | '\u{25A0}'..='\u{25FF}' => MarkKind::Pictorial,
        _ if is_unit() => MarkKind::Unit,
        _ => MarkKind::Joining,
    })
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

fn ends_written_word(last: char) -> bool {
    letters::is_alphanumeric(last) && !is_kana(last) && last != 'ー'
}

fn source_joins_next(line: Line, span: &NormalizedSpan) -> bool {
    let tokens = line.tokens();
    let marks = || tokens[span.start..span.end].iter().flat_map(|token| token.surface.chars());
    if marks().next().is_none() {
        return false;
    }
    let Some(kind) = marks()
        .try_fold(MarkKind::Joining, |kind, mark| {
            mark_kind(mark).map(|next| if next == MarkKind::Joining { kind } else { next })
        })
    else {
        return false;
    };
    if span.is_empty() || span.end >= tokens.len() || line.gap_before(span.end) {
        return false;
    }
    let left = (span.start > 0 && !line.gap_before(span.start))
        .then(|| tokens[span.start - 1].surface.chars().next_back())
        .flatten();
    let next = &tokens[span.end].surface;
    let number_follows = next.starts_with(|first: char| first.is_numeric());
    match kind {
        MarkKind::Joining => true,
        MarkKind::EndOfSpeech => number_follows || left.is_none_or(ends_written_word),
        MarkKind::Star => number_follows || left.is_some_and(ends_written_word),
        MarkKind::Caret => !next.starts_with(|first: char| is_kana(first) || is_unified_kanji(first)),
        MarkKind::Ornament => number_follows,
        MarkKind::Pictorial => number_follows || left.is_some_and(letters::is_alphanumeric),
        MarkKind::Unit => number_follows,
    }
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
    } else if source_joins_next(line, span) {
        MarkJoin::SourceTouching
    } else {
        MarkJoin::Spaced
    }
}
