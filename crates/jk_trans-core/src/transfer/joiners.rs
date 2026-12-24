use std::ops::Range;

use crate::transfer::tracked_text::{EditSink, Producer};

fn joins_both_sides(character: char) -> bool {
    matches!(character, '\u{200C}' | '\u{200D}' | '\u{2060}')
}

fn is_joining(character: char) -> bool {
    joins_both_sides(character)
        || matches!(
            character,
            '\u{20D0}'..='\u{20FF}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{1F3FB}'..='\u{1F3FF}'
                | '\u{E0020}'..='\u{E007F}'
                | '\u{E0100}'..='\u{E01EF}'
        )
}

struct SourceJoint {
    mark: char,
    spaced_before: bool,
    spaced_after: bool,
}

fn source_joints(source: &str) -> impl Iterator<Item = SourceJoint> {
    source.char_indices().filter(|&(_, mark)| is_joining(mark)).map(|(at, mark)| SourceJoint {
        mark,
        spaced_before: source[..at].ends_with(char::is_whitespace),
        spaced_after: source[at + mark.len_utf8()..].starts_with(char::is_whitespace),
    })
}

fn added_spaces(text: &str, source: &str) -> Vec<Range<usize>> {
    let mut joints = source_joints(source).peekable();
    let mut spaces = Vec::new();
    for (at, mark) in text.char_indices().filter(|&(_, mark)| is_joining(mark)) {
        let joint = joints.find(|joint| joint.mark == mark);
        let (spaced_before, spaced_after) =
            joint.map_or((false, false), |joint| (joint.spaced_before, joint.spaced_after));
        if !spaced_before {
            spaces.push(text[..at].trim_end_matches(char::is_whitespace).len()..at);
        }
        if joins_both_sides(mark) && !spaced_after {
            let after = at + mark.len_utf8();
            let rest = &text[after..];
            let gap = rest.len() - rest.trim_start_matches(char::is_whitespace).len();
            spaces.push(after..after + gap);
        }
    }
    spaces
}

pub fn close_joiner_gaps(text: &str, source: &str, sink: &mut EditSink) -> Option<String> {
    if !source.chars().any(is_joining) {
        return None;
    }
    let mut joined = String::with_capacity(text.len());
    let mut copied = 0;
    for space in added_spaces(text, source) {
        if space.is_empty() || space.start < copied {
            continue;
        }
        joined.push_str(&text[copied..space.start]);
        sink.report(Producer::Joiners, space.start, space.len(), "");
        copied = space.end;
    }
    joined.push_str(&text[copied..]);
    (copied > 0).then_some(joined)
}
