use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::planner::is_spoken_marker;
use crate::transfer::context::punct::has_clause_feeling_mark;
use crate::transfer::context::punct::{
    CLOSING_QUOTE_MARKS, OPENING_QUOTE_MARKS, is_closing_quote_surface, is_opening_quote_surface,
};
use crate::transfer::rewrite_table::CommonList;
use jk_trans_text::kana_char::{is_long_mark, is_small_vowel};
use super::*;

const PLACEHOLDER_EDGE: &str = "~";

fn opens_quote(token: &Token) -> bool {
    token.surface.as_ref().starts_with(OPENING_QUOTE_MARKS)
}

fn closes_quote(token: &Token) -> bool {
    token.surface.as_ref().starts_with(CLOSING_QUOTE_MARKS)
}

fn is_auxiliary_symbol_at(line: &[&Token], index: usize) -> bool {
    boundary::slotted_cue(line[index], TokenCue::AuxiliarySymbol)
}

fn is_embedded_question_ka(line: &[&Token], index: usize) -> bool {
    if !line[index].is_lemma(pos::FINAL_PARTICLE, "か") {
        return false;
    }
    line.get(index + 1).is_some_and(|next| {
        next.is(pos::COMMA) || (!is_auxiliary_symbol_at(line, index + 1) && !next.is(pos::FINAL_PARTICLE))
    })
}

fn is_embedded_interjection(line: &[&Token], index: usize) -> bool {
    index > 0
        && !is_auxiliary_symbol_at(line, index - 1)
        && index + 1 < line.len()
        && !is_auxiliary_symbol_at(line, index + 1)
}

fn counts_as_interjection(line: &[&Token], index: usize) -> bool {
    line[index].is(pos::INTERJECTION) && !is_embedded_interjection(line, index)
}

fn is_dialogue_marker_at(line: &[&Token], index: usize) -> bool {
    let token = line[index];
    (token.is(pos::SUPPLEMENTARY_SYMBOL) && token.is_question_or_exclaim_mark())
        || (token.is(pos::FINAL_PARTICLE) && !is_embedded_question_ka(line, index))
        || counts_as_interjection(line, index)
        || token.mark.retag == Some(crate::token::RetagMark::Colloquial)
}

fn is_polite_token(token: &Token) -> bool {
    (token.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(token, SemClass::DesuMasuLemma))
        || (token.is(pos::VERB)
            && semantic_class::has_exact_lemma(token, SemClass::GozaruKudasaruLemma))
        || token.mark.retag == Some(crate::token::RetagMark::Polite)
}

fn has_class_by_form(token: &Token, class: SemClass) -> bool {
    semantic_class::has_sym(token.lemma.sym(), class) || semantic_class::has_sym(token.surface.sym(), class)
}

pub(super) fn is_second_person_pronoun(token: &Token) -> bool {
    token.is(pos::PRONOUN) && has_class_by_form(token, SemClass::SecondPersonPronoun)
}

pub(super) fn is_imperative_token(token: &Token) -> bool {
    (token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB))
        && token.form.is(JaForm::Imperative)
        && !semantic_class::has_exact_lemma(token, SemClass::ImperativeExemptLemma)
}

fn is_placeholder_word(token: &Token) -> bool {
    !token.surface.is_empty()
        && token.surface.chars().all(|character| character.is_ascii_alphabetic() || character == '_')
}

fn closes_placeholder(line: &[&Token], index: usize) -> bool {
    if line[index].surface.as_ref() != PLACEHOLDER_EDGE {
        return false;
    }
    let word_len = line[..index].iter().rev().take_while(|token| is_placeholder_word(token)).count();
    word_len > 0 && index > word_len && line[index - word_len - 1].surface.as_ref() == PLACEHOLDER_EDGE
}

fn closes_sentence_at(line: &[&Token], index: usize) -> bool {
    index + 1 >= line.len() || is_auxiliary_symbol_at(line, index + 1)
}

