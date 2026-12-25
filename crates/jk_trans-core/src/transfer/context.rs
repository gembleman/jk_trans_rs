use crate::token::{ctype, pos};
use crate::ja_form::JaForm;
use super::*;
use super::boundary::TokenCue;
use super::lexicon::is_kanji_char;
use crate::kana::is_kana_char;
use crate::semantic_class::{self, SemClass};
use super::grammar::nominal_chain::{NominalTail, ParticleKind};
use super::inflection::{Inflection, Tense};
use crate::conjugate::Stem;
use super::scope::{Op, ScopeView, node_scope};

pub mod ahead;
pub mod facts;
pub mod facts_native;
pub mod facts_native_u10;
pub mod facts_native_u5;
pub mod facts_native_u12;
pub mod facts_native_u11;
pub mod facts_native_u6;
pub mod facts_native_u13;
pub mod facts_native_u14;
pub mod facts_u14;
pub mod ka_choice;
pub mod facts_native_u8;
pub mod facts_native_u7;
pub mod facts_native_u9;
pub mod neighbor;
pub mod next;
pub mod punct;
pub mod symbol_mask;

use facts::{BoolFact, FactData, FactEnv, FactMemo};
pub use facts::LazyFacts;
pub use ka_choice::{KaChoice, ka_choice_role};
pub use facts_u14::{HeadPairs, RoleSite};
use facts_u14::HeadPairMemo;
use super::grammar::nominal_chain::GenitiveDrops;
use crate::kara_intent::{KaraCues, KaraMemo};
pub use ahead::has_conjecture_head;
pub use neighbor::neighbor_context;
pub use next::NextFacts;
pub use punct::*;
use symbol_mask::{symbol_masks, SymbolMask};

fn event_stand_in<'a>(origins: Origins<'a>, segment: &Bunsetsu) -> Option<&'a Token> {
    origins.event(segment.event()?).map(|event| &event.token)
}

pub fn bunsetsu_content_first_token<'a>(
    tokens: &'a [Token],
    bunsetsu: &Bunsetsu,
) -> Option<&'a Token> {
    (!bunsetsu.content.is_empty()).then(|| &tokens[bunsetsu.content.start])
}

fn previous_nominal_function_and_content_last<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    segment_index: usize,
) -> Option<(&'a [Token], &'a Token)> {
    let mut index = segment_index.checked_sub(1)?;
    if let Some(candidate) = segments.get(index)
        && candidate.kind == BunsetsuKind::Symbol
        && is_comma_span(tokens, &candidate.span)
    {
        index = index.checked_sub(1)?;
    }
    let previous = segments.get(index)?;
    if previous.kind != BunsetsuKind::Nominal || previous.content.is_empty() {
        return None;
    }
    let function_tokens = &tokens[previous.function.start..previous.function.end];
    Some((function_tokens, &tokens[previous.content.end - 1]))
}

pub fn compute_previous_nominal_ga_content_last_token<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    segment_index: usize,
) -> Option<&'a Token> {
    let (function_tokens, content_last) =
        previous_nominal_function_and_content_last(tokens, segments, segment_index)?;
    match function_tokens {
        [] => Some(content_last),
        [only] if only.is_ga_case_particle() => Some(content_last),
        _ => None,
    }
}

pub fn compute_previous_explicit_ga_content_last_token<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    segment_index: usize,
) -> Option<&'a Token> {
    let (function_tokens, content_last) =
        previous_nominal_function_and_content_last(tokens, segments, segment_index)?;
    match function_tokens {
        [only] if only.is_ga_case_particle() => Some(content_last),
        _ => None,
    }
}

pub fn compute_previous_explicit_ni_content_last_token<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    segment_index: usize,
) -> Option<&'a Token> {
    let (function_tokens, content_last) =
        previous_nominal_function_and_content_last(tokens, segments, segment_index)?;
    match function_tokens {
        [only] if only.is_ni_case_particle() => Some(content_last),
        _ => None,
    }
}

pub fn te_split_pieces(tokens: &[Token], segment: &Bunsetsu) -> Option<Vec<Bunsetsu>> {
    if !matches!(segment.kind, BunsetsuKind::Predicate | BunsetsuKind::Nominal)
        || segment.merged_from.is_some()
    {
        return None;
    }
    let function = &segment.function;
    for i in function.start..function.end.saturating_sub(1) {
        let verb = &tokens[i + 1];
        if !tokens[i].is_te_de()
            || !verb.is(pos::VERB)
            || semantic_class::has_base(&verb.lemma, SemClass::TeAuxVerb)
        {
            continue;
        }
        let first = Bunsetsu {
            span: NormalizedSpan::new(segment.span.start, i + 1),
            content: segment.content.clone(),
            function: NormalizedSpan::new(function.start, i + 1),
            kind: segment.kind,
            content_kind: segment.content_kind,
            rule_id: segment.rule_id,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: segment.accepted,
        };
        let second = Bunsetsu {
            span: NormalizedSpan::new(i + 1, segment.span.end),
            content: NormalizedSpan::new(i + 1, i + 2),
            function: NormalizedSpan::new(i + 2, segment.span.end),
            kind: BunsetsuKind::Predicate,
            content_kind: BunsetsuKind::Predicate,
            rule_id: SegRule::Predicate,
            merged_from: None,
            construction: None,
            frame_match: None,
            absorbs: None,
            accepted: None,
        };
        return Some(vec![first, second]);
    }
    None
}

pub fn ends_with_polite_terminal(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let mut span = &tokens[segment.span.start..segment.span.end];
    let mut stripped_sfp = false;
    while let [rest @ .., last] = span
        && last.is(pos::FINAL_PARTICLE)
        && semantic_class::has_sym(last.surface.sym(), SemClass::NeYoSurface)
        && !rest.is_empty()
    {
        span = rest;
        stripped_sfp = true;
    }
    if stripped_sfp
        && let [rest @ .., kara] = span
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && !rest.is_empty()
    {
        span = rest;
    }
    let terminal = |token: &Token| token.form.is(JaForm::Terminal);
    match span {
        [.., last] if last.is_masu() && terminal(last) => true,
        [.., last] if last.is_desu_aux() && terminal(last) => true,
        [.., prev, last] if last.is_ta_aux() && terminal(last) => {
            prev.is_masu() || prev.is_desu_aux()
        }
        [.., prev, last] if last.is(pos::AUX_VERB) && terminal(last) => {
            (last.surface.as_ref() == "ん" && prev.is_masu_irrealis())
                || (last.surface.as_ref() == "う" && prev.surface.as_ref() == "ましょ")
        }
        _ => false,
    }
}

pub fn ends_with_final_form(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens[segment.span.start..segment.span.end]
        .last()
        .is_some_and(|last| {
            last.is(pos::FINAL_PARTICLE)
                || last.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                || (last.is(pos::AUX_VERB) && last.form.is(JaForm::Terminal))
        })
}

pub fn is_bare_nominal(segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && segment.function.is_empty()
        && !segment.content.is_empty()
}

const MARKUP_BRACKETS: &str = "[<";

