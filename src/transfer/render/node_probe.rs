use crate::token::pos;
use crate::transfer::surface_marks::node_writes_long_mark;
use super::*;

pub(super) struct NodeMarks {
    pub(super) skipped_interjection: bool,
    pub(super) old_man_ja: bool,
    pub(super) spoken_drops_genitive: bool,
}

pub(super) struct NodeProbe<'a> {
    pub(super) removed: Option<&'a BoundaryEvent>,
    pub(super) edges: Option<(&'a str, &'a str)>,
    pub(super) marks: NodeMarks,
    pub(super) is_content_node: bool,
    pub(super) kana_tail_eligibility: Option<bool>,
    pub(super) source_range: Option<(usize, usize)>,
    pub(super) writes_long_mark: bool,
}

impl<'a> NodeProbe<'a> {
    pub(super) fn of(line: Line<'a>, node: &PlanNode) -> Self {
        let tokens = line.tokens();
        let removed = removed_event(line, node);
        let edges = node_edge_surfaces(line, node, removed);
        let is_kana_tail_node = matches!(node.kind(), PlanNodeKind::KanaTail(_));
        let kana_tail_eligibility =
            (!is_kana_tail_node).then(|| node_ends_with_interjection_or_transliteration(tokens, node, removed));
        let marks = node_marks(tokens, node, removed);
        let is_content_node = !marks.skipped_interjection
            && matches!(
                node.kind(),
                PlanNodeKind::Word { .. }
                    | PlanNodeKind::Nominal(_)
                    | PlanNodeKind::Predicate(_)
                    | PlanNodeKind::QuotedJosa { .. }
            );
        let source_range = node_source_range(node, line, removed);
        let writes_long_mark = node_writes_long_mark_at_end(tokens, node, removed);
        Self { removed, edges, marks, is_content_node, kana_tail_eligibility, source_range, writes_long_mark }
    }
}

fn node_writes_long_mark_at_end(tokens: &[Token], node: &PlanNode, event: Option<&BoundaryEvent>) -> bool {
    match &node.origin {
        PlanOrigin::Tokens(span) if event.is_none() => node_writes_long_mark(tokens, span.start, span.end),
        _ => false,
    }
}

pub(super) fn sokuon_stands_alone(tokens: &[Token], origin: &PlanOrigin) -> bool {
    match origin {
        PlanOrigin::Tokens(span) => tokens
            .get(span.end)
            .is_none_or(|next| next.is_slot() || crate::transfer::phrase::is_punctuation(next)),
        PlanOrigin::Residual(_) => false,
    }
}

pub(super) fn particle_follows_ellipsis(tokens: &[Token], origin: &PlanOrigin) -> bool {
    match origin {
        PlanOrigin::Tokens(span) if span.start < span.end => {
            let mut next = span.end;
            while next < tokens.len()
                && tokens[next].surface.chars().all(|c| matches!(c, '…' | '.' | '⋯' | '・'))
            {
                next += 1;
            }
            next > span.end && next < tokens.len() && tokens[next].is(pos::FINAL_PARTICLE)
        }
        _ => false,
    }
}

fn removed_event<'a>(line: Line<'a>, node: &PlanNode) -> Option<&'a BoundaryEvent> {
    line.origins().event(node.event?)
}

fn node_edge_surfaces<'a>(
    line: Line<'a>,
    node: &PlanNode,
    event: Option<&'a BoundaryEvent>,
) -> Option<(&'a str, &'a str)> {
    let PlanOrigin::Tokens(span) = &node.origin else {
        return None;
    };
    if span.is_empty() {
        return event.map(|event| (event.presentation.surface_text(), event.presentation.surface_text()));
    }
    let tokens = line.tokens();
    let token_edges = (tokens[span.start].surface.as_ref(), tokens[span.end - 1].surface.as_ref());
    let Some(event) = event else {
        return Some(token_edges);
    };
    let surface = event.presentation.surface_text();
    assert_eq!(
        (surface, surface),
        token_edges,
        "removed node {}..{} and its event differ in surface: {}",
        span.start,
        span.end,
        line.document().original_source()
    );
    Some((surface, surface))
}

