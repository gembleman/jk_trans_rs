use crate::token::joined_surface;
use std::ops::Range;

use super::grammar::nominal_chain::NominalTail;
use super::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PlanOrigin};
use crate::token::Token;
use crate::transfer::context::punct::COMMA_MARKS;

fn occupies_tokens(node: &PlanNode) -> bool {
    node.event.is_none()
}

pub fn touch_range(node: &PlanNode) -> Option<(usize, usize)> {
    match &node.origin {
        PlanOrigin::Tokens(span) if !span.is_empty() => Some((span.start, span.end)),
        _ => None,
    }
}

pub fn occupied_span(node: &PlanNode) -> Option<(usize, usize)> {
    touch_range(node).filter(|_| occupies_tokens(node))
}

fn keeps_event_ownership(nodes: &[PlanNode]) -> bool {
    nodes.iter().all(occupies_tokens)
}

pub fn drain_merged(nodes: &mut Vec<PlanNode>, range: Range<usize>) {
    assert!(keeps_event_ownership(&nodes[range.clone()]), "a merge must not drain a boundary event node");
    nodes.drain(range);
}

pub fn replace_merged(nodes: &mut Vec<PlanNode>, range: Range<usize>, merged: PlanNode) {
    assert!(keeps_event_ownership(&nodes[range.clone()]), "a merge must not replace a boundary event node");
    nodes.splice(range, [merged]);
}

pub fn one_token_run(nodes: &[PlanNode]) -> Option<Range<usize>> {
    let first = occupied_span(nodes.first()?)?.0;
    let one_token_at = |(offset, node): (usize, &PlanNode)| {
        occupied_span(node) == Some((first + offset, first + offset + 1))
    };
    nodes.iter().enumerate().all(one_token_at).then_some(first..first + nodes.len())
}

pub fn word_text(node: &PlanNode) -> Option<&str> {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text.as_str()),
        _ => None,
    }
}

pub fn surface_of(tokens: &[Token], node: &PlanNode) -> Option<String> {
    let (start, end) = occupied_span(node)?;
    Some(joined_surface(tokens.get(start..end)?).into_owned())
}

pub fn sentence_start(nodes: &[PlanNode], index: usize, comma: bool) -> bool {
    for node in nodes[..index].iter().rev() {
        match node.kind() {
            kind if kind.is_blank() => {}
            PlanNodeKind::Punctuation { text, opening, .. } => {
                return *opening
                    || text.chars().any(|c| matches!(c, '。' | '!' | '?' | '」' | '』' | '…' | '.'))
                    || (comma && text.chars().any(|c| COMMA_MARKS.contains(&c)));
            }
            _ => return false,
        }
    }
    true
}

pub fn is_boundary_node(node: &PlanNode) -> bool {
    node.kind().is_blank_or_punct()
}

pub fn is_boundary(node: Option<&PlanNode>) -> bool {
    node.is_none_or(is_boundary_node)
}

pub fn attachable_previous(nodes: &[PlanNode], index: usize) -> Option<usize> {
    let previous = index.checked_sub(1)?;
    if nodes[previous].event.is_some() {
        assert!(is_boundary_node(&nodes[previous]), "a removed node must stay a boundary node");
        return None;
    }
    let (_, previous_end) = occupied_span(&nodes[previous])?;
    let (start, _) = occupied_span(&nodes[index])?;
    if previous_end != start {
        return None;
    }
    match nodes[previous].kind() {
        PlanNodeKind::Word { text, .. } if !text.trim().is_empty() => Some(previous),
        PlanNodeKind::Nominal(chain)
            if chain.particles.is_empty() && chain.tail == NominalTail::None && !chain.words.is_empty() =>
        {
            Some(previous)
        }
        _ => None,
    }
}

pub fn previous_korean(node: &PlanNode) -> Option<&str> {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text.as_str()),
        PlanNodeKind::Nominal(chain) => chain.words.last().map(|word| word.korean.as_str()),
        _ => None,
    }
}

pub fn set_previous_korean(node: &mut PlanNode, korean: String) {
    match node.kind_mut() {
        PlanNodeKind::Word { text, .. } => *text = korean,
        PlanNodeKind::Nominal(chain) => {
            if let Some(word) = chain.words.last_mut() {
                word.set_text(korean);
            }
        }
        _ => {}
    }
}

pub fn attach(nodes: &mut [PlanNode], index: usize, previous: usize, joined_korean: String) {
    set_previous_korean(&mut nodes[previous], joined_korean);
    nodes[index].rewrite(
        PlanNodeKind::Layout(String::new()),
        "idiom.particle_attach",
        NodeTag::ParticleAttach,
    );
    nodes[index].effect = NodeEffect::Plain;
}

pub fn korean_before_marks(nodes: &[PlanNode], mut at: usize) -> Option<(usize, String)> {
    while at > 0 {
        let node = &nodes[at - 1];
        match node.kind() {
            kind if kind.is_blank_or_punct() => at -= 1,
            PlanNodeKind::Word { text, .. } if !text.trim().is_empty() => return Some((at - 1, text.trim().to_owned())),
            PlanNodeKind::Nominal(chain)
                if chain.particles.is_empty() && chain.tail == NominalTail::None && !chain.words.is_empty() =>
            {
                let korean = chain.words.last()?.korean.trim().to_owned();
                return (!korean.is_empty()).then_some((at - 1, korean));
            }
            _ => return None,
        }
    }
    None
}