pub fn bracketed_adnominal_head(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<usize> {
    let segment = &segments[index];
    let modifies = tokens[segment.span.start..segment.span.end].last().is_some_and(|last| {
        last.form.is(JaForm::Adnominal)
            && (segment.kind == BunsetsuKind::Predicate
                || (segment.kind == BunsetsuKind::Nominal && last.is_ta_aux_surface()))
    });
    if !modifies {
        return None;
    }
    let open = segments.get(index + 1)?;
    let only_chars = |seg: &Bunsetsu, set: &str| {
        seg.kind == BunsetsuKind::Symbol
            && !seg.span.is_empty()
            && tokens[seg.span.start..seg.span.end]
                .iter()
                .all(|view| view.surface.chars().all(|character| set.contains(character)))
    };
    if !only_chars(open, "「『(【〈《“[<") {
        return None;
    }
    if holds_remark(tokens, open.span.end)
        || only_chars(open, MARKUP_BRACKETS) && !holds_japanese_phrase(tokens, open.span.start)
    {
        return None;
    }
    if !only_chars(open, "(") && quoted_name_is_modified(tokens, segments, index) {
        return Some(index + 2);
    }
    let close = (index + 3..(index + 8).min(segments.len()))
        .find(|&at| only_chars(&segments[at], CLOSING_BRACKET_ONLY_PUNCT))?;
    if segments[index + 2..close].iter().any(|seg| seg.kind == BunsetsuKind::Symbol) {
        return None;
    }
    if segments[close - 1].kind == BunsetsuKind::Predicate && !only_chars(open, "(") {
        let describes = tokens[segments[close - 1].span.end - 1].is(pos::ADJECTIVE);
        let described = segments.get(close + 1).is_some_and(|after| {
            after.kind == BunsetsuKind::Nominal && !after.content.is_empty()
        });
        return (describes && described).then_some(close + 1);
    }
    if segments[close - 1].kind != BunsetsuKind::Nominal {
        return None;
    }
    let after = segments.get(close + 1)?;
    if only_chars(open, "(") {
        let names_head = after.kind == BunsetsuKind::Nominal
            && segments[close - 1].function(tokens).last().is_none_or(|last| last.is_surface(pos::CASE_PARTICLE, "の"))
            && tokens[after.span.start].surface.starts_with(char::is_alphanumeric);
        return names_head.then_some(close + 1);
    }
    let ok = match after.kind {
        BunsetsuKind::Nominal => !after.content.is_empty(),
        BunsetsuKind::Symbol => false,
        _ => {
            after.rule_id == SegRule::OrphanFunction
                && tokens[after.span.start..after.span.end].first().is_some_and(|token| {
                    (token.is(pos::PARTICLE)
                        && semantic_class::has_sym(token.surface.sym(), SemClass::CtxCaseSurface))
                        || token.is_da_or_desu_aux()
                        || (token.is_tsuu_aux()
                            && token.surface.as_ref() == "って"
                            && segments
                                .get(close + 2)
                                .is_some_and(|noun| noun.kind == BunsetsuKind::Nominal))
                })
        }
    };
    ok.then_some(index + 2)
}

fn holds_remark(tokens: &[Token], inside: usize) -> bool {
    matches!(tokens.get(inside..inside + 2), Some([word, closer])
        if closer.is(pos::BRACKET_CLOSE)
            && semantic_class::has_sym(word.surface.sym(), SemClass::BracketRemark))
}

fn bracketed_span(tokens: &[Token], opener: usize) -> Option<(&[Token], usize)> {
    let mut depth = 0;
    let closer = (opener..tokens.len()).find(|&at| {
        depth += i32::from(tokens[at].is(pos::BRACKET_OPEN)) - i32::from(tokens[at].is(pos::BRACKET_CLOSE));
        depth == 0
    })?;
    (closer > opener).then(|| (&tokens[opener + 1..closer], closer))
}

fn holds_japanese_phrase(tokens: &[Token], opener: usize) -> bool {
    let japanese = |character| is_kana_char(character) || is_kanji_char(character);
    bracketed_span(tokens, opener).is_some_and(|(quoted, _)| {
        !next::is_whole_utterance(quoted)
            && quoted.iter().any(|token| token.surface.chars().any(japanese))
    })
}

fn has_genitive_subject(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    segments[..index]
        .iter()
        .rev()
        .find(|segment| segment.kind != BunsetsuKind::Adverbial)
        .and_then(|segment| tokens[segment.span.start..segment.span.end].last())
        .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "の"))
}

fn quoted_name_is_modified(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some((quoted, closer)) = bracketed_span(tokens, segments[index + 1].span.start) else {
        return false;
    };
    let Some(last) = quoted.last() else { return false };
    let predicates = [pos::VERB, pos::ADJECTIVE, pos::AUX_VERB, pos::PARTICLE, pos::INTERJECTION];
    let indefinite = matches!(quoted, [.., word, ka]
        if ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") && grammar::is_interrogative_word(word));
    let names_noun = indefinite || !predicates.into_iter().any(|kind| last.is(kind));
    let after = tokens.get(closer + 1);
    let marked_as_argument = after.is_some_and(|token| {
        token.is(pos::PARTICLE)
            && semantic_class::has_sym(token.surface.sym(), SemClass::CtxCaseSurface)
    }) || matches!(tokens.get(closer + 1..closer + 3), Some([to, ha])
        if to.is_quote_particle() && ha.is_ha_particle());
    let speaks = segments[index].content(tokens).iter().any(|token| {
        token.is(pos::VERB)
            && semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbSay)
    });
    if speaks {
        let told = names_noun
            && segments[index].function(tokens).iter().any(|token| token.is_passive_aux());
        return told || marked_as_argument || has_genitive_subject(tokens, segments, index);
    }
    names_noun && !quoted.iter().any(Token::is_sentence_end_mark) || marked_as_argument
}

pub fn is_vocative(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.content(tokens).iter().any(|token| {
        token.is(pos::NOUN_PROPER_PERSON)
            || token.is(pos::SUFFIX)
            || token.is(pos::PRONOUN)
            || semantic_class::has_sym(token.surface.sym(), SemClass::CtxVocativeSurface)
    })
}

pub struct SentenceFinalCall<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    index: usize,
    segment: &'a Bunsetsu,
    first: &'a Bunsetsu,
    final_ending: bool,
    comma: bool,
}

pub type SentenceFinalStage = fn(&SentenceFinalCall<'_>) -> bool;

impl SentenceFinalCall<'_> {
    fn segment_tokens(&self) -> &[Token] {
        &self.tokens[self.segment.span.start..self.segment.span.end]
    }

    fn symbol_span_at(&self, at: usize) -> Option<&NormalizedSpan> {
        self.segments.get(at).filter(|seg| seg.kind == BunsetsuKind::Symbol).map(|seg| &seg.span)
    }

    fn is_ellipsis_at(&self, at: usize) -> bool {
        self.symbol_span_at(at).is_some_and(|span| is_ellipsis_only_span(self.tokens, span))
    }

    fn pauses_before_comma(&self, at: usize) -> bool {
        let run_end = (at..).find(|&index| !self.is_ellipsis_at(index));
        run_end.is_some_and(|end| {
            end > at && self.symbol_span_at(end).is_some_and(|span| is_comma_span(self.tokens, span))
        })
    }

    fn closing_symbol_at(&self, at: usize) -> bool {
        self.symbol_span_at(at).is_some_and(|span| is_terminal_punctuation_span(self.tokens, span))
            && !self.pauses_before_comma(at)
    }

    fn ends_sentence(&self, after: usize) -> bool {
        self.segments.get(after).is_none()
            || self.closing_symbol_at(after)
            || self.symbol_span_at(after).is_some_and(|span| is_literal_newline_span(self.tokens, span))
    }

    fn follows_deictic_adverb(&self) -> bool {
        self.index > 0
            && self.segments[self.index - 1].span.end > self.segments[self.index - 1].span.start
            && self.tokens[self.segments[self.index - 1].span.end - 1].is_deictic_adverb_surface()
    }

    fn is_explanatory_te_verb(&self, verb: &Token) -> bool {
        semantic_class::has_exact_lemma(verb, SemClass::CtxExplanatoryTeLemma)
            || (verb.lemma.as_ref() == "為る" && self.follows_deictic_adverb())
            || self.segment_tokens().iter().any(|t| t.lemma.as_ref() == "らしい")
    }

    fn last_te_verb(&self) -> Option<&Token> {
        let tokens = self.segment_tokens();
        tokens[..tokens.len() - 2].iter().rev().find(|t| t.is(pos::VERB))
    }
}

fn is_repeated_predicate(tokens: &[Token], segment: &Bunsetsu, first: &Bunsetsu) -> bool {
    let surface_bytes = |seg: &Bunsetsu| {
        tokens[seg.span.start..seg.span.end].iter().flat_map(|token| token.surface.as_bytes().iter().copied())
    };
    segment.kind == BunsetsuKind::Predicate
        && first.kind == BunsetsuKind::Predicate
        && surface_bytes(segment).eq(surface_bytes(first))
        && !tokens[segment.span.start..segment.span.end]
            .last()
            .is_some_and(|last| last.is(pos::ADJECTIVE))
}

fn comma_te_yo(call: &SentenceFinalCall<'_>) -> bool {
    call.comma
        && call.segment.kind == BunsetsuKind::Predicate
        && matches!(
            call.segment_tokens(),
            [.., te, yo] if te.is_te_de_conjunctive_particle() && yo.is_surface(pos::FINAL_PARTICLE, "よ")
        )
}

fn comma_te_ne(call: &SentenceFinalCall<'_>) -> bool {
    if !(call.comma
        && call.segment.kind == BunsetsuKind::Predicate
        && matches!(
            call.segment_tokens(),
            [.., te, ne] if te.is_te_de_conjunctive_particle() && ne.is_surface(pos::FINAL_PARTICLE, "ね")
        ))
    {
        return false;
    }
    call.last_te_verb()
        .is_some_and(|verb| !call.is_explanatory_te_verb(verb))
}

