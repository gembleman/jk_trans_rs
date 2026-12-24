mod call;
mod sole;
mod sound;
mod sound_start;
mod stutter;

use crate::transfer::context::punct::SENTENCE_END_MARKS;
use crate::transfer::context::punct::is_comma_surface;

pub(super) use call::apply_call_before_word;
pub(super) use sole::apply_sole_function;
pub(super) use sound::attach_to_sound;
pub(super) use sound_start::apply_sound_start;
pub(super) use stutter::{apply_head_stutter, apply_unseparated_stutter, is_stutter_sep};

use std::borrow::Cow;
use super::{ResolveCx, nodes_abut, run_token_span, token_end, token_start};
use sound_start::sound_before;
use stutter::{name_stutter, stutter_like};
use crate::token::{Token, joined_surface, pos};
use crate::kana;
use jk_trans_rules_ir::char_class::is_kana;
use jk_trans_text::kana_char::is_long_mark;
use crate::semantic_class::{self, SemClass};
use crate::transfer::grammar::nominal_chain::{NominalTail, RULE_KANA_TRANSLITERATE, WordKind};
use crate::transfer::punct::PunctReason;
use crate::transfer::sentence_idiom::{self, is_boundary_node as is_boundary};
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind, PunctPlacement};

#[derive(Clone, Copy)]
enum Lone {
    NaParticle,
    Particle,
    Copula,
    Nda,
}

const STRETCH_MARKS: &[char] = &['ー', 'ぁ', 'ぇ', 'ぉ', 'あ', 'え', 'お', 'っ'];

fn classify(surface: &str) -> Option<Lone> {
    let mut core: Vec<char> = surface.chars().collect();
    while core.len() > 1 && STRETCH_MARKS.contains(&core[core.len() - 1]) {
        core.pop();
    }
    let core: String = core.into_iter().collect();
    match core.as_str() {
        "な" => Some(Lone::NaParticle),
        _ if semantic_class::has(&core, SemClass::LonekanaParticle) => Some(Lone::Particle),
        _ if semantic_class::has(&core, SemClass::LonekanaCopula) => Some(Lone::Copula),
        _ if semantic_class::has(&core, SemClass::LonekanaNda) => Some(Lone::Nda),
        _ => None,
    }
}

fn has_content_before(nodes: &[PlanNode], index: usize) -> bool {
    has_content_before_skipping(nodes, index, |_| false)
}

fn has_content_before_skipping(
    nodes: &[PlanNode],
    index: usize,
    skipped: impl Fn(&PlanNode) -> bool,
) -> bool {
    for node in nodes[..index].iter().rev() {
        if skipped(node) {
            continue;
        }
        match node.kind() {
            kind if kind.is_blank() => {}
            PlanNodeKind::Punctuation { text, opening, .. } => {
                if *opening
                    || text.chars().any(|c| matches!(c, '。' | '!' | '?' | '」' | '』'))
                {
                    return false;
                }
            }
            _ => return true,
        }
    }
    false
}

const ASKING_PARTICLE: &str = "か";

pub(super) const KANA_RULE: (&str, NodeTag) = (RULE_KANA_TRANSLITERATE, NodeTag::KanaTransliterate);

fn is_kana_or_iteration_or_long_vowel_mark(c: char) -> bool {
    is_kana(c) || c == 'ー'
}

pub(super) fn is_unknown_node(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Word { .. } => node.is_unknown_word(),
        PlanNodeKind::Nominal(chain) => {
            chain.particles.is_empty()
                && chain.tail == NominalTail::None
                && chain.words.len() == 1
                && chain.words[0].kind == WordKind::Unknown
        }
        _ => false,
    }
}

pub(super) fn has_kana_unknown(cx: &ResolveCx, nodes: &[PlanNode]) -> bool {
    nodes.iter().any(|node| is_unknown_node(node) && kana_only_tokens(cx, node))
}

