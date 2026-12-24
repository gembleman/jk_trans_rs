use super::ResolveCx;
use super::function_passes::{Before, LONE_QUOTE_CLASSES, orphan_before};
use super::{last_token, token_end, token_start};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::grammar::nominal_chain::WordKind;
use crate::transfer::inflection::Inflection;
use crate::transfer::ir::{Frame, ModalKind};
use crate::transfer::sentence_idiom;
use crate::transfer::{NodeEffect, NodeTag, PlanNode, PlanNodeKind};

pub(super) fn negative_adjective_node<'a>(cx: &'a ResolveCx, node: &PlanNode) -> Option<&'a Token> {
    let (start, end) = token_start(node).zip(token_end(node))?;
    let token = cx.line.tokens().get(start)?;
    (node.effect == NodeEffect::Plain && end == start + 1 && is_negative_adjective(token)).then_some(token)
}

pub(super) fn is_negative_adjective(token: &Token) -> bool {
    token.is(pos::ADJECTIVE) && semantic_class::has_untagged(&token.lemma, SemClass::NonexistenceAdjective)
}

pub(super) fn lone_function_token<'a>(cx: &'a ResolveCx, node: &PlanNode) -> Option<&'a Token> {
    let text = node.unknown_word_text()?;
    let (start, end) = sentence_idiom::occupied_span(node)?;
    let token = cx.line.tokens().get(start)?;
    (node.effect == NodeEffect::Plain
        && end == start + 1
        && text == token.surface.as_ref())
    .then_some(token)
}

pub(super) fn reads_as_reminder(inflection: &Inflection) -> bool {
    inflection.frames().iter().any(|frame| matches!(frame, Frame::Modal(ModalKind::Reminder)))
}

pub(super) fn has_relation(inflection: &Inflection) -> bool {
    inflection.frames().iter().any(|frame| matches!(frame, Frame::Relation(_)))
}

pub(super) fn is_sound_fragment(next: &Token) -> bool {
    next.surface.starts_with(['っ', 'ッ', 'ー', 'ぃ'])
}

pub(super) fn is_quote_verb(next: &Token) -> bool {
    semantic_class::has_any(next.lemma_base(), &LONE_QUOTE_CLASSES)
        || semantic_class::has_any_sym(next.surface.sym(), &LONE_QUOTE_CLASSES)
}

pub(super) fn plain_noun_before(cx: &ResolveCx, previous: &PlanNode, particle: &str) -> bool {
    if previous.effect != NodeEffect::Plain || !matches!(orphan_before(cx.line.tokens(), previous), Some(Before::Noun)) {
        return false;
    }
    let Some(last) = last_token(cx.line.tokens(), previous) else {
        return false;
    };
    if !(last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::SUFFIX)) {
        return false;
    }
    let transliterated = previous.tag() == NodeTag::KanaTransliterate
        || matches!(previous.kind(), PlanNodeKind::Nominal(chain)
            if chain.words.last().is_some_and(|word| word.kind == WordKind::KanaTransliterate));
    if transliterated {
        let (Some(start), Some(end)) = (token_start(previous), token_end(previous)) else {
            return false;
        };
        let kana: usize = cx.line.tokens()[start..end].iter().map(|t| t.surface.chars().count()).sum();
        if kana <= 2 || (kana == 3 && particle == "と") {
            return false;
        }
    }
    true
}

pub(super) fn is_interrogative(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::WhBeforeParticle)
        || semantic_class::has_base(&token.lemma, SemClass::WhBeforeParticle)
}