fn comma_vocative_nominal(call: &SentenceFinalCall<'_>) -> bool {
    call.comma
        && call.segment.kind == BunsetsuKind::Predicate
        && call.segments.get(call.index + 2).is_some_and(|seg| {
            is_bare_nominal(seg) && (call.final_ending || is_vocative(call.tokens, seg))
        })
        && call.ends_sentence(call.index + 3)
}

fn final_particle_before_nominal(call: &SentenceFinalCall<'_>) -> bool {
    !call.comma
        && call.final_ending
        && call.segment_tokens().last().is_some_and(|t| t.is(pos::FINAL_PARTICLE))
        && is_bare_nominal(call.first)
        && call.ends_sentence(call.index + 2)
}

fn te_before_vocative(call: &SentenceFinalCall<'_>) -> bool {
    !call.comma
        && call.segment.kind == BunsetsuKind::Predicate
        && call.segment_tokens().last().is_some_and(Token::is_te_de_conjunctive_particle)
        && is_bare_nominal(call.first)
        && calls_someone(call.tokens, call.first)
        && call.ends_sentence(call.index + 2)
}

fn calls_someone(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let named = segment.content(tokens);
    let (Some(first), Some(last)) = (named.first(), named.last()) else {
        return false;
    };
    !super::grammar::is_interrogative_word(first)
        && (last.is(pos::NOUN_PROPER_PERSON)
            || (last.is(pos::SUFFIX) && semantic_class::has_sym(last.surface.sym(), SemClass::VocativeSuffix))
            || [last.surface.sym(), last.lemma.untagged_sym()]
                .into_iter()
                .any(|word| semantic_class::has_sym(word, SemClass::VocativeAddressWord)))
}

fn te_particle_new_clause(call: &SentenceFinalCall<'_>) -> bool {
    let (tokens, first) = (call.tokens, call.first);
    if call.comma || call.segment.kind != BunsetsuKind::Predicate {
        return false;
    }
    let [.., te, particle] = call.segment_tokens() else {
        return false;
    };
    if !(te.is_te_de_conjunctive_particle()
        && particle.is_plain_final_particle(SemClass::NeYoLemma))
    {
        return false;
    }
    let Some(verb) = call.last_te_verb() else {
        return false;
    };
    let is_ne = particle.lemma.as_ref() == "ね";
    let next_chars = || tokens[first.span.start..first.span.end].iter().flat_map(|token| token.surface.chars());
    let quote_or_ornament = first.kind == BunsetsuKind::Symbol
        && next_chars().next().is_some()
        && next_chars().all(|c| "「『(“‘#▼▽".contains(c));
    let closing = first.kind == BunsetsuKind::Symbol
        && is_closing_bracket_only_span(tokens, &first.span)
        && !matches!(verb.lemma.as_ref(), "成る");
    let vocative = first.kind == BunsetsuKind::Nominal && is_vocative(tokens, first);
    let new_clause = !is_ne
        && first.kind == BunsetsuKind::Nominal
        && !first.content.is_empty()
        && call.segment_tokens()[..call.segment_tokens().len() - 2]
            .iter()
            .all(|t| !t.is(pos::ADJECTIVE) && !t.is(pos::ADJECTIVAL_NOUN));
    !call.is_explanatory_te_verb(verb) && (quote_or_ornament || closing || vocative || new_clause)
}

fn final_before_terminal_punctuation(call: &SentenceFinalCall<'_>) -> bool {
    let (tokens, segment, first) = (call.tokens, call.segment, call.first);
    segment.kind == BunsetsuKind::Predicate
        && call.final_ending
        && !tokens[segment.span.end - 1].is_surface(pos::AUX_VERB, "ん")
        && !(tokens[segment.span.end - 1].surface.as_ref() == "の"
            && is_bare_nominal(first)
            && bunsetsu_content_first_token(tokens, first).is_some_and(|token| token.is(pos::ADJECTIVAL_NOUN)))
        && (first.kind == BunsetsuKind::Adverbial || is_bare_nominal(first))
        && call.closing_symbol_at(call.index + 2)
}

pub fn sentence_final_by(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    stage: SentenceFinalStage,
) -> bool {
    let segment = &segments[index];
    let Some(first) = segments.get(index + 1) else {
        return false;
    };
    let call = SentenceFinalCall {
        tokens,
        segments,
        index,
        segment,
        first,
        final_ending: ends_with_final_form(tokens, segment),
        comma: first.kind == BunsetsuKind::Symbol && is_comma_span(tokens, &first.span),
    };
    stage(&call)
}

fn segment_has_negative_feeling(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.content(tokens).iter().any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::NegativeFeeling))
}

pub fn is_named_third_person(content: &[Token]) -> bool {
    let Some(last) = content.last() else {
        return false;
    };
    with_joined_surface(content, |surface| {
        if semantic_class::has(surface, SemClass::NamedThirdPerson) {
            return true;
        }
        if last.is(pos::NOUN_PROPER) {
            return !last.is(pos::NOUN_PROPER_PLACE);
        }
        let classes = crate::noun_class::token_noun_classes(last);
        let non_person_class = !classes.is_empty() && !classes.contains(&crate::noun_class::NounClass::Person);
        last.is(pos::NOUN)
            && !non_person_class
            && surface.chars().count() >= 3
            && surface.chars().all(|c| ('\u{30A0}'..='\u{30FF}').contains(&c))
    })
}