fn source_text(cx: &ResolveCx, node: &PlanNode) -> String {
    let (Some(start), Some(end)) = (token_start(node), token_end(node)) else {
        return String::new();
    };
    (start..end)
        .filter_map(|at| cx.line.source_text(at))
        .collect()
}

fn names_content_word(node: &PlanNode) -> bool {
    node.effect == NodeEffect::Plain
        && match node.kind() {
            PlanNodeKind::Nominal(chain) =>
                chain.words.first().is_some_and(|w| w.kind != WordKind::Unknown),
            PlanNodeKind::Predicate(_) => true,
            _ => false,
        }
}

struct LoneRun {
    index: usize,
    end: usize,
    start_token: usize,
    end_token: usize,
    surface: String,
    contiguous: bool,
    has_keep: bool,
    needs_stutter: bool,
    stutter: bool,
    special: Option<Lone>,
}

fn is_closing_bracket_after_opening(nodes: &[PlanNode], index: usize, end: usize) -> bool {
    index > 0
        && matches!(nodes[index - 1].kind(), PlanNodeKind::Punctuation { opening: true, .. })
        && nodes.get(end).is_some_and(|node| matches!(node.kind(),
            PlanNodeKind::Punctuation { opening: false, text, placement: PunctPlacement::Plain }
                if text.chars().all(|c| matches!(c, ')' | '」' | '』' | ']'))))
}

fn is_spelled_out(nodes: &[PlanNode], index: usize, end: usize) -> bool {
    [index.checked_sub(1), Some(end)].into_iter().flatten().any(|at| {
        nodes.get(at).is_some_and(|node| {
            matches!(node.kind(), PlanNodeKind::Punctuation { text, .. } if text.contains('·')
                || text.contains('・'))
        })
    })
}

fn describe_lone_run(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
    end: usize,
    (start_token, end_token): (usize, usize),
) -> LoneRun {
    let tokens = cx.line.tokens();
    let contiguous =
        nodes[index..end].windows(2).all(|pair| nodes_abut(&pair[0], &pair[1]));
    let surface = joined_surface(&tokens[start_token..end_token]).into_owned();
    let has_keep = tokens[start_token..end_token]
        .iter()
        .any(|t| {
            let trimmed = t.surface.trim_matches(|c| matches!(c, 'ー' | 'っ' | 'ッ'));
            semantic_class::has_sym(t.surface.sym(), SemClass::LonekanaKeep)
                || semantic_class::has(trimmed, SemClass::LonekanaKeep)
        });
    let needs_stutter = semantic_class::has(surface.as_str(), SemClass::LonekanaStutterOnly);
    let stutter = stutter_like(cx, start_token, end_token, &surface)
        || name_stutter(tokens, nodes, end, &surface)
        || (needs_stutter && sound_before(tokens, nodes, index));
    let bracketed = is_closing_bracket_after_opening(nodes, index, end);
    let spelled = is_spelled_out(nodes, index, end);
    let special = if contiguous && !stutter && !bracketed && !spelled {
        classify(&surface)
    } else {
        None
    };
    LoneRun { index, end, start_token, end_token, surface, contiguous, has_keep, needs_stutter, stutter, special }
}

fn lone_special_reading(
    cx: &ResolveCx,
    run: &LoneRun,
    kind: Lone,
    content: bool,
) -> (&'static str, &'static str) {
    let (tokens, line) = (cx.line.tokens(), cx.line);
    let (start_token, end_token) = (run.start_token, run.end_token);
    let raw: String = (start_token..end_token)
        .filter_map(|at| line.source_text(at))
        .collect();
    let stretched = raw != "な"
        || tokens.get(end_token)
            .is_some_and(|t| t.surface.starts_with(is_long_mark));
    match (kind, content) {
        (Lone::NaParticle, false) if stretched => ("있지", "lex.lone_particle_call"),
        (Lone::NaParticle, false) => ("뭐", "lex.lone_particle_what"),
        (Lone::Particle, false) if run.surface.starts_with('わ') => ("", ""),
        (Lone::NaParticle | Lone::Particle, _) => ("", "lex.lone_particle_drop"),
        (Lone::Copula | Lone::Nda, true) => ("", "lex.lone_particle_drop"),
        (Lone::Copula | Lone::Nda, false) => ("", ""),
    }
}

