use super::ResolveCx;
use crate::token::Token;
use crate::transfer::sentence_idiom;
use crate::transfer::{PlanNode, PlanOrigin};

pub(super) fn token_start(node: &PlanNode) -> Option<usize> {
    sentence_idiom::touch_range(node).map(|(start, _)| start)
}

pub(super) fn token_end(node: &PlanNode) -> Option<usize> {
    sentence_idiom::touch_range(node).map(|(_, end)| end)
}

pub(super) fn last_token<'a>(tokens: &'a [Token], node: &PlanNode) -> Option<&'a Token> {
    token_end(node).and_then(|end| tokens.get(end.checked_sub(1)?))
}

pub(super) fn run_token_span(nodes: &[PlanNode], first: usize, end: usize) -> Option<(usize, usize)> {
    token_start(&nodes[first]).zip(token_end(&nodes[end - 1]))
}

pub(super) fn nodes_abut(before: &PlanNode, after: &PlanNode) -> bool {
    token_end(before).is_some() && token_end(before) == token_start(after)
}

pub(super) fn adjoins(cx: &ResolveCx, before: &PlanNode, after: &PlanNode) -> bool {
    match (&before.origin, &after.origin) {
        (PlanOrigin::Tokens(before), PlanOrigin::Tokens(after)) => cx.line.adjoins(before, after),
        _ => false,
    }
}
