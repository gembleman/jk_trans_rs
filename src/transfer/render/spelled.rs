use super::*;

fn is_katakana_surface(token: &Token) -> bool {
    !token.is_vacant()
        && !token.surface.is_empty()
        && token.surface.chars().all(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'))
}

fn is_dot_text(surface: &str) -> bool {
    matches!(surface, "・" | "･")
}

fn is_dot_surface(token: &Token) -> bool {
    is_dot_text(token.surface.as_ref())
}

struct RunWeight {
    singles: usize,
    members: usize,
}

fn run_member_weight(line: Line, spelled: &[std::ops::Range<usize>], at: usize) -> RunWeight {
    let length = line.original(at).token.surface.chars().count();
    let (start, end) = (line.source_start(at), line.source_end(at));
    if spelled.iter().any(|run| run.start <= start && end <= run.end) {
        return RunWeight { singles: length, members: length };
    }
    RunWeight { singles: usize::from(length == 1), members: 1 }
}

fn dotted_run_is_spelled(line: Line, spelled: &[std::ops::Range<usize>], dot: usize) -> bool {
    let original = |at: usize| &line.original(at).token;
    let mut singles = 0;
    let mut members = 0;
    let mut at = dot;
    while at >= 1 && is_dot_surface(original(at)) && is_katakana_surface(original(at - 1)) {
        let weight = run_member_weight(line, spelled, at - 1);
        singles += weight.singles;
        members += weight.members;
        at = at.saturating_sub(2);
    }
    let mut at = dot;
    while at + 1 < line.len() && is_dot_surface(original(at)) && is_katakana_surface(original(at + 1)) {
        let weight = run_member_weight(line, spelled, at + 1);
        singles += weight.singles;
        members += weight.members;
        at += 2;
    }
    singles * 2 >= members
}

pub(super) fn dot_joins_loanwords(
    line: Line,
    spelled: &[std::ops::Range<usize>],
    span: &NormalizedSpan,
    first_surface: &str,
) -> bool {
    let tokens = line.tokens();
    span.end == span.start + 1
        && span.start > 0
        && span.end < tokens.len()
        && is_dot_text(first_surface)
        && !line.gap_before(span.start)
        && !line.gap_before(span.end)
        && is_katakana_surface(&tokens[span.start - 1])
        && is_katakana_surface(&tokens[span.end])
        && !dotted_run_is_spelled(line, spelled, span.start)
}

pub(super) fn separate_syllables(text: &str) -> (String, usize) {
    let mut result = String::with_capacity(text.len() + text.len() / 3);
    let mut inserted = 0usize;
    let mut previous_is_syllable = false;
    for character in text.chars() {
        let is_syllable = hangul::Syllable::from_char(character).is_some();
        if previous_is_syllable && is_syllable {
            result.push('\u{00B7}');
            inserted += 1;
        }
        result.push(character);
        previous_is_syllable = is_syllable;
    }
    (result, inserted)
}