fn is_comma_node(node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. }
        if is_comma_surface(text))
}

fn dropped_particle_comma(nodes: &[PlanNode], index: usize, content: bool) -> Option<usize> {
    if !content {
        nodes.get(index + 1).filter(|node| is_comma_node(node)).map(|_| index + 1)
    } else if index > 0
        && is_comma_node(&nodes[index - 1])
        && nodes.get(index + 1).is_none_or(|next| {
            matches!(next.kind(), PlanNodeKind::Punctuation { text, .. }
                if text.chars().any(|c| SENTENCE_END_MARKS.contains(&c)))
        })
    {
        Some(index - 1)
    } else {
        None
    }
}

fn erase_dropped_particle_neighbors(cx: &ResolveCx, nodes: &mut [PlanNode], index: usize, content: bool) {
    if let Some(target) = dropped_particle_comma(nodes, index, content) {
        if let PlanNodeKind::Punctuation { text, .. } = nodes[target].kind() {
            cx.plan_punct_drops(text, PunctReason::LoneParticle);
        }
        nodes[target].set_kind(PlanNodeKind::Layout(String::new()));
    }
    if content
        && index > 0
        && nodes.get(index + 1).is_none()
        && matches!(nodes[index - 1].kind(), PlanNodeKind::Layout(s) if !s.is_empty()
            && s.trim().is_empty())
    {
        nodes[index - 1].set_kind(PlanNodeKind::Layout(String::new()));
    }
}

fn merge_special_lone(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, run: &LoneRun, kind: Lone) -> bool {
    let (index, end) = (run.index, run.end);
    let content = has_content_before(nodes, index);
    let (text, rule_id) = lone_special_reading(cx, run, kind, content);
    if rule_id.is_empty() {
        return false;
    }
    let span = crate::transfer::normalize::NormalizedSpan::new(run.start_token, run.end_token);
    let kind = if text.is_empty() {
        PlanNodeKind::Layout(String::new())
    } else {
        PlanNodeKind::word(text)
    };
    let merged = PlanNode::plain_over_tokens(span, kind, rule_id, NodeTag::LoneKana);
    sentence_idiom::replace_merged(nodes, index..end, merged);
    if text.is_empty() {
        erase_dropped_particle_neighbors(cx, nodes, index, content);
    }
    true
}

fn transliterates_as_kana_sound(cx: &ResolveCx, run: &LoneRun) -> Option<String> {
    let tokens = cx.line.tokens();
    let surface = &run.surface;
    let ya_interjection = surface.starts_with('や')
        && surface.chars().skip(1).all(|c| matches!(c, 'ぁ' | 'あ' | 'っ' | 'ー'));
    let particle_start = !run.stutter
        && !ya_interjection
        && tokens[run.start_token].is(pos::PARTICLE)
        && !tokens[run.start_token].is(pos::FINAL_PARTICLE);
    let nda_tail = matches!(run.special, Some(Lone::Nda));
    if run.contiguous && !run.has_keep && !particle_start && !nda_tail && (!run.needs_stutter || run.stutter)
        && eligible(surface)
    {
        return kana::transliterate_kana(surface);
    }
    None
}