fn is_drawing_mark(character: char) -> bool {
    is_long_mark(character) || is_small_vowel(character)
}

fn ends_drawn(written: &str) -> bool {
    let stem = written.trim_end_matches(is_drawing_mark);
    stem.len() < written.len() && stem.chars().next_back().is_none_or(|last| matches!(last, 'ぁ'..='ゖ'))
}

fn drawn_endings(compact: Line, line: &[&Token], position_of: &[usize]) -> Vec<bool> {
    let mut drawn = vec![false; line.len()];
    for (index, token) in compact.tokens().iter().enumerate() {
        let ends_speech = token.is(pos::VERB)
            || token.is(pos::ADJECTIVE)
            || token.is(pos::AUX_VERB)
            || token.is(pos::PARTICLE);
        let position = position_of[index];
        drawn[position] = ends_speech
            && closes_sentence_at(line, position)
            && compact.source_text(index).is_some_and(ends_drawn);
    }
    drawn
}

fn is_strong_mark_at(line: &[&Token], index: usize) -> bool {
    let token = line[index];
    if is_dialogue_marker_at(line, index)
        || is_second_person_pronoun(token)
        || is_imperative_token(token)
    {
        return true;
    }
    if !is_dialogue_elongation(token) || closes_placeholder(line, index) {
        return false;
    }
    let mut next = index + 1;
    while next < line.len() && is_dialogue_elongation(line[next]) {
        next += 1;
    }
    next >= line.len() || is_auxiliary_symbol_at(line, next)
}

struct QuoteGroups {
    group_of: Vec<usize>,
    count: usize,
}

struct QuoteScan {
    group_of: Vec<usize>,
    count: usize,
    open: Vec<usize>,
    outside_start: usize,
}

impl QuoteScan {
    fn open_quote(&mut self, index: usize) {
        self.open.push(self.count);
        self.group_of[index] = self.count;
        self.count += 1;
    }

    fn join_enclosing_group(&mut self, index: usize) {
        self.group_of[index] = self.open.last().copied().unwrap_or(0);
    }

    fn close_quote(&mut self, index: usize) {
        if self.open.pop().is_none() {
            self.split_off_unopened_quote(index);
        }
        if self.open.is_empty() {
            self.outside_start = index + 1;
        }
    }

    fn split_off_unopened_quote(&mut self, closing: usize) {
        for slot in &mut self.group_of[self.outside_start..=closing] {
            if *slot == 0 {
                *slot = self.count;
            }
        }
        self.count += 1;
    }
}

fn quote_groups(line: &[&Token]) -> QuoteGroups {
    let mut scan = QuoteScan {
        group_of: vec![0usize; line.len()],
        count: 1,
        open: Vec::new(),
        outside_start: 0,
    };
    for (index, token) in line.iter().enumerate() {
        let surface = token.surface.as_ref();
        if is_opening_quote_surface(surface) {
            scan.open_quote(index);
        } else {
            scan.join_enclosing_group(index);
            if is_closing_quote_surface(surface) {
                scan.close_quote(index);
            }
        }
    }
    QuoteGroups { group_of: scan.group_of, count: scan.count }
}

#[derive(Clone, Copy)]
struct TokenSpeech {
    interjection: bool,
    strong: bool,
    polite: bool,
    content: bool,
}

