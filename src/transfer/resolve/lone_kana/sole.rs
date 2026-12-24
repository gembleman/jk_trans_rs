use super::*;
use crate::transfer::table_eval::UniqueIndex;
use crate::transfer::table_eval::static_tables::{LONE_SOLE_REF, LoneSoleRow};
use jk_trans_rules_ir::table_ir::fixed::Realization;
use std::sync::LazyLock;

static SOLE_INDEX: LazyLock<UniqueIndex<LoneSoleRow>> = LazyLock::new(|| UniqueIndex::of(LONE_SOLE_REF));

fn sole_korean(surface: &str) -> Option<&'static str> {
    match SOLE_INDEX.get(surface)?.out() {
        Realization::Word(korean) => Some(korean),
        _ => None,
    }
}

fn strip_stretch(surface: &str) -> String {
    let mut core: Vec<char> = kana::kana_to_hiragana(surface).chars().collect();
    while core.len() > 1 && core[core.len() - 1] != 'っ'
        && STRETCH_MARKS.contains(&core[core.len() - 1]) {
        core.pop();
    }
    core.into_iter().collect()
}

fn is_sole_rest(node: &PlanNode) -> bool {
    matches!(node.kind(), PlanNodeKind::Punctuation { .. } | PlanNodeKind::Layout(_))
        || node.tag() == NodeTag::KanaTail
}

pub(in crate::transfer::resolve) fn apply_sole_function(cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
    let tokens = cx.line.tokens();
    let Some(first) = nodes.iter().position(is_unknown_node) else {
        return;
    };
    let end = first + nodes[first..].iter().take_while(|node| is_unknown_node(node)).count();
    let stutter_head = |node: &PlanNode| node.tag().is_stutter();
    if !nodes[..first].iter().all(|node| is_sole_rest(node) || stutter_head(node))
        || !nodes[end..].iter().all(is_sole_rest)
    {
        return;
    }
    let pieces: Option<Vec<String>> = nodes[first..end].iter().map(|node| kana_surface(tokens,
        node)).collect();
    let Some(pieces) = pieces else {
        return;
    };
    let Some((start_token, end_token)) = run_token_span(nodes, first, end) else {
        return;
    };
    let document = cx.line.document();
    let raw_tail = document.original_tail_after(cx.line.source_end(end_token - 1));
    let spoken_tail: String =
        raw_tail.chars().filter(|c| !c.is_ascii_punctuation()
            && !SOLE_SYMBOLS.contains(c)).collect();
    let spoken_tail = if spoken_tail == "っと" || raw_tail.starts_with('っ') {
        spoken_tail
    } else {
        spoken_tail.replace('っ', "")
    };
    let surface = strip_stretch(&pieces.concat());
    let Some(korean) = sole_korean(&format!("{surface}{spoken_tail}")) else {
        return;
    };
    let head = korean.chars().next().map(String::from).unwrap_or_default();
    let first_kana = surface.chars().next().map(String::from);
    for node in nodes[..first].iter_mut().filter(|node| stutter_head(node)) {
        let same_start = kana_surface(tokens,
            node).map(|s| kana::kana_to_hiragana(&s)) == first_kana;
        if same_start {
            node.rewrite(PlanNodeKind::word(head.clone()), SOLE_RULE, NodeTag::LoneKana);
        }
    }
    let span = crate::transfer::normalize::NormalizedSpan::new(start_token, end_token);
    let kind = PlanNodeKind::word(korean);
    let merged = PlanNode::plain_over_tokens(span, kind, SOLE_RULE, NodeTag::LoneKana);
    sentence_idiom::replace_merged(nodes, first..end, merged);
}

const SOLE_RULE: &str = "lex.lone_sole";

const SOLE_SYMBOLS: &[char] = &['―', '…', '、', '。', '・', 'ー', '〜', '！', '？', '「', '」', '～'];
