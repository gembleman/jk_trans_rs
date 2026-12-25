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

fn run_member_weight(line: Line, spelled: &[std::ops::Range<usize>], member: std::ops::Range<usize>) -> RunWeight {
    let length = member.clone().map(|at| line.original(at).token.surface.chars().count()).sum();
    let (start, end) = (line.source_start(member.start), line.source_end(member.end - 1));
    if spelled.iter().any(|run| run.start <= start && end <= run.end) {
        return RunWeight { singles: length, members: length };
    }
    RunWeight { singles: usize::from(length == 1), members: 1 }
}

fn katakana_member_before(line: Line, end: usize) -> std::ops::Range<usize> {
    let length = (0..end)
        .rev()
        .take_while(|&at| {
            is_katakana_surface(&line.original(at).token) && (at + 1 == end || !line.gap_before(at + 1))
        })
        .count();
    end - length..end
}

fn katakana_member_after(line: Line, start: usize) -> std::ops::Range<usize> {
    let length = (start..line.joined_until(start, line.len())).take_while(|&at| is_katakana_surface(&line.original(at).token)).count();
    start..start + length
}

fn dotted_run_is_spelled(line: Line, spelled: &[std::ops::Range<usize>], dot: usize) -> bool {
    let is_dot = |at: usize| is_dot_surface(&line.original(at).token);
    let mut singles = 0;
    let mut members = 0;
    let mut weigh = |member: std::ops::Range<usize>| {
        let weight = run_member_weight(line, spelled, member);
        singles += weight.singles;
        members += weight.members;
    };
    let mut at = dot;
    while is_dot(at) {
        let member = katakana_member_before(line, at);
        if member.is_empty() {
            break;
        }
        let first = member.start;
        weigh(member);
        if first == 0 {
            break;
        }
        at = first - 1;
    }
    let mut at = dot;
    while at < line.len() && is_dot(at) {
        let member = katakana_member_after(line, at + 1);
        if member.is_empty() {
            break;
        }
        at = member.end;
        weigh(member);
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
        && is_dot_text(first_surface)
        && !line.gap_before(span.start)
        && !line.gap_before(span.end)
        && is_katakana_surface(&tokens[span.start - 1])
        && tokens[span.end..].iter().find(|token| !token.is_vacant()).is_some_and(is_katakana_surface)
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
