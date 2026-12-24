use super::*;

fn is_stretched_na(cx: &ResolveCx, node: &PlanNode) -> bool {
    is_unknown_node(node)
        && node.effect == NodeEffect::Plain
        && kana_surface(cx.line.tokens(), node).as_deref() == Some("な")
        && source_text(cx, node) != "な"
}

fn is_short_kana_word(cx: &ResolveCx, word: &PlanNode) -> bool {
    token_start(word).and_then(|at| cx.line.tokens().get(at)).is_some_and(|t| {
        !t.is(pos::PRONOUN)
            && t.surface.chars().count() <= 2
            && t.surface.chars().all(|c| is_kana_or_iteration_or_long_vowel_mark(c)
                || matches!(c, 'っ' | 'ッ'))
    })
}

fn stretch_continues_into(cx: &ResolveCx, call: &PlanNode, word: &PlanNode) -> bool {
    let vowel_stretch = source_text(cx, call).ends_with(['ぁ', 'あ']);
    vowel_stretch && source_text(cx, word).starts_with(['ぁ', 'あ'])
}

fn is_bare_na_fragment(cx: &ResolveCx, node: &PlanNode) -> bool {
    is_unknown_node(node)
        && kana_surface(cx.line.tokens(), node).as_deref() == Some("な")
        && source_text(cx, node) == "な"
}

fn bare_na_fragments_in_sentence_head(
    cx: &ResolveCx,
    nodes: &[PlanNode],
    index: usize,
) -> Vec<usize> {
    let ends_sentence = |node: &PlanNode| {
        matches!(node.kind(), PlanNodeKind::Punctuation { text, opening, .. }
            if *opening
                || text.chars().any(|c| matches!(c, '。' | '!' | '?' | '」' | '』')))
    };
    (0..index)
        .rev()
        .take_while(|&at| !ends_sentence(&nodes[at]))
        .filter(|&at| is_bare_na_fragment(cx, &nodes[at]))
        .collect()
}

pub(in crate::transfer::resolve) fn apply_call_before_word(
    cx: &ResolveCx,
    nodes: &mut [PlanNode],
) {
    let mut index = 0;
    while index < nodes.len() {
        let stutter_aside =
            |node: &PlanNode| node.tag().is_stutter() || is_bare_na_fragment(cx, node);
        if !is_stretched_na(cx, &nodes[index])
            || has_content_before_skipping(nodes, index, stutter_aside)
        {
            index += 1;
            continue;
        }
        let fragments_before = bare_na_fragments_in_sentence_head(cx, nodes, index);
        let mut end = index + 1;
        while end < nodes.len()
            && is_stretched_na(cx, &nodes[end])
            && nodes_abut(&nodes[end - 1], &nodes[end])
        {
            end += 1;
        }
        let word_follows = nodes.get(end).is_some_and(|word| {
            names_content_word(word)
                && !is_short_kana_word(cx, word)
                && !stretch_continues_into(cx, &nodes[end - 1], word)
        });
        if word_follows {
            for &at in &fragments_before {
                nodes[at].rewrite(PlanNodeKind::word("있"), "lex.lone_particle_call", NodeTag::LoneKana);
            }
            for node in &mut nodes[index..end] {
                node.rewrite(PlanNodeKind::word("있지"), "lex.lone_particle_call", NodeTag::LoneKana);
            }
        }
        index = end;
    }
}