impl TokenSpeech {
    fn at(line: &[&Token], drawn: &[bool], index: usize, polite_line: bool) -> Self {
        let interjection = counts_as_interjection(line, index);
        Self {
            interjection,
            strong: !interjection && (drawn[index] || is_strong_mark_at(line, index)),
            polite: polite_line && is_polite_token(line[index]),
            content: !is_auxiliary_symbol_at(line, index),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct SpeechScan {
    strong: bool,
    interjection_count: usize,
    interjection_first: bool,
    polite: bool,
    seen_content: bool,
}

impl SpeechScan {
    fn add(&mut self, speech: TokenSpeech) {
        if speech.interjection {
            self.interjection_count += 1;
            self.interjection_first |= !self.seen_content;
        }
        self.strong |= speech.strong;
        self.polite |= speech.polite;
        self.seen_content |= speech.content;
    }

    fn has_marker(self) -> bool {
        if self.polite {
            return false;
        }
        if !self.strong && self.interjection_count == 1 && self.interjection_first {
            return false;
        }
        self.strong || self.interjection_count > 0
    }
}

#[derive(Clone, Copy)]
struct OpenSentence {
    slot: usize,
    ended: bool,
}

#[derive(Default)]
struct SentenceSlots {
    slot_of: Vec<usize>,
    slots: Vec<SpeechScan>,
    open: Vec<Option<OpenSentence>>,
}

impl SentenceSlots {
    fn add(&mut self, group: usize, token: &Token, speech: TokenSpeech) {
        let terminal = boundary::slotted_cue(token, TokenCue::TerminalMark);
        let slot = match self.open[group] {
            Some(sentence) if !sentence.ended || terminal => sentence.slot,
            _ => {
                self.slots.push(SpeechScan::default());
                self.slots.len() - 1
            }
        };
        self.open[group] = Some(OpenSentence { slot, ended: terminal });
        self.slot_of.push(slot);
        self.slots[slot].add(speech);
    }
}

struct LineSpeech {
    groups: Vec<SpeechScan>,
    sentences: SentenceSlots,
}

fn scan_speech(line: &[&Token], drawn: &[bool], quotes: &QuoteGroups) -> LineSpeech {
    let polite_line = line.iter().any(|token| is_polite_token(token));
    let mut groups = vec![SpeechScan::default(); quotes.count];
    let mut sentences = SentenceSlots::default();
    if polite_line {
        sentences.slot_of.reserve(line.len());
        sentences.open.resize(quotes.count, None);
    }
    for (index, token) in line.iter().enumerate() {
        let group = quotes.group_of[index];
        let speech = TokenSpeech::at(line, drawn, index, polite_line);
        groups[group].add(speech);
        if polite_line {
            sentences.add(group, token, speech);
        }
    }
    LineSpeech { groups, sentences }
}

#[derive(Clone, Copy, Default)]
pub(super) struct NodeSpeech {
    pub(super) dialogue: bool,
    pub(super) polite_sentence: bool,
}

pub(super) fn plan_dialogue_flags(compact: Line, nodes: &[PlanNode]) -> Vec<NodeSpeech> {
    let slotted = compact.origins().slotted_line(compact.tokens());
    let line = &slotted.tokens[..];
    let quotes = quote_groups(line);
    let drawn = drawn_endings(compact, line, &slotted.position_of);
    let LineSpeech { groups, sentences } = scan_speech(line, &drawn, &quotes);
    nodes
        .iter()
        .map(|node| match &node.origin {
            PlanOrigin::Tokens(span) if span.start < span.end => {
                let position = slotted.position_of[span.start];
                let group = groups[quotes.group_of[position]];
                let sentence = sentences.slot_of.get(position).map(|&slot| sentences.slots[slot]);
                let polite_sentence = sentence.is_some_and(|sentence| sentence.polite);
                let dialogue = match sentence {
                    Some(sentence) if group.polite => sentence.has_marker(),
                    _ => group.has_marker(),
                };
                NodeSpeech { dialogue: dialogue && node.event.is_none(), polite_sentence }
            }
            _ => NodeSpeech::default(),
        })
        .collect()
}

fn last_content_token<'a>(tokens: &[&'a Token]) -> Option<&'a Token> {
    tokens.iter().rev().copied().find(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn ends_in_past(tokens: &[&Token]) -> bool {
    last_content_token(tokens).is_some_and(|token| token.is(pos::AUX_VERB) && token.lemma.as_ref() == "た")
}

fn is_first_person_pronoun(token: &Token) -> bool {
    token.is(pos::PRONOUN) && token.is_first_person_pronoun()
}

fn is_honorific_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX)
        && (CommonList::PersonHonorificSuffixes.contains_exact(&token.surface)
            || CommonList::HonorificTitleSuffixes.contains_exact(&token.surface))
}

