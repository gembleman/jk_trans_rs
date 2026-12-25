use super::*;
use super::rewrite_table::cursor::{Skip, prev_live};
use super::tracked_text::{EditSink, Producer};
use crate::ja_form::JaForm;
use crate::quote_mark::{QuoteFamily, SourceMark};
use crate::semantic_class::{self, SemClass};
use crate::token::{CopulaForm, Token, pos};
use std::borrow::Cow;

pub const CLOSING_BRACKET_PUNCT: &str = ")]}」』】〕〉》≫>”’";

pub fn is_opening_punctuation(surface: &str) -> bool {
    surface.chars().all(|character| {
        matches!(
            character,
            '(' | '[' | '{' | '「' | '『' | '【' | '〔' | '〈' | '《' | '≪' | '<' | '“' | '‘'
        )
    })
}

pub fn is_opening_quotation(surface: &str) -> bool {
    surface.chars().all(|character| matches!(character, '「' | '『' | '“' | '‘'))
}

pub fn is_closing_quotation(surface: &str) -> bool {
    surface.chars().all(|character| matches!(character, '」' | '』' | '”' | '’'))
}

pub fn is_closing_bracket_punct(surface: &str) -> bool {
    surface.chars().all(|character| CLOSING_BRACKET_PUNCT.contains(character))
}

fn ends_utterance(token: &Token) -> bool {
    let predicate = token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB);
    let break_mark = is_mark_punctuation(token) && !token.is(pos::COMMA) && !is_closing_bracket_punct(&token.surface);
    predicate || break_mark || token.is(pos::FINAL_PARTICLE)
}

pub fn follows_free_aside(tokens: &[Token], index: usize) -> bool {
    let Some(closer) = index.checked_sub(1) else { return false };
    if !tokens[closer].surface.ends_with(')') {
        return false;
    }
    let mut unopened = 0usize;
    for at in (0..=closer).rev() {
        let surface = &tokens[at].surface;
        unopened = (unopened + surface.matches(')').count()).saturating_sub(surface.matches('(').count());
        if unopened == 0 {
            return at.checked_sub(1).is_none_or(|before| ends_utterance(&tokens[before]));
        }
    }
    true
}

pub fn is_clause_final_at(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    let verbal = |t: &Token| {
        (t.is(pos::VERB) || t.is(pos::ADJECTIVE) || t.is(pos::AUX_VERB))
            && !t.form.is(JaForm::Continuative)
            && !t.form.is(JaForm::Irrealis)
            && !t.form.is(JaForm::Conditional)
    };
    if token.is_surface(pos::BINDING_PARTICLE, "も")
        && index >= 2
        && tokens[index - 1].is_surface(pos::ADVERBIAL_PARTICLE, "か")
    {
        let before = &tokens[index - 2];
        return verbal(before) || before.is(pos::COMMA);
    }
    if token.is(pos::FINAL_PARTICLE) {
        if matches!(token.surface.as_ref(), "っ" | "ッ") {
            return false;
        }
        return index
            .checked_sub(1)
            .is_some_and(|p| verbal(&tokens[p]) || tokens[p].is(pos::FINAL_PARTICLE));
    }
    verbal(token)
}

pub fn is_conditional_end_token(p: &Token) -> bool {
    p.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
        || (p.is_lemma(pos::AUX_VERB, "たら") && p.form.is(JaForm::Conditional))
        || (p.is_da_aux() && p.surface.as_ref() == "なら")
}

pub fn is_small_measure(before: &[Token]) -> bool {
    let than = |t: &Token| t.is_surface(pos::CASE_PARTICLE, "より");
    match before {
        [.., last] if last.is_lemma(pos::ADVERBIAL_PARTICLE, "くらい") || than(last) => true,
        [.., first, last] => than(first) && last.is_surface(pos::BINDING_PARTICLE, "も"),
        _ => false,
    }
}

fn polite_nai_len(tokens: &[Token], at: usize) -> Option<usize> {
    match tokens.get(at..at + 3)? {
        [exist, polite, negation]
            if exist.is_lemma(pos::VERB, "有る")
                && polite.is_lemma(pos::AUX_VERB, "ます")
                && negation.is_lemma(pos::AUX_VERB, "ず") =>
        {
            Some(3)
        }
        _ => None,
    }
}

pub fn nante_host_ok(tokens: &[Token], nante_index: usize) -> bool {
    let Some(prev_index) = nante_index.checked_sub(1) else {
        return true;
    };
    let prev = &tokens[prev_index];
    if is_conditional_end_token(prev) {
        return true;
    }
    if prev.is(pos::NOUN) || prev.is(pos::PRONOUN) || prev.is(pos::SUFFIX_NOMINAL) {
        return true;
    }
    if is_small_measure(&tokens[..nante_index]) {
        return true;
    }
    if !is_punctuation(prev) || is_closing_bracket_punct(&prev.surface) {
        return false;
    }
    let mut at = nante_index;
    while at > 0 && is_punctuation(&tokens[at - 1]) {
        if tokens[at - 1].is_sentence_end_mark() {
            return true;
        }
        at -= 1;
    }
    at == 0 || !is_clause_final_at(tokens, at - 1)
}

pub fn nante_before_koto(tokens: &[Token], koto_index: usize) -> Option<usize> {
    let mut at = koto_index;
    while at > 0 && tokens[at - 1].lemma.as_ref() == "なんて" {
        at -= 1;
    }
    let quotes_a_state = at
        .checked_sub(1)
        .is_some_and(|host| tokens[host].is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE));
    (at < koto_index && !quotes_a_state && nante_host_ok(tokens, at)).then_some(at)
}

pub fn is_koto_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && token.lemma.as_ref() == "事"
}