thread_local! {
    static JOINED_SURFACE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

pub fn with_joined_surface<R>(tokens: &[Token], use_surface: impl FnOnce(&str) -> R) -> R {
    match tokens {
        [only] => use_surface(only.surface.as_ref()),
        _ => JOINED_SURFACE.with_borrow_mut(|buffer| {
            buffer.clear();
            for token in tokens {
                buffer.push_str(token.surface.as_ref());
            }
            use_surface(buffer)
        }),
    }
}

pub fn kara_order_before(tokens: &[Token], segments: &[Bunsetsu], next_index: usize) -> bool {
    let Some(current_index) = next_index.checked_sub(1) else {
        return false;
    };
    let current = &segments[current_index];
    if current.kind != BunsetsuKind::Nominal
        || !current.function(tokens).first().is_some_and(|t| t.surface.as_ref() == "から")
    {
        return false;
    }
    let mut previous = current_index;
    while let Some(index) = previous.checked_sub(1) {
        previous = index;
        if !is_comma_span(tokens, &segments[index].span) {
            return with_joined_surface(&tokens[segments[index].span.start..segments[index].span.end], |surface| {
                semantic_class::has(surface, SemClass::CtxFirstPhrase)
            });
        }
    }
    false
}


fn leaves_no_other_way(after_verb: &[Token]) -> bool {
    let limited = match after_verb {
        [yori, rest @ ..] if yori.is_surface(pos::CASE_PARTICLE, "より") => rest,
        rest => rest,
    };
    let [limit, rest @ ..] = limited else {
        return false;
    };
    if !limit.is_lemma(pos::ADVERBIAL_PARTICLE, "しか") && !limit.is_lemma(pos::NOUN, "他") {
        return false;
    }
    let existence = match rest {
        [wa, rest @ ..] if wa.is_lemma(pos::BINDING_PARTICLE, "は") => rest,
        rest => rest,
    };
    existence.first().is_some_and(|token| {
        token.is_nai_adjective() || token.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
    })
}

fn orders_to_ask(received: &Token, after_verb: &[Token]) -> bool {
    let commands = |verb: &Token, lemma: &str| {
        verb.is_lemma(pos::VERB_NON_INDEPENDENT, lemma) && verb.form.is(JaForm::Imperative)
    };
    received.form.is(JaForm::Imperative)
        || match after_verb {
            [nasai, ..] if commands(nasai, "為さる") => true,
            [te, kudasai, ..] => te.is_te_de() && commands(kudasai, "下さる"),
            _ => false,
        }
}

pub fn is_te_morau_function(function: &[Token], sentence_final: bool) -> bool {
    let Some(at) = function.windows(2).position(|pair| {
        pair[0].is_te_de()
            && pair[1].is_receive_benefactive_aux()
    }) else {
        return false;
    };
    let morau = &function[at + 1];
    let rest = &function[at + 2..];
    if morau.form.is(JaForm::Volitional)
        || rest.iter().any(|token| {
            token.is_lemma(pos::AUX_VERB, "ちゃう") && token.form.is(JaForm::Volitional)
        })
        || leaves_no_other_way(rest)
        || orders_to_ask(morau, rest)
    {
        return false;
    }
    if !morau.form.is(JaForm::Irrealis) {
        return true;
    }
    let Some(first) = rest.first() else {
        return true;
    };
    let is_nai =
        first.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(first, SemClass::ZuNaiAuxLemma);
    if is_nai && rest.get(1).is_some_and(|token| token.is_surface(pos::CONJUNCTIVE_PARTICLE, "で")) {
        return false;
    }
    let trigger_len = if let Some(len) = grammar::nakya_nakucha_len(rest, Some(morau)) {
        Some((len, true))
    } else if first.surface.as_ref() == "にゃ" {
        Some((1, true))
    } else if let Some(len) = grammar::obligation_trigger_len(rest, Some(morau)) {
        Some((len, false))
    } else if is_nai && rest.get(1).is_some_and(|token| token.surface.as_ref() == "と") {
        Some((2, true))
    } else {
        None
    };
    match trigger_len {
        Some((len, _))
            if rest.get(len).is_some_and(|t| {
                semantic_class::has_sym(t.surface.sym(), SemClass::CtxDameSurface)
            })
                && rest.get(len + 1).is_some_and(|t| {
                    semantic_class::has_sym(t.surface.sym(), SemClass::CtxDeNaSurface)
                }) =>
        {
            true
        }
        Some((len, final_ok)) => !(rest.len() > len || (final_ok && sentence_final)),
        None => true,
    }
}

pub fn nyan_tail_at(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some(segment) = segments.get(index) else {
        return false;
    };
    let Some(previous) = index.checked_sub(1).and_then(|before| segments.get(before)) else {
        return false;
    };
    segment.kind == BunsetsuKind::Adverbial
        && matches!(
            bunsetsu::span_tokens(tokens, &segment.span),
            [nyan] if nyan.is(pos::ADVERB)
                && semantic_class::has_sym(nyan.surface.sym(), SemClass::CtxNyanSurface)
        )
        && previous.kind == BunsetsuKind::Predicate
        && !previous.content.is_empty()
        && {
            let last = &tokens[previous.span.end - 1];
            (last.is(pos::VERB) || last.is(pos::ADJECTIVE) || last.is_ta_aux())
                && (last.form.is(JaForm::Terminal)
                    || last.form.is(JaForm::Adnominal))
        }
        && segments.get(index + 1).is_none_or(|after| {
            after.kind == BunsetsuKind::Symbol
                && (is_terminal_punctuation_span(tokens, &after.span)
                    || is_literal_newline_span(tokens, &after.span))
        })
}

pub fn nyan_noun_tail_at(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<bool> {
    let segment = segments.get(index)?;
    let previous = segments.get(index.checked_sub(1)?)?;
    if segment.kind != BunsetsuKind::Adverbial
        || !matches!(
            bunsetsu::span_tokens(tokens, &segment.span),
            [nyan] if nyan.is(pos::ADVERB)
                && semantic_class::has_sym(nyan.surface.sym(), SemClass::CtxNyanSurface)
        )
        || previous.kind != BunsetsuKind::Nominal
        || previous.content.is_empty()
        || !segments.get(index + 1).is_none_or(|after| {
            after.kind == BunsetsuKind::Symbol
                && (is_terminal_punctuation_span(tokens, &after.span)
                    || is_literal_newline_span(tokens, &after.span))
        })
    {
        return None;
    }
    let last = &tokens[previous.content.end - 1];
    if !(last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::ADJECTIVAL_NOUN)) {
        return None;
    }
    match previous.function(tokens) {
        [] => Some(true),
        [copula] if copula.is_da_aux() => Some(false),
        _ => None,
    }
}

pub fn segment_has_toka(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && matches!(
            segment.function(tokens),
            [to, ka, ..] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        )
}

const NOT_THAT_WONDER: [ir::Frame; 3] =
    [ir::Frame::Copula, ir::Frame::Negate, ir::Frame::Modal(ir::ModalKind::Wonder)];

fn unquoted_not_that_wonder(ending: ir::FrameEnding) -> Option<ir::FrameEnding> {
    let [asked @ .., ir::Frame::Fixed { .. } | ir::Frame::Quote(ir::QuoteMood::Declarative)] = ending.frames else {
        return None;
    };
    asked.ends_with(&NOT_THAT_WONDER).then_some(ir::FrameEnding { frames: asked, ..ending })
}

pub fn wonder_idiom_of(kind: &PlanNodeKind) -> Option<WonderIdiom> {
    use ir::FrameEnding;
    let of_ending = |ending: FrameEnding| {
        if ending == ir::WONDER_VOLITIONAL_BARE {
            Some(WonderIdiom::Bare)
        } else if ending == ir::WONDER_NA {
            Some(WonderIdiom::Na)
        } else if ending == ir::KNEW_THAT || ending == ir::UNFORESEEN_THAT {
            Some(WonderIdiom::Jul)
        } else if ending == ir::WONDER_MUSED {
            Some(WonderIdiom::Sip)
        } else if ending == ir::SEEMS || ending == ir::SEEMS_AHEAD {
            Some(WonderIdiom::Gat)
        } else if ending.typed.mused && ending.frames.ends_with(&NOT_THAT_WONDER) {
            Some(WonderIdiom::Sip)
        } else {
            None
        }
    };
    match kind {
        PlanNodeKind::Predicate(predicate) => of_ending(predicate.inflection.ending),
        PlanNodeKind::Nominal(chain) if chain.effect == grammar::nominal_chain::ChainEffect::WonderDareka => {
            Some(WonderIdiom::Na)
        }
        PlanNodeKind::Nominal(chain) => of_ending(chain.tail.inflection()?.ending),
        _ => None,
    }
}

const KNOWING_GLOSS: &str = "알다";

pub fn soften_thought_quote(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    kind: &mut PlanNodeKind,
) -> Option<usize> {
    if let Some(at) = unforeseen_thought_at(tokens, segments, index)
        && quotes_a_surprise(segments[index].function(tokens))
        && !wishes(tokens, &segments[index])
        && frame_unforeseen(kind)
    {
        return Some(at);
    }
    soften_adjacent_thought(tokens, segments, index, kind);
    None
}

fn unforeseen_thought_at(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<usize> {
    let (at, thought) = segments
        .iter()
        .enumerate()
        .skip(index + 1)
        .find(|(_, segment)| !stands_between_quote_and_thought(tokens, segment))?;
    let thinks = thought.kind == BunsetsuKind::Predicate
        && matches!(
            thought.content(tokens),
            [verb] if verb.is(pos::VERB)
                && verb.lemma.as_ref() == "思う"
                && !verb.surface.starts_with("思え")
        );
    let follow = grammar::classify_thought_follow(thought.function(tokens));
    (thinks && follow == grammar::ThoughtFollow::Unforeseen).then_some(at)
}

fn stands_between_quote_and_thought(tokens: &[Token], segment: &Bunsetsu) -> bool {
    match segment.kind {
        BunsetsuKind::Symbol | BunsetsuKind::Adverbial => true,
        BunsetsuKind::Nominal => {
            let first = segment.content(tokens).first();
            let someone_else = first.is_some_and(|head| head.lemma.as_ref() == "誰");
            let speaker = first.is_some_and(Token::is_first_person_pronoun);
            let subject = segment.function(tokens).last().is_some_and(|particle| {
                particle.is_surface(pos::BINDING_PARTICLE, "は")
                    || particle.is_surface(pos::CASE_PARTICLE, "が")
            });
            let only = segment
                .function(tokens)
                .iter()
                .any(|particle| particle.is_surface(pos::ADVERBIAL_PARTICLE, "しか"));
            !only && !someone_else && (speaker || !subject)
        }
        BunsetsuKind::Predicate | BunsetsuKind::Independent => false,
    }
}

fn quotes_a_surprise(function: &[Token]) -> bool {
    match function {
        [.., quote, ha] if ha.is_surface(pos::BINDING_PARTICLE, "は") => {
            quote.is_surface(pos::CASE_PARTICLE, "と")
                || quote.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        }
        [.., nante] => nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて"),
        [] => false,
    }
}

fn frame_unforeseen(kind: &mut PlanNodeKind) -> bool {
    let inflection = match kind {
        PlanNodeKind::Predicate(predicate) => {
            move_past_into_stem(&mut predicate.stem, &mut predicate.inflection);
            &mut predicate.inflection
        }
        PlanNodeKind::Nominal(chain) => {
            if chain.tail == NominalTail::None && chain.particles.pop().is_some() {
                chain.particles.pop_if(|particle| *particle == ParticleKind::NanteQuote);
                chain.tail = NominalTail::Copula(Inflection::plain(
                    ir::UNFORESEEN_THAT,
                    UNFORESEEN_RULE,
                ));
                return true;
            }
            match &mut chain.tail {
                NominalTail::Predicate(stem, inflection) => {
                    move_past_into_stem(stem, inflection);
                    inflection
                }
                NominalTail::Copula(inflection) => inflection,
                NominalTail::None => return false,
            }
        }
        _ => return false,
    };
    let quotes = matches!(
        inflection.ending.frames,
        [ir::Frame::Quote(ir::QuoteMood::Declarative)]
            | [
                ir::Frame::Quote(ir::QuoteMood::Declarative),
                ir::Frame::Focus(ir::Particle::Topic)
            ]
    ) || inflection.ending.is_same_wording(ir::FrameEnding::NANTE);
    if quotes {
        inflection.ending = ir::UNFORESEEN_THAT;
    }
    quotes
}

fn move_past_into_stem(stem: &mut Stem, inflection: &mut Inflection) {
    if inflection.tense == Tense::Past {
        *stem = stem.past();
        inflection.tense = Tense::NonPast;
    }
}

const UNFORESEEN_RULE: &str = "chain.unforeseen_thought";

fn soften_adjacent_thought(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    kind: &mut PlanNodeKind,
) {
    let next = segments.get(index + 1);
    if next.is_none_or(|next| next.kind == BunsetsuKind::Symbol && !is_pause_segment(tokens, next)) {
        close_unspoken_thought(tokens, &segments[index], kind);
        return;
    }
    let Some(next) = next.filter(|next| next.kind == BunsetsuKind::Predicate) else {
        return;
    };
    let [verb] = next.content(tokens) else {
        return;
    };
    let follow = grammar::classify_thought_follow(next.function(tokens));
    if !(verb.is(pos::VERB) && verb.lemma.as_ref() == "思う")
        || follow == grammar::ThoughtFollow::Tara
    {
        return;
    }
    let [head @ .., quote] = segments[index].function(tokens) else {
        return;
    };
    if !(quote.is_surface(pos::CASE_PARTICLE, "と")
        || quote.is_surface(pos::ADVERBIAL_PARTICLE, "って"))
    {
        return;
    }
    let ops = match kind {
        PlanNodeKind::Predicate(predicate) => {
            node_scope(Some(&predicate.stem), &predicate.inflection, ScopeView::Decision)
        }
        _ => Vec::new(),
    };
    let happened = match kind {
        PlanNodeKind::Predicate(predicate) => predicate.inflection.tense == Tense::Past,
        PlanNodeKind::Nominal(chain) => {
            chain.tail.inflection().is_some_and(|inflection| inflection.tense == Tense::Past)
        }
        _ => false,
    };
    let foretells = foretells_outcome(tokens, &segments[index], kind, &ops);
    let ending = match kind {
        PlanNodeKind::Predicate(predicate) => &mut predicate.inflection.ending,
        PlanNodeKind::Nominal(chain) => match chain.tail.inflection_mut() {
            Some(inflection) => &mut inflection.ending,
            None => return,
        },
        _ => return,
    };
    if let [head @ .., na] = head
        && na.is_lemma(pos::FINAL_PARTICLE, "な")
    {
        if head.last().is_some_and(Token::is_ka_particle) {
            if ending.is_unmarked_wonder_quote() || *ending == ir::KNEW_THAT {
                *ending = ir::WONDER_MUSED;
            }
        } else if *ending == ir::WONDER_EXCLAIM {
            *ending = ir::quotative(ir::QuoteMood::Declarative);
        }
        return;
    }
    if head.last().is_some_and(Token::is_ka_particle) {
        if let Some(asked) = unquoted_not_that_wonder(*ending) {
            *ending = ir::FrameEnding { typed: ir::Typed { mused: true, ..asked.typed }, ..asked };
            return;
        }
        if ending.is_unmarked_wonder_quote()
            && !grammar::has_clause_interrogative_before(tokens, segments[index].span.end)
        {
            let states_opinion = grammar::classify_thought_follow(next.function(tokens)) == grammar::ThoughtFollow::Other
                && is_speaker_opinion(tokens, &segments[index], verb, next);
            if asks_for_agreement(head) {
                *ending = ir::WONDER_MUSED;
            } else if states_opinion {
                *ending = if happened { ir::SEEMS } else { ir::SEEMS_AHEAD };
            }
        }
        return;
    }
    let mistaken_belief =
        matches!(follow, grammar::ThoughtFollow::Past | grammar::ThoughtFollow::Held)
            && crate::gloss_choice::switches_to(verb, KNOWING_GLOSS);
    let states = ending.is_same_wording(ir::quotative(ir::QuoteMood::Declarative))
        || ending.is_same_wording(ir::GUESS_QUOTE);
    if mistaken_belief && states {
        *ending = ir::KNEW_THAT;
        return;
    }
    if !is_speaker_opinion(tokens, &segments[index], verb, next)
        || thought_prohibits(tokens, &segments[index], verb, next, &ops)
    {
        return;
    }
    if ending.is_same_wording(ir::quotative(ir::QuoteMood::Declarative)) {
        *ending = if foretells { ir::SEEMS_AHEAD } else { ir::SEEMS };
    } else if ending.is_same_wording(ir::GUESS_QUOTE) {
        *ending = if happened { ir::SEEMS } else { ir::SEEMS_AHEAD };
    }
}

fn asks_for_agreement(before_quote: &[Token]) -> bool {
    matches!(before_quote, [.., denial, _ka] if denial.is_nai())
}

fn close_unspoken_thought(tokens: &[Token], segment: &Bunsetsu, kind: &mut PlanNodeKind) {
    let PlanNodeKind::Predicate(predicate) = kind else {
        return;
    };
    let ending = &mut predicate.inflection.ending;
    if let Some(asked) = unquoted_not_that_wonder(*ending) {
        *ending = asked;
        return;
    }
    if let [before @ .., ka, to] = segment.function(tokens)
        && ka.is_ka_particle()
        && !before.last().is_some_and(Token::is_explanatory_no)
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ending.is_unmarked_wonder_quote()
        && !grammar::has_clause_interrogative_before(tokens, segment.span.end)
    {
        *ending = ir::FrameEnding::WONDER_WISH;
    }
}

fn wishes(tokens: &[Token], clause: &Bunsetsu) -> bool {
    clause
        .content(tokens)
        .iter()
        .chain(clause.function(tokens))
        .any(|token| token.is_lemma(pos::AUX_VERB, "たい") || token.lemma.as_ref() == "欲しい")
}

fn is_speaker_opinion(tokens: &[Token], clause: &Bunsetsu, verb: &Token, next: &Bunsetsu) -> bool {
    let names_speaker = tokens.windows(2).any(|pair| {
        pair[0].is_first_person_pronoun() && pair[1].is_surface(pos::BINDING_PARTICLE, "は")
    });
    let names_a_thing = clause
        .content(tokens)
        .last()
        .is_some_and(|head| head.is_koto_noun() || head.is_lemma(pos::NOUN, "物"))
        && clause.function(tokens).iter().rev().skip(1).all(|token| {
            token.is(pos::NOMINALIZING_PARTICLE) || token.has_da_or_desu_lemma()
        });
    if wishes(tokens, clause) || names_speaker || names_a_thing {
        return false;
    }
    let function = next.function(tokens);
    let tail = match function {
        [masu, tail @ ..] if masu.is_lemma(pos::AUX_VERB, "ます") && masu.form.is(JaForm::Terminal) => {
            tail
        }
        _ if verb.form.is(JaForm::Terminal) || verb.form.is(JaForm::Adnominal) => function,
        _ => return false,
    };
    let comments = tail.iter().all(|token| {
        token.is(pos::NOMINALIZING_PARTICLE)
            || (token.is(pos::AUX_VERB)
                && token.has_da_or_desu_lemma()
                && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Continuative)))
            || semantic_class::has_sym(token.lemma.sym(), SemClass::OpinionFollowParticle)
    });
    comments && !grammar::has_question_mark_after(tokens, next.span.end)
}

