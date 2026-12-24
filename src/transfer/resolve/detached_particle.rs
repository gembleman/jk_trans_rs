use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use super::ResolveCx;
use crate::transfer::grammar::nominal_chain::NominalTail;
use crate::transfer::sentence_idiom::{
    is_boundary, korean_before_marks, set_previous_korean, occupied_span,
};
use crate::transfer::{NodeTag, PlanNode, PlanNodeKind, PunctPlacement};
use crate::hangul;
use jk_trans_text::kana_char::is_long_mark;
use crate::token::Token;

pub(super) fn apply_at(cx: &ResolveCx, nodes: &mut [PlanNode], index: usize) -> bool {
    let tokens = cx.line.tokens();
    if !nodes[index].is_unknown_word() {
        return false;
    }
    apply_gap_particle(tokens, nodes, index) || apply_mark_particle(tokens, nodes, index)
}

fn apply_gap_particle(tokens: &[Token], nodes: &mut [PlanNode], index: usize) -> bool {
    if index < 2 || !nodes[index].is_unknown_word() {
        return false;
    }
    let Some((start, end)) = occupied_span(&nodes[index]) else {
        return false;
    };
    if end - start != 1 || !tokens[start].is(pos::PARTICLE) {
        return false;
    }
    let gap = index - 1;
    if !is_single_space_layout(&nodes[gap]) {
        return false;
    }
    let previous = index - 2;
    let Some((_, previous_end)) = occupied_span(&nodes[previous]) else {
        return false;
    };
    if previous_end != start || !tokens[previous_end - 1].is_noun_or_pronoun() {
        return false;
    }
    let Some(korean) = (match nodes[previous].kind() {
        PlanNodeKind::Word { text, .. } if !text.trim().is_empty() => Some(text.trim().to_owned()),
        PlanNodeKind::Nominal(chain) if chain.particles.is_empty() && chain.tail == NominalTail::None => {
            chain.words.last().map(|w| w.korean.trim().to_owned())
        }
        _ => None,
    }) else {
        return false;
    };
    let next_content = nodes.get(index + 1).is_some_and(|node| {
        matches!(node.kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_) | PlanNodeKind::Predicate(_)) && !node.is_unknown_word()
    });
    if !next_content {
        return false;
    }
    let phrase = match tokens[start].surface.as_ref() {
        "は" => format!("{korean}{}", hangul::josa(&korean, "은", "는")),
        "が" => subject_phrase(&korean),
        "を" => format!("{korean}{}", hangul::josa(&korean, "을", "를")),
        "に" => format!("{korean}에"),
        "も" => format!("{korean}도"),
        "の" => format!("{korean}의"),
        _ => return false,
    };
    set_previous_korean(&mut nodes[previous], phrase);
    nodes[gap].set_kind(PlanNodeKind::Layout(String::new()));
    nodes[index].rewrite(PlanNodeKind::Layout(String::new()), "idiom.gap_particle", NodeTag::Other);
    true
}

fn subject_phrase(korean: &str) -> String {
    match hangul::contracted_pronoun(korean) {
        Some(contracted) => format!("{contracted}가"),
        None => format!("{korean}{}", hangul::josa(korean, "이", "가")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkShape {
    Stretch,
    Closing,
    Ornament,
}

enum ParticleRendering {
    Suffix(String),
    Silent,
}

struct Following<'a> {
    node: Option<&'a PlanNode>,
    boundary: bool,
    noun: bool,
    predicate: bool,
}

impl<'a> Following<'a> {
    fn read(tokens: &[Token], node: Option<&'a PlanNode>) -> Self {
        let boundary = is_boundary(node);
        let noun = node.is_some_and(|node| {
            matches!(node.kind(), PlanNodeKind::Nominal(_))
                || (matches!(node.kind(), PlanNodeKind::Word { .. })
                    && occupied_span(node).is_some_and(|(s, _)| tokens[s].is_noun_or_pronoun()))
        });
        let predicate = node.is_some_and(|node| matches!(node.kind(), PlanNodeKind::Predicate(_)));
        Self { node, boundary, noun, predicate }
    }
}

fn detached_particle_at<'a>(
    tokens: &'a [Token],
    node: &PlanNode,
    index: usize,
) -> Option<(usize, &'a str)> {
    let (start, end) = occupied_span(node)?;
    if end - start != 1 || index == 0 || !tokens[start].is(pos::PARTICLE) {
        return None;
    }
    let particle = tokens[start].surface.as_ref();
    semantic_class::has(particle, SemClass::DetachedParticleSurface).then_some((start, particle))
}

fn is_stretch_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_long_mark)
}

fn mark_shape_ending_at(node: &PlanNode, end: usize) -> Option<MarkShape> {
    if occupied_span(node).map(|(_, e)| e) != Some(end) {
        return None;
    }
    let PlanNodeKind::Punctuation { text, opening: false, placement: PunctPlacement::Plain } =
        node.kind()
    else {
        return None;
    };
    if is_stretch_text(text) {
        return Some(MarkShape::Stretch);
    }
    let closing = text.chars().count() == 1
        && text.chars().all(|c| {
            matches!(c, '」' | '』' | '≫' | ')' | '】' | '〉' | '》' | '>' | '"' | '\'' | ']')
        });
    if closing {
        return Some(MarkShape::Closing);
    }
    is_ornament_text(text).then_some(MarkShape::Ornament)
}

fn is_ornament_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| matches!(c, '♡' | '♥' | '♪' | '☆' | '★'))
}

