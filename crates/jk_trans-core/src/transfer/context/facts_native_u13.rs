use std::borrow::Cow;

use super::facts::{BoolFact, ContextSegNative, FactData};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::token::joined_surface;

fn span_text<'a>(tokens: &'a [Token], segment: &Bunsetsu) -> Cow<'a, str> {
    joined_surface(&tokens[segment.span.start..segment.span.end])
}

fn orphan_no_chain_here(env: &FactData, at: usize) -> bool {
    orphan_no_follows(env.tokens, env.segments, at)
        && orphan_tail_target(env.tokens, env.segments, at)
            .is_some_and(|(target, _)| orphan_no_chain(env.tokens, target).is_some())
}

fn name_symbol_follows(env: &FactData, at: usize) -> bool {
    next_is_name_symbol(
        env.tokens,
        env.origins,
        &env.segments[at],
        env.segments.get(at + 1),
        env.segments.get(at + 2),
    )
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let segment = &env.segments[at];
    match native {
        ContextSegNative::PolarWordInSpan => polar_and_demo_hits(&span_text(env.tokens, segment)).0,
        ContextSegNative::DemoDegreeWordInSpan => polar_and_demo_hits(&span_text(env.tokens, segment)).1,
        ContextSegNative::SymbolSentenceEnd => env.symbols[at].intersects(SymbolMask::HAS_SENTENCE_END),
        ContextSegNative::OrphanNoFollowsHere => orphan_no_follows(env.tokens, env.segments, at),
        ContextSegNative::OrphanNoChainHere => orphan_no_chain_here(env, at),
        ContextSegNative::EndsPoliteTerminal => ends_with_polite_terminal(env.tokens, segment),
        ContextSegNative::RuleOrphanFunction => segment.rule_id == SegRule::OrphanFunction,
        ContextSegNative::NameSymbolFollows => name_symbol_follows(env, at),
        _ => unreachable!("not a u13 native"),
    }
}

impl<'a> grammar::PreviousCues<'a> {
    pub fn previous_ni_content(&self) -> Option<&'a [Token]> {
        let (env, index) = self.lazy.env_and_index()?;
        let previous = &env.segments[index.checked_sub(1)?];
        self.lazy
            .get(BoolFact::PREVIOUS_NI_CONTENT_PRESENT)
            .then(|| &env.tokens[previous.content.start..previous.content.end])
    }

    pub fn force_previous_degree_demo(&mut self, value: bool) {
        self.lazy.force(BoolFact::PREVIOUS_DEGREE_DEMO, value);
    }
}