fn thought_prohibits(
    tokens: &[Token],
    clause: &Bunsetsu,
    verb: &Token,
    next: &Bunsetsu,
    ops: &[Op],
) -> bool {
    let [na, after @ ..] = next.function(tokens) else {
        return false;
    };
    let rest = &tokens[next.function.end..];
    let drawn_out = na.mark.elongated
        || na.mark.big_vowel
        || rest.first().is_some_and(|token| token.surface.starts_with(['〜', '~', 'ー']));
    if !na.is_surface(pos::FINAL_PARTICLE, "な") || drawn_out || !verb.form.is(JaForm::Terminal) {
        return false;
    }
    if after.first().is_some_and(|yo| yo.is_lemma(pos::FINAL_PARTICLE, "よ")) {
        return true;
    }
    let [before @ .., quoted, _] = &tokens[..clause.function.end] else {
        return false;
    };
    let progressive = before.last().is_some_and(Token::is_te_de);
    let acts = quoted.form.is(JaForm::Terminal)
        && (quoted.is(pos::VERB) && !progressive
            || quoted.is(pos::AUX_VERB) && quoted.has_voice_lemma());
    let shouted = rest
        .iter()
        .find(|token| !matches!(token.surface.as_ref(), "っ" | "ッ"))
        .is_some_and(|token| token.surface.as_ref() == "!");
    acts && (shouted
        || quoted.lemma.sense_free() == "済む"
        || ops.iter().any(|op| matches!(op, Op::Pot | Op::Pass)))
}

