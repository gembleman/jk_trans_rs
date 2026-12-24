use super::*;
use crate::transfer::grammar::{DarouQuoteSite, darou_quote_widened};

const RULE_TO_QUOTE: &str = "chain.darou_to_quote";
const RULE_QUOTE_WIDENED: &str = "chain.darou_quote_widened";

fn done(state: &ChainState, inflection: Inflection, end: usize, label: &'static str) -> Proposal {
    Proposal::Done(state.stem.clone(), inflection, vec![Note::new(state.cursor, end, label)])
}

pub fn to_quote_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let next = &input.ctx.next;
    let conn = darou_to_connective(
        next.ends_bare(),
        next.sentence.concessive_cue,
        next.quote.darou_pair_follows(),
        next.quote_verb_governs().is_some(),
        next.quote.quote_after_break(),
    )?;
    Some(done(state, state.inflection(conn, RULE_TO_QUOTE), state.cursor + 2, "DarouToQuote"))
}

pub fn quote_widened_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let tail = input.tokens.get(state.cursor + 1..)?;
    let site = DarouQuoteSite { sentence_final: input.closes_or_bracket(), ..input.ctx.next.darou_quote_site() };
    let ending = darou_quote_widened(tail, site)?;
    let inflection = state.inflection(ending, RULE_QUOTE_WIDENED).with_polite(state.polite);
    Some(done(state, inflection, input.tokens.len(), "DarouQuoteWidened"))
}