pub fn nante_koto_nai(tokens: &[Token], koto_index: usize) -> Option<(usize, &'static str)> {
    let koto = tokens.get(koto_index)?;
    if !is_koto_noun(koto) {
        return None;
    }
    let mut at = koto_index + 1;
    if tokens.get(at).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は")) {
        at += 1;
    }
    let nai = tokens.get(at)?;
    let plain = nai.is(pos::ADJECTIVE) && nai.lemma_untagged() == "無い" && nai.form.is(JaForm::Terminal);
    let tail_at = at + if plain { 1 } else { polite_nai_len(tokens, at)? };
    let tail_end = (tail_at..tokens.len()).find(|&i| is_punctuation(&tokens[i])).unwrap_or(tokens.len());
    let tail = &tokens[tail_at..tail_end];
    let text = match tail {
        [] if !plain => "아무것도 아니에요",
        [p] if !plain && p.is(pos::FINAL_PARTICLE) => {
            if semantic_class::has_sym(p.surface.sym(), SemClass::FinalNeNa) {
                "아무것도 아니네요"
            } else {
                "아무것도 아니에요"
            }
        }
        _ if !plain => return None,
        [] => "아무것도 아니다",
        [p]
            if p.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(p.surface.sym(), SemClass::OrphanYoWaSaZoSurface) =>
        {
            "아무것도 아니야"
        }
        [p]
            if p.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(p.surface.sym(), SemClass::FinalNeNa) =>
        {
            "아무것도 아니네"
        }
        [y, n]
            if y.is_surface(pos::FINAL_PARTICLE, "よ")
                && n.is_surface(pos::FINAL_PARTICLE, "ね") =>
        {
            "아무것도 아니지"
        }
        [ja, n]
            if ja.is_da_aux()
                && ja.surface.as_ref() == "じゃ"
                && n.lemma_untagged() == "無い" =>
        {
            "아무것도 아니잖아"
        }
        [d] if d.is_copula(CopulaForm::Polite) => "아무것도 아니에요",
        [d, p]
            if d.is_copula(CopulaForm::Polite)
                && p.is_surface(pos::FINAL_PARTICLE, "よ") =>
        {
            "아무것도 아니에요"
        }
        [d, p]
            if d.is_copula(CopulaForm::Polite)
                && p.is_surface(pos::FINAL_PARTICLE, "ね") =>
        {
            "아무것도 아니네요"
        }
        _ => return None,
    };
    Some((tail_end - koto_index, text))
}

pub fn is_break_mark_token(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        && !token.is_vacant()
        && token.surface.chars().all(|c| "…‥⋯―—─〜~".contains(c))
}

pub const LONG_MARK_OUTPUT: char = '~';

pub fn spells_long_mark(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL)
        && !token.is_vacant()
        && korean_punctuation(&token.surface).starts_with(LONG_MARK_OUTPUT)
}

pub fn node_writes_long_mark(tokens: &[Token], start: usize, end: usize) -> bool {
    start < end
        && sentence_final_run(&tokens[start..end]).iter().any(|token| token.mark.long_mark)
        && !tokens.get(end).is_some_and(spells_long_mark)
}

fn sentence_final_run(node: &[Token]) -> &[Token] {
    let ends_sentence = |token: &Token| token.is(pos::FINAL_PARTICLE) || token.is(pos::AUX_VERB);
    let spoken_end = prev_live(node, node.len(), Skip::Unspoken).map_or(0, |at| at + 1);
    let spoken = &node[..spoken_end];
    let run_start = spoken.iter().rposition(|token| !ends_sentence(token)).map_or(0, |at| at + 1);
    &spoken[run_start.min(spoken.len().saturating_sub(1))..]
}

pub fn korean_punctuation(text: &str) -> Cow<'_, str> {
    if !text
        .chars()
        .any(|character| matches!(character, '。' | '、' | '・' | '〜' | 'ー'))
    {
        return Cow::Borrowed(text);
    }
    let mut converted = String::with_capacity(text.len());
    converted.extend(text.chars().map(|character| match character {
        '。' => '.',
        '、' => ',',
        '・' => '\u{00B7}',
        '〜' | 'ー' => '~',
        other => other,
    }));
    Cow::Owned(converted)
}

fn korean_quote_of(character: char) -> Option<char> {
    match character {
        '「' => Some('“'),
        '」' => Some('”'),
        '『' => Some('‘'),
        '』' => Some('’'),
        _ => None,
    }
}

pub struct QuoteMarks {
    pub text: Option<String>,
    pub restore_missed: bool,
}

pub fn korean_quote_marks(text: &str, source: &[SourceMark], sink: &mut EditSink) -> QuoteMarks {
    let output: Vec<char> = text.chars().filter(|&character| korean_quote_of(character).is_some()).collect();
    let written_any = source.iter().any(|mark| mark.written_ascii);
    if output.is_empty() {
        return QuoteMarks { text: None, restore_missed: written_any };
    }
    let intact = output.len() == source.len() && output.iter().zip(source).all(|(&mark, from)| mark == from.mark);
    let mut converted = String::with_capacity(text.len());
    let mut ordinal = 0;
    for (at, character) in text.char_indices() {
        let Some(curly) = korean_quote_of(character) else {
            converted.push(character);
            continue;
        };
        let ascii = source.get(ordinal).filter(|mark| intact && mark.written_ascii);
        ordinal += 1;
        let quote = ascii
            .and_then(|_| QuoteFamily::of_directional(character))
            .map_or(curly, |family| family.ascii);
        converted.push(quote);
        let mut buffer = [0u8; 4];
        let replacement = quote.encode_utf8(&mut buffer);
        sink.report(Producer::Quotes, at, character.len_utf8(), replacement);
    }
    QuoteMarks { text: Some(converted), restore_missed: written_any && !intact }
}