fn foretells_outcome(
    tokens: &[Token],
    clause: &Bunsetsu,
    kind: &PlanNodeKind,
    ops: &[Op],
) -> bool {
    let PlanNodeKind::Predicate(predicate) = kind else {
        return false;
    };
    let inflection = &predicate.inflection;
    if inflection.tense != Tense::NonPast || inflection.past_korean_only {
        return false;
    }
    !ops.contains(&Op::Prog)
        && (advises_a_course(tokens, clause)
            || ops.iter().any(|op| matches!(op, Op::Pot | Op::Permit | Op::Oblige | Op::Prohibit)))
}

fn advises_a_course(tokens: &[Token], clause: &Bunsetsu) -> bool {
    let Some(good) = tokens[clause.content.start..clause.function.end]
        .iter()
        .rposition(|token| token.lemma.sense_free() == "良い")
    else {
        return false;
    };
    match &tokens[..clause.content.start + good] {
        [.., ba] if ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => true,
        [.., to] if to.is_surface(pos::CONJUNCTIVE_PARTICLE, "と") => true,
        [.., tara] if tara.is_lemma(pos::AUX_VERB, "た") && tara.form.is(JaForm::Conditional) => true,
        [.., way, ga] => ga.is_ga_case_particle() && way.is_lemma(pos::NOUN, "方"),
        _ => false,
    }
}

pub fn bunsetsu_is_kimatteru_progressive(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> bool {
    let bunsetsu = &segments[index];
    let closes = segments.get(index + 1).is_none_or(|after| after.kind == BunsetsuKind::Symbol);
    matches!(
        bunsetsu.own_op(),
        Some(crate::transfer::construction::ConstructionOp::ChigaiNai { .. })
    ) || bunsetsu.kind == BunsetsuKind::Predicate
        && matches!(
            bunsetsu.content(tokens),
            [only] if only.is(pos::VERB) && only.lemma.as_ref() == "決まる"
        )
        && !is_settled_on_point(tokens, segments, index)
        && grammar::predicate_chain::kimaru_certain_prefix_len(bunsetsu.function(tokens), 0, closes)
            .is_some_and(|length| !is_denied_after(&bunsetsu.function(tokens)[length..]))
}

fn is_denied_after(tail: &[Token]) -> bool {
    match tail {
        [masu, next, ..] if masu.is_masu() => grammar::predicate_chain::te_aux::is_negation_morpheme(next),
        [first, ..] => grammar::predicate_chain::te_aux::is_negation_morpheme(first),
        [] => false,
    }
}

pub fn is_settled_on_point(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some(point) = index.checked_sub(1).map(|at| &segments[at]) else {
        return false;
    };
    let content = point.content(tokens);
    let Some(head) = content.last() else {
        return false;
    };
    if point.kind != BunsetsuKind::Nominal {
        return false;
    }
    match point.function(tokens) {
        [ni] if ni.is_ni_case_or_copula() => {}
        [.., limit, ni] if ni.is_ni_case_or_copula() && limit.is(pos::ADVERBIAL_PARTICLE) => return true,
        _ => return false,
    }
    let counted = matches!(content, [.., number, _] if number.is(pos::NOUN_NUMERAL))
        && head.is(pos::COUNTER)
        && !grammar::nominal_chain::role::is_people_counter(head);
    let names_place = head.is_lemma(pos::NOUN, "場所");
    let schedule_before = || {
        segments[..index - 1]
            .iter()
            .rev()
            .take_while(|earlier| earlier.kind != BunsetsuKind::Predicate)
            .filter_map(|earlier| earlier.content(tokens).last())
            .any(|noun| semantic_class::has_base(&noun.lemma, SemClass::ScheduleNoun))
    };
    counted
        || names_place
        || (grammar::nominal_chain::head::is_time_or_number_head(head) && schedule_before())
}

fn polar_and_demo_hits(text: &str) -> (bool, bool) {
    let mut polar = false;
    let mut demo = false;
    for (at, first) in text.char_indices() {
        let rest = &text[at..];
        let (polar_hit, demo_hit) = match first {
            '全' => (rest.starts_with("全然") || rest.starts_with("全く"), false),
            'ぜ' => (rest.starts_with("ぜんぜん"), false),
            'あ' => (
                rest.starts_with("あまり") || rest.starts_with("あんまり"),
                rest.starts_with("あれだけ") || rest.starts_with("あんなに"),
            ),
            '余' => (rest.starts_with("余り"), false),
            'そ' => {
                let sonna_ni = rest.starts_with("そんなに");
                (sonna_ni || rest.starts_with("そこまで"), sonna_ni || rest.starts_with("それだけ"))
            }
            'ち' => (rest.starts_with("ちっとも"), false),
            '別' => (rest.starts_with("別に"), false),
            '大' => (rest.starts_with("大して"), false),
            'さ' => (rest.starts_with("さほど"), false),
            'こ' => (false, rest.starts_with("これだけ") || rest.starts_with("こんなに")),
            _ => continue,
        };
        polar |= polar_hit;
        demo |= demo_hit;
        if polar && demo {
            break;
        }
    }
    (polar, demo)
}

pub struct LineFlags {
    symbols: Vec<SymbolMask>,
    facts: FactMemo,
    head_pairs: HeadPairMemo,
    genitive_drops: GenitiveDrops,
    kakari: KakariTree,
    kara: KaraMemo,
}

impl LineFlags {
    pub fn into_kakari(self) -> KakariTree {
        self.kakari
    }

    pub fn kakari(&self) -> &KakariTree {
        &self.kakari
    }

    pub fn kara_cues<'a>(&'a self, line: &'a [Token]) -> KaraCues<'a> {
        KaraCues { line, memo: &self.kara }
    }

    pub fn env<'a>(&'a self, tokens: &'a [Token], origins: Origins<'a>, segments: &'a [Bunsetsu]) -> FactEnv<'a> {
        let data = FactData {
            tokens,
            origins,
            segments,
            symbols: &self.symbols,
            kakari: &self.kakari,
            genitive_drops: &self.genitive_drops,
        };
        FactEnv::new(data, &self.facts)
    }
}

pub fn line_flags(tokens: &[Token], segments: &[Bunsetsu], heads: &[Option<usize>]) -> LineFlags {
    LineFlags {
        symbols: symbol_masks(tokens, segments),
        facts: FactMemo::default(),
        head_pairs: HeadPairMemo::default(),
        genitive_drops: GenitiveDrops::default(),
        kakari: KakariTree::build(tokens, segments, heads),
        kara: KaraMemo::default(),
    }
}

pub fn tree_free_line_flags(tokens: &[Token], segments: &[Bunsetsu]) -> LineFlags {
    LineFlags {
        symbols: symbol_masks(tokens, segments),
        facts: FactMemo::default(),
        head_pairs: HeadPairMemo::default(),
        genitive_drops: GenitiveDrops::default(),
        kakari: KakariTree::default(),
        kara: KaraMemo::default(),
    }
}

pub struct TreeFreeEnv<'a> {
    pub tokens: &'a [Token],
    pub origins: Origins<'a>,
    pub segments: &'a [Bunsetsu],
    flags: std::cell::OnceCell<LineFlags>,
}

impl<'a> TreeFreeEnv<'a> {
    pub fn new(tokens: &'a [Token], origins: Origins<'a>, segments: &'a [Bunsetsu]) -> Self {
        Self { tokens, origins, segments, flags: std::cell::OnceCell::new() }
    }

