use jk_trans_text::hangul::is_hangul_syllable;
use super::*;
use crate::transfer::planner::{is_polite_line, is_written_line};

const SPOKEN_DATIVE: &str = "한테";
const FORMAL_DATIVE: &str = "에게";
const JOSA_INITIALS_AFTER_DATIVE: &str = "서는도만은까라조마부든";

pub(super) fn is_plain_dialogue_line(tokens: &[Token]) -> bool {
    !is_written_line(tokens) && !is_polite_line(tokens)
}

fn closes_particle(rest: &str) -> bool {
    rest.chars().next().is_none_or(|next| !is_hangul_syllable(next) || JOSA_INITIALS_AFTER_DATIVE.contains(next))
}

pub(super) fn formal_dative(text: &str, sink: &mut EditSink) -> Option<String> {
    if !text.contains(SPOKEN_DATIVE) {
        return None;
    }
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(SPOKEN_DATIVE) {
        let (before, from) = rest.split_at(at);
        let after = &from[SPOKEN_DATIVE.len()..];
        result.push_str(before);
        let after_noun = before.chars().next_back().is_some_and(char::is_alphanumeric);
        if after_noun && closes_particle(after) {
            let position = text.len() - rest.len() + at;
            sink.report(Producer::Dative, position, SPOKEN_DATIVE.len(), FORMAL_DATIVE);
            result.push_str(FORMAL_DATIVE);
        } else {
            result.push_str(SPOKEN_DATIVE);
        }
        rest = after;
    }
    result.push_str(rest);
    Some(result)
}