pub(super) fn asks_about_the_quote(cx: &ResolveCx, nodes: &[PlanNode], index: usize) -> bool {
    let closes = index.checked_sub(1).is_some_and(|at| {
        matches!(nodes[at].kind(), PlanNodeKind::Punctuation { opening: false, text, .. }
            if text.contains(['」', '』', '”', '’']))
            && nodes_abut(&nodes[at], &nodes[index])
    });
    closes
        && token_start(&nodes[index]).is_some_and(|at| {
            let particle = &cx.line.tokens()[at];
            particle.is(pos::PARTICLE)
                && particle.lemma_untagged() == ASKING_PARTICLE
                && !stutter_like(cx, at, at + 1, &particle.surface)
        })
}

fn lone_step(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, index: usize) -> usize {
    if !is_unknown_node(&nodes[index]) || (index > 0 && !is_boundary(&nodes[index - 1])) {
        return index + 1;
    }
    let mut end = index;
    while end < nodes.len() && is_unknown_node(&nodes[end]) {
        end += 1;
    }
    if end < nodes.len() && !is_boundary(&nodes[end]) {
        return end;
    }
    let Some((start_token, end_token)) = run_token_span(nodes, index, end) else {
        return end;
    };
    let run = describe_lone_run(cx, nodes, index, end, (start_token, end_token));
    if let Some(kind) = run.special
        && merge_special_lone(cx, nodes, &run, kind)
    {
        return index + 1;
    }
    if asks_about_the_quote(cx, nodes, index) {
        return end;
    }
    let Some(korean) = transliterates_as_kana_sound(cx, &run) else {
        return end;
    };
    let span = crate::transfer::normalize::NormalizedSpan::new(start_token, end_token);
    let kind = PlanNodeKind::word(korean);
    let merged = PlanNode::plain_over_tokens(span, kind, KANA_RULE.0, KANA_RULE.1);
    sentence_idiom::replace_merged(nodes, index..end, merged);
    index + 1
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let mut index = 0;
    while index < nodes.len() {
        index = lone_step(cx, nodes, index);
    }
}

pub(super) fn kana_surface_borrowed<'t>(tokens: &'t [Token], node: &PlanNode) -> Option<Cow<'t, str>> {
    let (start, end) = (token_start(node)?, token_end(node)?);
    let pieces = tokens.get(start..end)?;
    let mut chars = pieces.iter().flat_map(|t| t.surface.chars()).peekable();
    let all_kana = chars.peek().is_some()
        && chars.all(|c| is_kana_or_iteration_or_long_vowel_mark(c) || matches!(c, 'っ' | 'ッ'));
    if !all_kana {
        return None;
    }
    Some(joined_surface(pieces))
}

pub(super) fn kana_surface(tokens: &[Token], node: &PlanNode) -> Option<String> {
    kana_surface_borrowed(tokens, node).map(Cow::into_owned)
}

fn kana_only_tokens(cx: &ResolveCx, node: &PlanNode) -> bool {
    let (Some(start), Some(end)) = (token_start(node), token_end(node)) else {
        return false;
    };
    let Some(span) = cx.line.tokens().get(start..end) else {
        return false;
    };
    start < end
        && span.iter().all(|t| t.surface.chars().all(|c| is_kana_or_iteration_or_long_vowel_mark(c)
            || matches!(c, 'っ' | 'ッ')))
}

fn eligible(surface: &str) -> bool {
    if surface.is_empty() || !surface.chars().all(|c| is_kana_or_iteration_or_long_vowel_mark(c)
        || matches!(c, 'っ' | 'ッ')) {
        return false;
    }
    let small = |c: char| matches!(c,
        'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゃ' | 'ゅ' | 'ょ' | 'ゎ'
            | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ャ' | 'ュ' | 'ョ' | 'ヮ' | 'っ' | 'ッ' | 'ー');
    let count = surface.chars().filter(|c| !small(*c)).count();
    if count == 0 || count > 3 {
        return false;
    }
    let core: String = surface.chars().filter(|c| !matches!(c, 'ー' | 'っ' | 'ッ')).collect();
    !semantic_class::has(core.as_str(), SemClass::LonekanaKeep)
        && !semantic_class::has(surface, SemClass::LonekanaKeep)
}