    pub fn fact_env(&self) -> FactEnv<'_> {
        let flags = self.flags.get_or_init(|| tree_free_line_flags(self.tokens, self.segments));
        flags.env(self.tokens, self.origins, self.segments)
    }
}

const CLAUSE_LOOKBACK_TOKENS: usize = 16;

fn is_clause_boundary(token: &Token) -> bool {
    let finite = (token.is(pos::VERB) || token.is(pos::AUX_VERB)) && token.form.function.ends_clause();
    token.is(pos::SUPPLEMENTARY_SYMBOL) || finite || (token.is(pos::CONJUNCTIVE_PARTICLE) && !token.is_te_de())
}

pub fn clause_tokens_before(tokens: &[Token], start: usize) -> &[Token] {
    let mut from = start;
    while from > 0 && start - from < CLAUSE_LOOKBACK_TOKENS {
        if is_clause_boundary(&tokens[from - 1]) {
            break;
        }
        from -= 1;
    }
    &tokens[from..start]
}

pub fn quote_predicative_before(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    let Some(previous) = index.checked_sub(1).and_then(|before| segments.get(before)) else {
        return false;
    };
    let quoted = tokens[..previous.span.end]
        .last()
        .is_some_and(|token| {
            token.is(pos::PARTICLE)
                && semantic_class::has_sym(token.surface.sym(), SemClass::ToTteSurface)
        });
    if !quoted {
        return false;
    }
    if previous.kind == BunsetsuKind::Predicate {
        return true;
    }
    if previous.content(tokens).last().is_some_and(|token| token.is(pos::ADJECTIVAL_NOUN))
        || previous.function(tokens).iter().any(|token| token.is_da_aux())
    {
        return true;
    }
    index.checked_sub(2).and_then(|before| segments.get(before)).is_some_and(|subject| {
        subject.kind == BunsetsuKind::Nominal
            && subject.span.end == previous.span.start
            && matches!(subject.function(tokens), [ga] if ga.is_surface(pos::CASE_PARTICLE, "が"))
    })
}

#[derive(Clone, Copy)]
pub struct AgentFound {
    pub index: usize,
    pub particle_token: usize,
    pub person_object: bool,
    pub organization: bool,
    pub source_argument: bool,
}

pub fn is_person_object(span_tokens: &[Token]) -> bool {
    let Some(last) = span_tokens.iter().rfind(|token| !token.is(pos::PARTICLE)) else {
        return false;
    };
    grammar::nominal_chain::is_dative_personal(last)
        || is_agent_noun(span_tokens)
        || (last.is(pos::PRONOUN) && !semantic_class::has_sym(last.lemma.sym(), SemClass::NonPersonPronoun))
}

pub fn is_agent_noun(span_tokens: &[Token]) -> bool {
    let Some(last) = span_tokens.iter().rfind(|token| !token.is(pos::PARTICLE)) else {
        return false;
    };
    if last.is(pos::SUFFIX) {
        return semantic_class::has_sym(last.surface.sym(), SemClass::AgentSuffix);
    }
    semantic_class::has_sym(last.surface.sym(), SemClass::AgentNoun)
}

pub fn is_org_agent_noun(span_tokens: &[Token]) -> bool {
    let Some(last) = span_tokens.iter().rfind(|token| !token.is(pos::PARTICLE)) else {
        return false;
    };
    grammar::nominal_chain::head_sem(last, grammar::nominal_chain::HeadSem::ORG)
        .has(grammar::nominal_chain::HeadSem::ORG)
        && !semantic_class::has_sym(last.surface.sym(), SemClass::OrgCountryNoun)
        && !semantic_class::has_base(&last.lemma, SemClass::OrgCountryNoun)
}

pub fn is_command_content_clause(clause: &[Token]) -> bool {
    matches!(clause, [.., you, ni] if you.surface.as_ref() == "よう" && ni.is_da_aux())
}

pub fn is_reported_command(content: &[Token]) -> bool {
    content.last().is_some_and(|verb| verb.is(pos::VERB) && verb.lemma_base() == "言う")
}

pub fn is_recipient_predicate(content: &[Token]) -> bool {
    let Some(verb) = content.last() else {
        return false;
    };
    let lemma = verb.lemma.as_ref();
    semantic_class::has(lemma, SemClass::ActiveRecipientVerb)
        || semantic_class::has(lemma, SemClass::NiGoalVerbExt)
        || (lemma == "為る"
            && content.iter().any(|noun| semantic_class::has_sym(noun.surface.sym(), SemClass::ActiveRecipientNoun)))
}

fn tame_function_is_bare_or_ni(tokens: &[Token], tame: &Bunsetsu) -> bool {
    match tame.function(tokens) {
        [] => true,
        [ni] => ni.is_surface(pos::CASE_PARTICLE, "に"),
        _ => false,
    }
}

pub fn tame_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    ends_bare: impl FnOnce() -> bool,
) -> Option<TameRole> {
    let head = &segments[index];
    let tame = segments.get(index + 1)?;
    if head.kind == BunsetsuKind::Nominal
        && tame.kind == BunsetsuKind::Nominal
        && grammar::nominal_chain::is_tame_head(tokens, head)
        && grammar::nominal_chain::is_fault_bunsetsu(tokens, tame)
    {
        return Some(TameRole::Fault);
    }
    if head.kind == BunsetsuKind::Nominal
        && tame.kind == BunsetsuKind::Nominal
        && matches!(tame.function(tokens), [ni, ha] if ni.is_ni_case_particle() && ha.is_ha_particle())
        && (grammar::nominal_chain::is_na_tame_head(tokens, head)
            || grammar::nominal_chain::is_dearu_tame_head(tokens, head) && head.function(tokens).len() == 2)
        && grammar::nominal_chain::is_tame_bunsetsu(tokens, tame)
    {
        return Some(TameRole::Purpose);
    }
    if head.kind == BunsetsuKind::Nominal
        && tame.kind == BunsetsuKind::Nominal
        && tame_function_is_bare_or_ni(tokens, tame)
        && grammar::nominal_chain::is_copula_cause_head(tokens, head)
        && grammar::nominal_chain::is_tame_bunsetsu(tokens, tame)
    {
        return Some(TameRole::Cause);
    }
    if head.kind != BunsetsuKind::Nominal
        || tame.kind != BunsetsuKind::Nominal
        || !grammar::nominal_chain::is_tame_head(tokens, head)
        || !grammar::nominal_chain::is_tame_bunsetsu(tokens, tame)
    {
        return None;
    }
    if tame.function.is_empty() && grammar::nominal_chain::tame_head_is_cause_noun(tokens, head) {
        return Some(TameRole::Cause);
    }
    let ends_bare = ends_bare();
    let head_purpose = grammar::nominal_chain::tame_head_forces_purpose(tokens, head)
        || grammar::nominal_chain::tame_head_is_sahen(tokens, head);
    let role = grammar::nominal_chain::tame_role_from_function(
        tokens,
        tame,
        ends_bare,
        head_purpose,
    );
    let is_nen = matches!(head.content(tokens), [nen] if nen.lemma.as_ref() == "念");
    if is_nen && role == Some(TameRole::PurposeFinal) {
        return Some(TameRole::Purpose);
    }
    role
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DeMoPredicate {
    Negative,
    Positive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeMoClause {
    Negated,
    Te,
}

impl DeMoClause {
    pub fn negation_role(self) -> DeMoRole {
        match self {
            Self::Negated => DeMoRole::Negative,
            Self::Te => DeMoRole::NegativeAction,
        }
    }
}

fn is_negation_aux(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "ない") || token.is_lemma(pos::AUX_VERB, "ず")
}

pub fn de_mo_clause(tokens: &[Token], segment: &Bunsetsu) -> Option<DeMoClause> {
    if segment.kind != BunsetsuKind::Predicate {
        return None;
    }
    let function = segment.function(tokens);
    let mut spoken = function.iter().rev().filter(|token| !token.is(pos::WHITESPACE));
    let (mo, de) = (spoken.next()?, spoken.next()?);
    if !mo.is_mo_particle() || !de.is_te_de() {
        return None;
    }
    match spoken.next() {
        Some(before) => is_negation_aux(before).then_some(DeMoClause::Negated),
        None => {
            let content = segment.content(tokens);
            let ends_in_verb = content.last().is_some_and(|last| last.is(pos::VERB));
            ends_in_verb.then_some(DeMoClause::Te)
        }
    }
}

pub fn lexical_de_mo_clause(
    dictionary: &crate::dictionary::Dictionary,
    tokens: &[Token],
    segments: &[Bunsetsu],
    head: usize,
) -> bool {
    let Some([first, second]) = segments.get(head..head + 2) else {
        return false;
    };
    let Some(span) = tokens.get(first.span.start..second.content.end) else {
        return false;
    };
    de_mo_clause(tokens, first).is_some()
        && crate::transfer::lexicon::has_adjective_row_for_span(dictionary, span)
}

pub fn previous_de_mo_clause(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
) -> Option<DeMoClause> {
    let clause = de_mo_clause(tokens, segments.get(index.checked_sub(1)?)?)?;
    let (only, function) = sole_predicate_parts(tokens, segments.get(index)?)?;
    closes_clause_negatively(only, function).then_some(clause)
}

fn sole_predicate_parts<'a>(
    tokens: &'a [Token],
    segment: &Bunsetsu,
) -> Option<(&'a Token, &'a [Token])> {
    if segment.kind != BunsetsuKind::Predicate {
        return None;
    }
    let [only] = segment.content(tokens) else {
        return None;
    };
    Some((only, segment.function(tokens)))
}