fn has_third_person_reference(tokens: &[&Token]) -> bool {
    tokens.iter().enumerate().any(|(index, token)| {
        has_class_by_form(token, SemClass::ThirdPersonReference)
            || (is_honorific_suffix(token) && tokens.get(index + 1).is_some_and(|next| next.is(pos::PARTICLE)))
    })
}

fn has_elder_dialect_speech(tokens: &[&Token]) -> bool {
    tokens.iter().any(|token| has_class_by_form(token, SemClass::ElderDialectSpeech))
        || last_content_token(tokens).is_some_and(|token| has_class_by_form(token, SemClass::ElderDialectEnding))
}

fn has_sentence_final_literary_copula(tokens: &[&Token]) -> bool {
    tokens.windows(2).enumerate().any(|(index, pair)| {
        pair[0].is_da_aux()
            && pair[0].form.is(JaForm::Continuative)
            && pair[1].is_lemma(pos::VERB, "有る")
            && pair[1].form.is(JaForm::Terminal)
            && tokens[index + 2..].iter().all(|rest| rest.is(pos::SUPPLEMENTARY_SYMBOL))
    })
}

const ATTRIBUTION_REACH: usize = 6;

fn is_attributed_quote(after_close: &[Token]) -> bool {
    let quotes_speech = after_close.first().is_some_and(|particle| {
        particle.is(pos::PARTICLE)
            && semantic_class::has_sym(particle.surface.sym(), SemClass::ToTteSurface)
    });
    quotes_speech
        && after_close[1..]
            .iter()
            .take(ATTRIBUTION_REACH)
            .take_while(|token| !opens_quote(token) && token.surface.as_ref() != "。")
            .any(|token| has_class_by_form(token, SemClass::QuoteVerbCore))
}

fn outside_quotes(tokens: &[Token]) -> Vec<&Token> {
    let mut depth = 0usize;
    let mut quote_start = 0usize;
    let mut outside = Vec::with_capacity(tokens.len());
    for (index, token) in tokens.iter().enumerate() {
        if opens_quote(token) {
            if depth == 0 {
                quote_start = index;
            }
            depth += 1;
        } else if closes_quote(token) && depth > 0 {
            depth -= 1;
            if depth == 0 && !is_attributed_quote(&tokens[index + 1..]) {
                outside.extend(&tokens[quote_start..=index]);
            }
        } else if depth == 0 {
            outside.push(token);
        }
    }
    if depth > 0 {
        outside.extend(&tokens[quote_start..]);
    }
    outside
}

fn is_whole_line_quote(tokens: &[Token]) -> bool {
    if !tokens.first().is_some_and(opens_quote) {
        return false;
    }
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if opens_quote(token) {
            depth += 1;
        } else if closes_quote(token) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return tokens[index + 1..].iter().all(|rest| rest.is(pos::SUPPLEMENTARY_SYMBOL));
            }
        }
    }
    true
}

fn is_speech_without_marker(tokens: &[Token]) -> bool {
    let narration = outside_quotes(tokens);
    let literary = has_sentence_final_literary_copula(&narration);
    is_whole_line_quote(tokens)
        || narration.iter().copied().any(is_second_person_pronoun)
        || has_elder_dialect_speech(&narration)
        || (!literary
            && narration.iter().copied().any(is_first_person_pronoun)
            && !ends_in_past(&narration)
            && !has_third_person_reference(&narration))
}

fn is_written_outside_quotes(tokens: &[Token]) -> bool {
    let outside = outside_quotes(tokens);
    !outside.iter().copied().any(is_spoken_marker)
        && !has_clause_feeling_mark(outside.iter().copied())
}

pub(in crate::transfer) fn is_spoken_register_line(tokens: &[Token]) -> bool {
    !is_written_outside_quotes(tokens) || is_speech_without_marker(tokens)
}
