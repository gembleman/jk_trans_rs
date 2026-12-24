use super::*;
use jk_trans_rules_ir::char_class::is_hiragana;
use std::borrow::Cow;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SoundRole {
    Sound,
    Target,
    Other,
}

fn node_korean(node: &PlanNode) -> Option<&str> {
    if node.effect != NodeEffect::Plain {
        return None;
    }
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text.as_str()),
        PlanNodeKind::Nominal(chain)
            if chain.particles.is_empty() && chain.tail == NominalTail::None
                && chain.words.len() == 1 =>
        {
            Some(chain.words[0].korean.as_str())
        }
        _ => None,
    }
}

fn is_stretch_mark(c: char) -> bool {
    matches!(c, 'ー' | 'っ' | 'ッ')
}

fn without_stretch_marks(surface: &str) -> Cow<'_, str> {
    if surface.contains(is_stretch_mark) {
        Cow::Owned(surface.chars().filter(|c| !is_stretch_mark(*c)).collect())
    } else {
        Cow::Borrowed(surface)
    }
}

fn same_ignoring_whitespace(a: &str, b: &str) -> bool {
    a.chars().filter(|c| !c.is_whitespace()).eq(b.chars().filter(|c| !c.is_whitespace()))
}

fn starts_function_word(first: &Token, core: &str) -> bool {
    first.is(pos::PREFIX)
        || first.is(pos::CONJUNCTION)
        || first.is(pos::SUFFIX)
        || first.is(pos::VERB)
        || (first.is(pos::AUX_VERB)
            && semantic_class::has_base(&first.lemma, SemClass::LonekanaSoundAuxLemma))
        || first.is(pos::PRONOUN)
        || first.is(pos::ADNOMINAL)
        || semantic_class::has(
            kana::kana_to_hiragana(core).as_str(),
            SemClass::LonekanaFunctionLike,
        )
}

fn is_kept_word(first: &Token, surface: &str) -> bool {
    let core = without_stretch_marks(surface);
    starts_function_word(first, &core)
        || semantic_class::has(surface, SemClass::LonekanaKeep)
        || semantic_class::has(&core, SemClass::LonekanaKeep)
}

fn is_transliteration_target(first: &Token, surface: &str) -> bool {
    let particle = first.is(pos::PARTICLE) && !first.is(pos::FINAL_PARTICLE);
    eligible(surface)
        && !particle
        && !is_kept_word(first, surface)
        && !semantic_class::has(surface, SemClass::LonekanaStutterOnly)
        && kana::transliterate_kana(surface).is_some()
}

fn is_sound_like(tokens: &[Token], node: &PlanNode, surface: &str) -> bool {
    let (start, end) = (token_start(node).unwrap_or(0), token_end(node).unwrap_or(0));
    surface.chars().all(|c| is_hiragana(c) || c == 'ー')
        || tokens[start..end].iter().all(|t| t.is(pos::ADVERB) || t.is(pos::INTERJECTION))
}

fn transliterates_to(surface: &str, korean: &str) -> bool {
    kana::transliterate_kana(surface).is_some_and(|k| same_ignoring_whitespace(&k, korean))
}

fn transliterates_ignoring_stretch(surface: &str, korean: &str) -> bool {
    if transliterates_to(surface, korean) {
        return true;
    }
    let stripped = without_stretch_marks(surface);
    !stripped.is_empty() && transliterates_to(&stripped, korean)
}

pub(super) fn sound_role(tokens: &[Token], node: &PlanNode) -> SoundRole {
    let (Some(surface), Some(korean)) = (kana_surface_borrowed(tokens, node), node_korean(node)) else {
        return SoundRole::Other;
    };
    if is_unknown_node(node) {
        let first = &tokens[token_start(node).unwrap_or(0)];
        if is_transliteration_target(first, &surface) {
            SoundRole::Target
        } else {
            SoundRole::Other
        }
    } else if is_sound_like(tokens, node, &surface)
        && !korean.chars().all(char::is_whitespace)
        && transliterates_ignoring_stretch(&surface, korean)
    {
        SoundRole::Sound
    } else {
        SoundRole::Other
    }
}

pub(in crate::transfer::resolve) fn attach_to_sound(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let tokens = cx.line.tokens();
    let roles: Vec<SoundRole> = nodes.iter().map(|node| sound_role(tokens, node)).collect();
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut index = 0;
    while index < nodes.len() {
        if roles[index] == SoundRole::Other {
            index += 1;
            continue;
        }
        let mut end = index + 1;
        while end < nodes.len()
            && roles[end] != SoundRole::Other
            && nodes_abut(&nodes[end - 1], &nodes[end])
        {
            end += 1;
        }
        let mut start = index;
        let glued_before = start > 0 && nodes_abut(&nodes[start - 1], &nodes[start])
            && !is_boundary(&nodes[start - 1]);
        if glued_before {
            while start < end && roles[start] == SoundRole::Target {
                start += 1;
            }
        }
        if start < end
            && roles[start..end].contains(&SoundRole::Target)
            && roles[start..end].contains(&SoundRole::Sound)
        {
            groups.push((start, end));
        }
        index = end;
    }
    for &(start, end) in groups.iter().rev() {
        let mut text = String::new();
        for at in start..end {
            if roles[at] == SoundRole::Target {
                let surface = kana_surface(tokens, &nodes[at]).unwrap_or_default();
                text.push_str(&kana::transliterate_kana(&surface).unwrap_or_default());
            } else {
                text.extend(node_korean(&nodes[at]).unwrap_or_default().chars().filter(|c|
                    !c.is_whitespace()));
            }
        }
        let Some((first, last)) = run_token_span(nodes, start, end) else {
            continue;
        };
        let span = crate::transfer::normalize::NormalizedSpan::new(first, last);
        let kind = PlanNodeKind::word(text);
        let merged = PlanNode::plain_over_tokens(span, kind, KANA_RULE.0, KANA_RULE.1);
        sentence_idiom::replace_merged(nodes, start..end, merged);
    }
}
