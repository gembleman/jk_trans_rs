use crate::token::pos;
use super::*;
use crate::conjugate::{PredKind, Stem};
use crate::transfer::inflection::{realize, Inflection, Register};

pub(super) fn is_pause_text(text: &str) -> bool {
    text.chars().all(|c| matches!(c, '、' | ',' | '…' | '‥' | '.'))
}

pub(super) fn is_pause_gap(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
            if is_pause_text(text) => true,
        kind if kind.is_blank() => true,
        _ => node.tag() == NodeTag::KanaTail,
    }
}

pub(super) fn before_skipping(nodes: &[PlanNode], index: usize, skippable: impl Fn(&PlanNode) -> bool) -> Option<usize> {
    (0..index).rev().find(|&at| !skippable(&nodes[at]))
}

pub(super) fn dictionary_stem(text: &str, last: &Token) -> Option<Stem> {
    let text = text.trim();
    let kind = if last.is(pos::ADJECTIVE) {
        PredKind::Descriptive
    } else if last.is(pos::VERB) {
        PredKind::Action
    } else {
        return None;
    };
    text.ends_with('다').then(|| Stem::new(text.trim_end_matches('다'), kind))
}

pub(super) fn realize_dictionary(text: &str, last: &Token, inflection: &Inflection, register: Register) -> Option<String> {
    realize(&dictionary_stem(text, last)?, inflection, register)
}
