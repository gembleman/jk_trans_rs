use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::ja_form::JaForm;
use super::{ResolveCx, sino_name_context};
use crate::transfer::grammar::nominal_chain::{NominalChainMatch, sino_last_resort_reading};
use crate::token::Token;
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::{PlanNode, PlanNodeKind, PlanOrigin, PunctPlacement};

fn rewrite(text: &str, source: &str) -> Option<String> {
    let word = text.trim();
    if word.is_empty()
        || !word.chars().all(is_unified_kanji_or_repeat_mark)
        || !source.contains(word)
    {
        return None;
    }
    let reading = sino_last_resort_reading(word)?;
    Some(text.replacen(word, &reading, 1))
}

#[derive(Clone, Copy)]
enum SamaVerdict {
    Skip,
    Read { means_shape: bool },
}

fn sama_verdict(tokens: &[Token], start: usize) -> SamaVerdict {
    let is_sama = start > 0 && tokens[start].surface.as_ref() == "様";
    if !is_sama {
        return SamaVerdict::Read { means_shape: false };
    }
    let prev = &tokens[start - 1];
    let next = tokens.get(start + 1).map(|t| t.surface.as_ref());
    let genitive_common = start > 1 && prev.surface.as_ref() == "の" && {
        let before = &tokens[start - 2];
        before.is(pos::NOUN_COMMON) || before.is(pos::VERB) || before.is(pos::ADJECTIVE)
    };
    let means_shape = prev.is(pos::ADNOMINAL)
        || ((prev.is(pos::VERB) || prev.is(pos::ADJECTIVE) || prev.is(pos::AUX_VERB)) && prev.form.is(JaForm::Adnominal))
        || genitive_common;
    let simile = means_shape
        && next.is_some_and(|word| semantic_class::has(word, SemClass::SimileFollowSurface));
    let sama_ni_naru = next == Some("に")
        && tokens.get(start + 2).is_some_and(|t| t.lemma_base() == "成る" || t.surface.starts_with("な"));
    let otagai = tokens[start.saturating_sub(2)..start].iter().any(|t| semantic_class::has_sym(t.surface.sym(), SemClass::Reciprocal));
    if simile || sama_ni_naru || otagai {
        SamaVerdict::Skip
    } else {
        SamaVerdict::Read { means_shape }
    }
}

fn shaped(new: String, means_shape: bool) -> String {
    if means_shape { new.replacen("님", "모습", 1) } else { new }
}

fn repeat_iteration_syllable(kind: &mut PlanNodeKind, previous: Option<char>) -> Option<char> {
    if let PlanNodeKind::Punctuation { text, placement: PunctPlacement::Plain, .. } = kind
        && text == "々"
        && let Some(last) = previous
    {
        *text = last.to_string();
        return Some(last);
    }
    None
}

fn rewrite_word_node(cx: &ResolveCx, span: &NormalizedSpan, text: &mut String, source: &str, means_shape: bool) -> Option<char> {
    let Some(new) = rewrite(text, source).or_else(|| sino_name_context::read_word(cx, span.start, span.end, text)) else {
        return sino_name_context::syllable_of_single_kanji(cx, span.start, span.end, text);
    };
    let last_syllable = new.trim().chars().last();
    *text = shaped(new, means_shape);
    last_syllable
}

fn rewrite_chain_node(cx: &ResolveCx, span: &NormalizedSpan, chain: &mut NominalChainMatch, source: &str, means_shape: bool) {
    let mut last_word_syllable: Option<char> = None;
    for index in 0..chain.words.len() {
        let word = &mut chain.words[index];
        if word.korean.trim() == "々"
            && let Some(last) = last_word_syllable
        {
            word.set_text(word.korean.replacen('々', &last.to_string(), 1));
            continue;
        }
        last_word_syllable = None;
        if let Some(new) = rewrite(&word.korean, source) {
            last_word_syllable = new.trim().chars().last();
            word.set_text(shaped(new, means_shape));
        } else if word.korean.trim() == "々" {
            sino_name_context::repeat_iteration_mark(cx, span.start, span.end, &mut chain.words, index);
        } else {
            sino_name_context::read_chain_word(cx, span.start, span.end, &mut chain.words, index);
        }
    }
}

pub(super) fn apply(cx: &ResolveCx, nodes: &mut [PlanNode]) {
    let tokens = cx.line.tokens();
    let mut last_syllable: Option<char> = None;
    let mut source = String::new();
    for node in nodes.iter_mut() {
        let prev_syllable = last_syllable.take();
        let (PlanOrigin::Tokens(span), kind) = node.origin_mut_and_kind_mut() else { continue };
        if span.is_empty() {
            continue;
        }
        if let Some(last) = repeat_iteration_syllable(kind, prev_syllable) {
            last_syllable = Some(last);
            continue;
        }
        let pieces = &tokens[span.start..span.end];
        if !pieces.iter().any(|t| t.surface.chars().any(is_unified_kanji_or_repeat_mark)) {
            continue;
        }
        source.clear();
        source.extend(pieces.iter().map(|t| t.surface.as_ref()));
        let SamaVerdict::Read { means_shape } = sama_verdict(tokens, span.start) else {
            continue;
        };
        match kind {
            PlanNodeKind::Word { text, .. } => {
                last_syllable = rewrite_word_node(cx, span, text, &source, means_shape);
            }
            PlanNodeKind::Nominal(chain) => rewrite_chain_node(cx, span, chain, &source, means_shape),
            _ => {}
        }
    }
}