fn node_marks(tokens: &[Token], node: &PlanNode, event: Option<&BoundaryEvent>) -> NodeMarks {
    let spoken_drops_genitive =
        matches!(node.kind(), PlanNodeKind::Nominal(chain) if chain.spoken_drops_genitive);
    let from_tokens = match &node.origin {
        PlanOrigin::Tokens(span) if !span.is_empty() => NodeMarks {
            skipped_interjection: tokens[span.start].mark.stutter == Some(StutterMark::InterjectionSkip),
            old_man_ja: tokens[span.start..span.end].iter().any(|t| t.mark.retag == Some(RetagMark::OldManJa)),
            spoken_drops_genitive,
        },
        _ => NodeMarks { skipped_interjection: false, old_man_ja: false, spoken_drops_genitive },
    };
    let Some(event) = event else {
        return from_tokens;
    };
    let from_event = NodeMarks {
        skipped_interjection: event.annotations.stutter == Some(StutterMark::InterjectionSkip),
        old_man_ja: event.annotations.retag == Some(RetagMark::OldManJa),
        spoken_drops_genitive,
    };
    let event_stands_alone = matches!(&node.origin, PlanOrigin::Tokens(span) if span.is_empty());
    assert!(
        event_stands_alone
            || (from_event.skipped_interjection == from_tokens.skipped_interjection
                && from_event.old_man_ja == from_tokens.old_man_ja),
        "removed node and its event differ in marks at {:?}",
        node.origin
    );
    from_event
}

pub(super) fn present_in_place(kind: &mut PlanNodeKind, event: Option<&BoundaryEvent>, line: Line) {
    let Some(event) = event else {
        return;
    };
    let presented = RemovedNode::presenting(&event.presentation).kind;
    let same = match (&*kind, &presented) {
        (PlanNodeKind::Layout(left), PlanNodeKind::Layout(right)) => left == right,
        (
            PlanNodeKind::Punctuation {
                text: left,
                opening: left_opening,
                placement: left_placement,
            },
            PlanNodeKind::Punctuation {
                text: right,
                opening: right_opening,
                placement: right_placement,
            },
        ) => left == right && left_opening == right_opening && left_placement == right_placement,
        _ => false,
    };
    assert!(same, "removed node and its event present differently: {}", line.document().original_source());
    *kind = presented;
}

fn node_source_range(node: &PlanNode, line: Line, event: Option<&BoundaryEvent>) -> Option<(usize, usize)> {
    let from_origin = match &node.origin {
        PlanOrigin::Tokens(span) if span.start < span.end => {
            Some((line.source_start(span.start), line.source_end(span.end - 1)))
        }
        PlanOrigin::Residual(range) => Some((range.start, range.end)),
        _ => None,
    };
    let Some(event) = event else {
        return from_origin;
    };
    let from_event = line.origins().event_source_range(event);
    assert!(
        from_origin.is_none() || from_origin == Some(from_event),
        "removed node and its event differ in source range: {}",
        line.document().original_source()
    );
    Some(from_event)
}

pub(super) fn node_starts_with_plural_suffix(tokens: &[Token], node: &PlanNode) -> bool {
    let PlanOrigin::Tokens(span) = &node.origin else {
        return false;
    };
    matches!(node.kind(), PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_))
        && !span.is_empty()
        && span.start > 0
        && tokens[span.start].is(pos::SUFFIX)
        && tokens[span.start].lemma.as_ref() == "達"
        && ![pos::VERB_GENERAL, pos::ADJECTIVE, pos::AUX_VERB]
            .iter()
            .any(|&class| tokens[span.start - 1].is(class))
}

pub(super) fn node_continues_sound_chunk(line: Line, node: &PlanNode) -> bool {
    let PlanOrigin::Tokens(span) = &node.origin else {
        return false;
    };
    node.event.is_none() && continues_sound_chunk(line, span.start..span.end)
}

fn node_ends_with_interjection_or_transliteration(
    tokens: &[Token],
    node: &PlanNode,
    event: Option<&BoundaryEvent>,
) -> bool {
    let from_tokens = tokens_end_with_interjection_or_transliteration(tokens, node);
    if event.is_some() {
        assert!(!from_tokens, "a removed node cannot end with an interjection or a transliteration");
        return false;
    }
    from_tokens
}

fn tokens_end_with_interjection_or_transliteration(tokens: &[Token], node: &PlanNode) -> bool {
    let PlanOrigin::Tokens(span) = &node.origin else {
        return false;
    };
    if span.is_empty() {
        return false;
    }
    if tokens[span.end - 1].is(pos::INTERJECTION) {
        return true;
    }
    match node.kind() {
        PlanNodeKind::Word { .. } => node.tag() == NodeTag::KanaTransliterate,
        PlanNodeKind::Nominal(chain) => chain
            .words
            .last()
            .is_some_and(|word| word.kind == grammar::nominal_chain::WordKind::KanaTransliterate),
        _ => false,
    }
}