pub fn de_mo_predicate(tokens: &[Token], segment: &Bunsetsu) -> Option<DeMoPredicate> {
    let (only, function) = sole_predicate_parts(tokens, segment)?;
    lexical_de_mo_predicate(only, function).map(|(predicate, _)| predicate)
}

fn is_na_adjective_de_mo(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(
        &tokens[segment.span.start..segment.span.end],
        [na, de, mo]
            if na.is(pos::ADJECTIVAL_NOUN) && de.is_de_copula_or_case() && mo.is_mo_particle()
    )
}

fn is_adjective_ku_mo(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(
        &tokens[segment.span.start..segment.span.end],
        [.., adjective, mo]
            if (adjective.is(pos::ADJECTIVE) || adjective.is(pos::ADJECTIVE_NON_INDEPENDENT))
                && adjective.form.is(JaForm::Continuative)
                && mo.is_mo_particle()
    )
}

pub fn follows_also_existence(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    matches!(de_mo_predicate(tokens, &segments[index]), Some(DeMoPredicate::Positive))
        && index.checked_sub(1).is_some_and(|at| is_adjective_ku_mo(tokens, &segments[at]))
}

fn opens_concessive_mo(after_negation: &[Token]) -> bool {
    let mut spoken = after_negation.iter().filter(|token| !token.is(pos::WHITESPACE));
    let (te, mo) = (spoken.next(), spoken.next());
    te.is_some_and(Token::is_te_de) && mo.is_some_and(Token::is_mo_particle)
}

pub fn closes_clause_negatively(only: &Token, function: &[Token]) -> bool {
    matches!(
        lexical_de_mo_predicate(only, function),
        Some((DeMoPredicate::Negative, after_negation)) if !opens_concessive_mo(after_negation)
    )
}

fn lexical_de_mo_predicate<'a>(
    only: &Token,
    function: &'a [Token],
) -> Option<(DeMoPredicate, &'a [Token])> {
    if only.is_lemma_untagged(pos::ADJECTIVE, "無い") {
        return Some((DeMoPredicate::Negative, function));
    }
    let is_gozaru = only.is(pos::VERB) && only.lemma.as_ref() == "御座る";
    if !(only.is(pos::VERB) && only.lemma.as_ref() == "有る" || is_gozaru) {
        return None;
    }
    let negation_end = match function {
        [first, second, ..]
            if first.is_masu() && second.is_lemma(pos::AUX_VERB, "ず") =>
        {
            Some(2)
        }
        [first, ..]
            if first.is_lemma(pos::AUX_VERB, "ず")
                || first.is_lemma(pos::AUX_VERB, "ない")
                || first.is_lemma(pos::AUX_VERB, "まい") =>
        {
            Some(1)
        }
        _ => None,
    };
    match negation_end {
        Some(end) => Some((DeMoPredicate::Negative, &function[end..])),
        None if is_gozaru => None,
        None => Some((DeMoPredicate::Positive, function)),
    }
}

fn is_pause_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end]
            .iter()
            .all(|token| token.is(pos::WHITESPACE) || token.is(pos::COMMA))
}

fn next_spoken_segment(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<usize> {
    (index + 1..segments.len()).find(|&at| !is_pause_segment(tokens, &segments[at]))
}

fn previous_spoken_segment(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<usize> {
    (0..index).rev().find(|&at| !is_pause_segment(tokens, &segments[at]))
}

fn segment_holding(segments: &[Bunsetsu], token: usize) -> Option<usize> {
    segments.iter().position(|segment| segment.span.start <= token && token < segment.span.end)
}

fn bracket_chunk_host(tokens: &[Token], segments: &[Bunsetsu], opener_segment: usize) -> Option<usize> {
    let opener = segments[opener_segment].span.start;
    let opens_chunk = segments[opener_segment].kind == BunsetsuKind::Symbol
        && tokens.get(opener).is_some_and(|token| token.is(pos::BRACKET_OPEN));
    let is_host = |at: &usize| {
        grammar::nominal_chain::closing_bracket_host_opener(tokens, &segments[*at]) == Some(opener)
    };
    if !opens_chunk {
        return None;
    }
    (opener_segment + 1..segments.len()).find(is_host)
}

fn enumerated_segment(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> usize {
    bracket_chunk_host(tokens, segments, index).unwrap_or(index)
}

fn previous_enumerated_segment(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<usize> {
    let chunk_start = grammar::nominal_chain::closing_bracket_host_opener(tokens, &segments[index])
        .and_then(|opener| segment_holding(segments, opener))
        .unwrap_or(index);
    previous_spoken_segment(tokens, segments, chunk_start)
}

pub fn de_mo_forward_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<DeMoRole> {
    let head = grammar::nominal_chain::de_mo_head(tokens, &segments[index]);
    if head.is_none() && !grammar::nominal_chain::is_de_mo_pair(tokens, &segments[index]) {
        return None;
    }
    let next_index = next_spoken_segment(tokens, segments, index)?;
    let next = &segments[next_index];
    let is_even = matches!(head, Some(DeMoHead::Even { .. }));
    let is_demonstrative = head == Some(DeMoHead::Demonstrative);
    if let Some(predicate) = de_mo_predicate(tokens, next) {
        return match predicate {
            DeMoPredicate::Negative if is_demonstrative => Some(DeMoRole::NegativeDescriptive),
            DeMoPredicate::Negative => Some(DeMoRole::Negative),
            DeMoPredicate::Positive => {
                if head.is_none() && is_na_adjective_de_mo(tokens, &segments[index]) {
                    return Some(DeMoRole::Also);
                }
                let Some(DeMoHead::Even { existential_noun }) = head else {
                    let describes = head.is_none()
                        && segments[index]
                            .content(tokens)
                            .last()
                            .is_some_and(|last| last.is(pos::ADJECTIVAL_NOUN));
                    return describes.then_some(DeMoRole::Also);
                };
                let asks = segments.get(next_index + 1).is_some_and(|after| {
                    after.kind == BunsetsuKind::Symbol
                        && tokens[after.span.start..after.span.end]
                            .iter()
                            .any(|view| view.surface.contains(QUESTION_MARKS))
                });
                Some(if existential_noun || asks {
                    DeMoRole::Existential
                } else {
                    DeMoRole::Also
                })
            }
        };
    }
    let chained_index = enumerated_segment(tokens, segments, next_index);
    match de_mo_forward_role(tokens, segments, chained_index) {
        Some(DeMoRole::Negative) if !is_demonstrative => Some(DeMoRole::Negative),
        Some(DeMoRole::Also) if is_even => Some(DeMoRole::Also),
        Some(DeMoRole::Existential | DeMoRole::Negative | DeMoRole::Also) => None,
        _ => {
            let next_head = grammar::nominal_chain::de_mo_head(tokens, &segments[chained_index]);
            let eligible = head.is_some_and(DeMoHead::is_choice_eligible)
                && next_head.is_some_and(DeMoHead::is_choice_eligible);
            eligible.then_some(DeMoRole::Choice)
        }
    }
}

pub fn de_mo_role(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> Option<DeMoRole> {
    if let Some(role) = de_mo_forward_role(tokens, segments, index) {
        return Some(role);
    }
    let head = grammar::nominal_chain::de_mo_head(tokens, &segments[index])?;
    let previous_is_choice = head.is_choice_eligible()
        && previous_enumerated_segment(tokens, segments, index)
            .is_some_and(|at| de_mo_forward_role(tokens, segments, at) == Some(DeMoRole::Choice));
    previous_is_choice.then_some(DeMoRole::Choice)
}