fn is_plain_mark(node: &PlanNode, is_mark_text: fn(&str) -> bool) -> bool {
    matches!(
        node.kind(),
        PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
            if is_mark_text(text)
    )
}

fn mark_run_start(nodes: &[PlanNode], mark_index: usize, is_mark_text: fn(&str) -> bool) -> usize {
    let mut first_mark = mark_index;
    while first_mark > 0 && is_plain_mark(&nodes[first_mark - 1], is_mark_text) {
        first_mark -= 1;
    }
    first_mark
}

fn noun_host_before_marks<'a>(
    tokens: &'a [Token],
    nodes: &[PlanNode],
    first_mark: usize,
) -> Option<(&'a Token, String)> {
    let (host, korean) = korean_before_marks(nodes, first_mark)?;
    let (_, host_end) = occupied_span(&nodes[host])?;
    let (mark_start, _) = occupied_span(&nodes[first_mark])?;
    (host_end == mark_start && tokens[host_end - 1].is_nominal_word())
        .then(|| (&tokens[host_end - 1], korean))
}

fn is_bare_naru_predicate(tokens: &[Token], node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Predicate(chain)
        if chain.stem.ops_only_surface_tails()
            && occupied_span(node)
                .is_some_and(|(start, _)| tokens[start].lemma.as_ref() == "成る"))
}

fn ni_rendering(
    tokens: &[Token],
    shape: MarkShape,
    host: &Token,
    korean: &str,
    next: Option<&PlanNode>,
) -> ParticleRendering {
    if shape == MarkShape::Stretch
        && semantic_class::has_exact_lemma(host, SemClass::AdverbLikeHostLemma)
    {
        return ParticleRendering::Silent;
    }
    let suffix = if next.is_some_and(|node| is_bare_naru_predicate(tokens, node)) {
        hangul::josa(korean, "이", "가")
    } else {
        "에"
    };
    ParticleRendering::Suffix(suffix.to_owned())
}

fn particle_rendering(
    tokens: &[Token],
    particle: &str,
    shape: MarkShape,
    host: &Token,
    korean: &str,
    following: &Following,
) -> Option<ParticleRendering> {
    let closing = shape != MarkShape::Stretch;
    let josa = |with_coda: &'static str, without_coda: &'static str| {
        hangul::josa(korean, with_coda, without_coda).to_owned()
    };
    let suffix = match particle {
        "の" => "의".to_owned(),
        "が" => josa("이", "가"),
        "は" => josa("은", "는"),
        "を" => josa("을", "를"),
        "も" => "도".to_owned(),
        "に" => return Some(ni_rendering(tokens, shape, host, korean, following.node)),
        "か" if closing && following.boundary => "인가".to_owned(),
        "って" if closing && following.noun => josa("이라는", "라는"),
        "って" if closing && !following.boundary => josa("이라고", "라고"),
        "と" if closing && following.noun => josa("과", "와"),
        _ => return None,
    };
    Some(ParticleRendering::Suffix(suffix))
}

fn topic_after(tokens: &[Token], nodes: &[PlanNode], index: usize, at: usize) -> Option<&'static str> {
    let node = nodes.get(index + 1).filter(|node| node.is_unknown_word())?;
    if occupied_span(node) != Some((at, at + 1)) || !tokens[at - 1].surface.starts_with(['に', 'で', 'と']) {
        return None;
    }
    match tokens[at].surface.as_ref() {
        "は" => Some("는"),
        "も" => Some("도"),
        _ => None,
    }
}

fn apply_mark_particle(tokens: &[Token], nodes: &mut [PlanNode], index: usize) -> bool {
    let Some((start, particle)) = detached_particle_at(tokens, &nodes[index], index) else {
        return false;
    };
    let mark_index = index - 1;
    let Some(shape) = mark_shape_ending_at(&nodes[mark_index], start) else {
        return false;
    };
    let first_mark = match shape {
        MarkShape::Stretch => mark_run_start(nodes, mark_index, is_stretch_text),
        MarkShape::Ornament => mark_run_start(nodes, mark_index, is_ornament_text),
        MarkShape::Closing => mark_index,
    };
    let Some((host, korean)) = noun_host_before_marks(tokens, nodes, first_mark) else {
        return false;
    };
    let following = Following::read(tokens, nodes.get(index + 1));
    let Some(mut rendering) = particle_rendering(tokens, particle, shape, host, &korean, &following)
    else {
        return false;
    };
    if shape == MarkShape::Stretch
        && !(following.boundary || following.noun || following.predicate)
    {
        return false;
    }
    let topic = (shape == MarkShape::Ornament).then(|| topic_after(tokens, nodes, index, start + 1)).flatten();
    if let Some(topic) = topic {
        nodes[index + 1].rewrite(PlanNodeKind::Layout(String::new()), "idiom.mark_particle", NodeTag::Other);
        if let ParticleRendering::Suffix(suffix) = &mut rendering {
            suffix.push_str(topic);
        }
    }
    if let ParticleRendering::Suffix(suffix) = rendering
        && let PlanNodeKind::Punctuation { text, .. } = nodes[mark_index].kind_mut()
    {
        text.push_str(&suffix);
    }
    nodes[index].rewrite(PlanNodeKind::Layout(String::new()), "idiom.mark_particle", NodeTag::Other);
    true
}

fn is_single_space_layout(node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Layout(text) if !text.is_empty() && text.trim().is_empty() && text.chars().count() == 1)
}
