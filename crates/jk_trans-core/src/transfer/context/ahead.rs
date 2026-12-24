use jk_trans_text::letters;
use crate::token::pos;
use crate::ja_form::{CForm, JaForm};
use super::*;
use super::facts::FactData;
use super::symbol_mask::SymbolMask;
use crate::semantic_class::{self, SemClass};
use crate::transfer::grammar::predicate_chain::te_aux;
use crate::transfer::surface_marks::{is_closing_bracket_punct, is_opening_punctuation};

#[derive(Clone, Copy)]
pub struct TeMorauTarget {
    pub causative: bool,
}

pub fn is_adjective_adverbial_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function.is_empty()
        && segment
            .content(tokens)
            .last()
            .is_some_and(|token| token.is(pos::ADJECTIVE) && token.form.is(JaForm::Continuative))
}

pub fn is_action_verb_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let content = segment.content(tokens);
    !content.first().is_some_and(|first| first.is(pos::ADJECTIVE))
        && content
            .iter()
            .find(|token| token.is(pos::VERB))
            .is_some_and(|verb| !semantic_class::has_sym(verb.lemma.sym(), SemClass::TimeArgumentVerb))
}

pub fn is_past_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .iter()
        .chain(segment.function(tokens))
        .any(|token| token.is_ta_aux() && !token.form.is(JaForm::Conditional))
}

pub fn closes_quote(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let function = segment.function(tokens);
    let quote_particle_closes = function
        .last()
        .is_some_and(|token| token.is_quote_particle() || token.is_tsuu_aux());
    quote_particle_closes && (segment.kind == BunsetsuKind::Predicate || function.len() > 1)
}

fn is_clause_closing_conjunction(function: &[Token], at: usize) -> bool {
    let token = &function[at];
    let te_wa_before_auxiliary = token.is_te_wa_fused()
        && bunsetsu::te_focus_joining_auxiliary(function, at).is_some();
    token.is(pos::CONJUNCTIVE_PARTICLE) && !token.is_te_de() && !te_wa_before_auxiliary
}

pub fn closes_with_conjunction(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let function = segment.function(tokens);
    (0..function.len()).any(|at| is_clause_closing_conjunction(function, at))
}

fn main_clause_of(tokens: &[Token], segment: &Bunsetsu, sentence_final: bool) -> grammar::MainClause {
    let all = || segment.content(tokens).iter().chain(segment.function(tokens));
    let past = all().any(|token| token.is_ta_aux() && !token.form.is(JaForm::Conditional));
    let negated = all().any(|token| {
        token.is_lemma(pos::AUX_VERB, "ない") || token.is_lemma_untagged(pos::ADJECTIVE, "無い")
    });
    let regret = all().any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::RegretJudgement));
    let planned = all()
        .any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::IntentHeadNoun));
    let conjecture = all().any(is_conjecture_token)
        || has_nominalized_ni(tokens, segment)
        || (sentence_final && !closes_with_conjunction(tokens, segment) && has_conjecture_head(tokens, segment));
    let closing_near_miss =
        sentence_final && !closes_with_conjunction(tokens, segment) && has_appearance_ni_naru(tokens, segment);
    let surprising = all().any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::SurpriseResult));
    let perceiving = all().any(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::TaraDiscoveryVerb));
    use grammar::MainClause;
    if !past || planned {
        MainClause::Other
    } else if closing_near_miss {
        MainClause::Conjecture
    } else if surprising {
        MainClause::PastSurprise
    } else if conjecture {
        MainClause::Conjecture
    } else if regret {
        MainClause::PastRegret
    } else if negated {
        MainClause::PastNegated
    } else if perceiving {
        MainClause::PastPerceiving
    } else if is_ongoing_predicate(tokens, segment) || leaves_unrealised(tokens, segment) {
        MainClause::PastUnrealised
    } else {
        MainClause::PastPlain
    }
}

pub fn is_directive_clause(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .iter()
        .chain(segment.function(tokens))
        .any(|token| token.form.is(JaForm::Volitional) || token.form.is(JaForm::Imperative))
}

fn is_conjecture_token(token: &Token) -> bool {
    let volitional_copula = (token.is_da_or_desu_aux())
        && token.form.is(JaForm::Volitional);
    volitional_copula && token.surface.ends_with('う')
        || semantic_class::has_sym(token.lemma.sym(), SemClass::ConjectureMarker)
}

const CONJECTURE_HEAD_SPAN: usize = 5;

pub fn has_conjecture_head(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let all = || segment.content(tokens).iter().chain(segment.function(tokens));
    let count = segment.content(tokens).len() + segment.function(tokens).len();
    let mut text = String::new();
    (0..count).any(|start| {
        let place_after_no = (segment.span.start + start)
            .checked_sub(1)
            .and_then(|before| tokens.get(before))
            .is_some_and(|before| before.is_surface(pos::CASE_PARTICLE, "の"));
        if place_after_no {
            return false;
        }
        text.clear();
        all().skip(start).take(CONJECTURE_HEAD_SPAN).any(|token| {
            text.push_str(token.surface.as_ref());
            semantic_class::has(&text, SemClass::ConjectureHead)
        })
    })
}

fn is_quote_marker(token: &Token) -> bool {
    token.is_quote_particle() || token.is_tsuu_aux()
}

pub fn quote_follows_after_marks(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    segments[at + 1..]
        .iter()
        .find(|segment| segment.kind != BunsetsuKind::Symbol)
        .and_then(|segment| tokens.get(segment.span.start))
        .is_some_and(is_quote_marker)
}

fn has_nominalized_ni(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let all = || segment.content(tokens).iter().chain(segment.function(tokens));
    all().zip(all().skip(1)).any(|(first, second)| first.is(pos::NOMINALIZING_PARTICLE) && second.is(pos::CASE_PARTICLE))
}

fn has_appearance_ni_naru(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let all = || segment.content(tokens).iter().chain(segment.function(tokens));
    all().zip(all().skip(1)).zip(all().skip(2)).any(|((first, second), third)| {
        first.is_appearance_sou()
            && second.is_da_aux()
            && second.form == CForm::CONTINUATIVE_NI
            && third.lemma.as_ref() == "成る"
    })
}

fn last_inflected_token<'a>(tokens: &'a [Token], segment: &Bunsetsu) -> Option<&'a Token> {
    segment
        .content(tokens)
        .iter()
        .chain(segment.function(tokens))
        .rev()
        .find(|token| token.is(pos::VERB) || token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVE))
}

pub fn last_inflected_is_adnominal(tokens: &[Token], segment: &Bunsetsu) -> bool {
    last_inflected_token(tokens, segment).is_some_and(|token| token.form.is(JaForm::Adnominal))
}

pub fn opens_noun_phrase(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    segments[at].kind == BunsetsuKind::Predicate
        && segments.get(at + 1).is_some_and(|head| head.kind == BunsetsuKind::Nominal)
        && last_inflected_token(tokens, &segments[at]).is_some_and(|token| token.form.is(JaForm::Adnominal))
}

pub fn quote_particle_follows_comma(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    is_symbol_segment(&segments[at])
        && is_comma_span(tokens, &segments[at].span)
        && segments
            .get(at + 1)
            .and_then(|next| tokens.get(next.span.start))
            .is_some_and(crate::token::Token::is_quote_particle)
}

pub fn is_symbolic_nominal(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && segment.content(tokens).iter().all(|token| !token.surface.chars().any(letters::is_alphanumeric))
}

pub fn ends_in_terminal_form(tokens: &[Token], segment: &Bunsetsu) -> bool {
    last_inflected_token(tokens, segment).is_some_and(|token| token.form.is(JaForm::Terminal))
}

fn is_plain_vacant_slot(origins: Origins, segment: &Bunsetsu) -> bool {
    segment
        .event()
        .and_then(|id| origins.event(id))
        .is_some_and(BoundaryEvent::is_plain_vacant_slot)
}

fn next_visible_segment<'a>(env: &FactData<'a>, offset: usize) -> Option<&'a Bunsetsu> {
    env.segments[offset + 1..].iter().find(|after| !is_plain_vacant_slot(env.origins, after))
}

pub(super) fn is_symbol_segment(after: &Bunsetsu) -> bool {
    after.kind == BunsetsuKind::Symbol
}

pub fn is_clause_final(env: &FactData, offset: usize) -> bool {
    next_visible_segment(env, offset)
        .is_none_or(|after| is_symbol_segment(after) && !is_comma_span(env.tokens, &after.span))
}

pub fn closes_clause(env: &FactData, at: usize) -> bool {
    let (tokens, segment) = (env.tokens, &env.segments[at]);
    is_clause_final(env, at)
        || closes_with_conjunction(tokens, segment)
        || (ends_in_terminal_form(tokens, segment)
            && next_visible_segment(env, at).is_some_and(is_symbol_segment))
}

pub fn dative_target_verb(tokens: &[Token], segment: &Bunsetsu, causative: bool) -> bool {
    let gives_to_ni = segment.content(tokens).last().is_some_and(|verb| {
        semantic_class::has_exact_lemma(verb, SemClass::AheadGivesNiVerb)
    });
    let target_ni = segment.content(tokens).iter().rev().take(2).any(|verb| {
        semantic_class::has_exact_lemma(verb, SemClass::AheadTargetNiVerb)
            || (causative && semantic_class::has_exact_lemma(verb, SemClass::AheadCausativeMeet))
    });
    gives_to_ni || target_ni
}

pub fn ni_recipient_verb(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .last()
        .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::NiRecipientVerb))
}

pub fn te_morau_predicate_target(env: &FactData, offset: usize) -> Option<TeMorauTarget> {
    let tokens = env.tokens;
    let segment = &env.segments[offset];
    let sentence_final = is_clause_final(env, offset);
    let causative = segment
        .function(tokens)
        .iter()
        .take_while(|token| !token.is_te_de())
        .any(|token| token.is_causative_aux());
    if dative_target_verb(tokens, segment, causative)
        || !is_te_morau_function(segment.function(tokens), sentence_final)
    {
        return None;
    }
    Some(TeMorauTarget { causative })
}

pub fn te_morau_receiver_predicate(env: &FactData, offset: usize) -> bool {
    let tokens = env.tokens;
    let function = env.segments[offset].function(tokens);
    let Some(at) = function.windows(2).position(|pair| {
        pair[0].is_te_de()
            && pair[1].is_receive_benefactive_aux()
    }) else {
        return false;
    };
    let morau = &function[at + 1];
    let rest = &function[at + 2..];
    let form = &morau.form;
    if !(form.is(JaForm::Continuative) || form.is(JaForm::Terminal) || form.is(JaForm::Adnominal)) {
        return false;
    }
    let potential =
        semantic_class::starts_with_class(morau.surface.as_ref(), SemClass::AheadMoraePrefix);
    let past = rest.iter().any(|t| t.is_ta_aux() || t.is_lemma(pos::AUX_VERB, "たら"));
    if potential && !past {
        return false;
    }
    let tail_ok = rest.iter().all(|t| {
        (t.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(t, SemClass::AheadTailAuxLemma)
            && !t.form.is(JaForm::Volitional)
            && !t.form.is(JaForm::Imperative))
            || t.is(pos::FINAL_PARTICLE)
            || t.is(pos::NOMINALIZING_PARTICLE)
    });
    tail_ok && is_clause_final(env, offset)
}

pub fn morau_listener_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let function = segment.function(tokens);
    let Some(at) = function.windows(2).position(|pair| {
        pair[0].is_te_de()
            && pair[1].is_receive_benefactive_aux()
            && pair[1].form.is(JaForm::Volitional)
    }) else {
        return false;
    };
    let causative = function[..at]
        .iter()
        .any(|t| t.is_causative_aux());
    let rest = &function[at + 2..];
    !causative && (rest.is_empty() || matches!(rest, [ka] if ka.is_surface(pos::FINAL_PARTICLE, "か")))
}

pub fn has_passive_aux(tokens: &[Token], span: &NormalizedSpan) -> bool {
    bunsetsu::span_tokens(tokens, span)
        .iter()
        .any(|token| token.is_passive_aux())
}

pub fn ends_in_copula(tokens: &[Token], segment: &Bunsetsu) -> bool {
    bunsetsu::span_tokens(tokens, &segment.function)
        .iter()
        .any(|token| token.is_da_or_desu_aux())
}

pub fn has_skippable_function(tokens: &[Token], segment: &Bunsetsu) -> bool {
    match bunsetsu::span_tokens(tokens, &segment.function) {
        [] => true,
        [particle] => {
            (particle.is(pos::CASE_PARTICLE)
                && semantic_class::has_sym(particle.surface.sym(), SemClass::AheadSkipCaseSurface))
                || particle.is_surface(pos::ADVERBIAL_PARTICLE, "まで")
        }
        _ => false,
    }
}

pub fn predicate_is_move_verb(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let in_content = segment
        .content(tokens)
        .iter()
        .find(|token| token.is(pos::VERB))
        .is_some_and(takes_purpose_ni);
    let in_function = segment.content(tokens).first().is_some_and(|verb| {
        verb.is(pos::VERB)
            && semantic_class::has_exact_lemma(verb, SemClass::AheadMoveVerbLemma)
    }) && bunsetsu::span_tokens(tokens, &segment.function).windows(2).any(|pair| {
        pair[0].is_te_de()
            && pair[1].is(pos::VERB)
            && semantic_class::has_exact_lemma(&pair[1], SemClass::TeComeGoVerbLemma)
    });
    in_content || in_function
}

pub fn class_hits(span: &[Token], surface: crate::symbols::SymbolId) -> [bool; 4] {
    const CLASSES: [SemClass; 4] = [
        SemClass::KotoFrequencyAdverb,
        SemClass::KotoNegAdverb,
        SemClass::ForcedManner,
        SemClass::KotoOftenAdverb,
    ];
    let mut bits = semantic_class::classes_sym(surface);
    for token in span {
        bits = bits.union(semantic_class::classes_sym(token.lemma.sym()));
    }
    CLASSES.map(|class| bits.contains(class))
}

enum ClauseStep {
    Skip,
    Other,
    Classify,
}

fn quote_inside_noun_modifier(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    segments[at].kind == BunsetsuKind::Predicate
        && closes_quote(tokens, &segments[at])
        && at + 1 < segments.len()
        && opens_noun_phrase(tokens, segments, at + 1)
}

fn is_complement_clause(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).iter().any(Token::is_quote_particle)
}

fn is_nominalized_clause(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    segments[at].function(tokens).iter().any(|token| token.is(pos::NOMINALIZING_PARTICLE))
        || segments[at + 1]
            .content(tokens)
            .first()
            .is_some_and(|head| head.is_formal_noun() || head.is_nominalizer_noun())
}

fn is_adnominal_modifier(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    let segment = &segments[at];
    match segment.kind {
        BunsetsuKind::Independent => {
            segment.function.is_empty()
                && segment.content(tokens).first().is_some_and(|word| word.is(pos::ADNOMINAL))
        }
        BunsetsuKind::Predicate => {
            (opens_noun_phrase(tokens, segments, at)
                && !is_complement_clause(tokens, segment)
                && !is_nominalized_clause(tokens, segments, at))
                || quote_inside_noun_modifier(tokens, segments, at)
        }
        _ => false,
    }
}

fn is_bracket_run(tokens: &[Token], segment: &Bunsetsu, is_member: fn(&str) -> bool) -> bool {
    segment.kind == BunsetsuKind::Symbol
        && tokens[segment.span.start..segment.span.end].iter().all(|token| is_member(&token.surface))
}

fn is_lone_nominal(segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Nominal && segment.function.is_empty()
}

fn nominal_run_start(segments: &[Bunsetsu], end: usize) -> usize {
    segments[..end].iter().rposition(|segment| !is_lone_nominal(segment)).map_or(0, |at| at + 1)
}

fn nominal_run_end(segments: &[Bunsetsu], start: usize) -> usize {
    segments[start..].iter().position(|segment| !is_lone_nominal(segment)).map_or(segments.len(), |at| start + at)
}

fn is_quoted_nominal_part(tokens: &[Token], segments: &[Bunsetsu], at: usize) -> bool {
    let is_bracket = |index: Option<usize>, is_member: fn(&str) -> bool| {
        index.and_then(|index| segments.get(index)).is_some_and(|segment| is_bracket_run(tokens, segment, is_member))
    };
    let segment = &segments[at];
    let content = if is_bracket(Some(at), is_opening_punctuation) {
        at + 1..nominal_run_end(segments, at + 1)
    } else if is_lone_nominal(segment) {
        nominal_run_start(segments, at)..nominal_run_end(segments, at)
    } else if is_bracket(Some(at), is_closing_bracket_punct) {
        nominal_run_start(segments, at)..at
    } else {
        return false;
    };
    !content.is_empty()
        && is_bracket(content.start.checked_sub(1), is_opening_punctuation)
        && is_bracket(Some(content.end), is_closing_bracket_punct)
}

fn main_clause_step(env: &FactData, at: usize) -> ClauseStep {
    let (tokens, segments) = (env.tokens, env.segments);
    let segment = &segments[at];
    if is_plain_vacant_slot(env.origins, segment) {
        return ClauseStep::Skip;
    }
    if is_quoted_nominal_part(tokens, segments, at) {
        return ClauseStep::Skip;
    }
    if env.symbols[at].intersects(SymbolMask::HAS_SENTENCE_END)
        || (is_symbol_segment(segment) && !is_comma_span(tokens, &segment.span))
        || quote_particle_follows_comma(tokens, segments, at)
    {
        return ClauseStep::Other;
    }
    match segment.kind {
        BunsetsuKind::Predicate | BunsetsuKind::Nominal
            if (closes_quote(tokens, segment) && !quote_inside_noun_modifier(tokens, segments, at))
                || quote_follows_after_marks(tokens, segments, at) =>
        {
            ClauseStep::Other
        }
        BunsetsuKind::Predicate
            if opens_noun_phrase(tokens, segments, at) && is_symbolic_nominal(tokens, &segments[at + 1]) =>
        {
            ClauseStep::Other
        }
        BunsetsuKind::Predicate | BunsetsuKind::Nominal if closes_clause(env, at) => {
            ClauseStep::Classify
        }
        _ => ClauseStep::Skip,
    }
}

fn is_supposed_past(env: &FactData, at: usize) -> bool {
    let (tokens, segments) = (env.tokens, env.segments);
    opens_noun_phrase(tokens, segments, at)
        && is_past_predicate(tokens, &segments[at])
        && segments[at + 1].content(tokens).first().is_some_and(|head| head.lemma.as_ref() == "筈")
}

pub fn main_clause_from(env: &FactData, from: usize) -> grammar::MainClause {
    let (tokens, segments) = (env.tokens, env.segments);
    for at in from..segments.len() {
        if is_supposed_past(env, at) {
            return grammar::MainClause::Conjecture;
        }
        match main_clause_step(env, at) {
            ClauseStep::Skip => {}
            ClauseStep::Other => return grammar::MainClause::Other,
            ClauseStep::Classify => {
                return main_clause_of(tokens, &segments[at], is_clause_final(env, at));
            }
        }
    }
    grammar::MainClause::Other
}

fn marks_argument_only(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .function(tokens)
        .iter()
        .all(|token| token.is(pos::CASE_PARTICLE) || token.is(pos::BINDING_PARTICLE))
}

fn marks_subject(tokens: &[Token], segment: &Bunsetsu) -> bool {
    marks_nominative(tokens, segment)
        || segment
            .function(tokens)
            .last()
            .is_some_and(|particle| particle.is_lemma(pos::BINDING_PARTICLE, "は"))
}

fn marks_nominative(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).last().is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "が"))
}

fn has_modal_tail(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let all: Vec<&Token> = segment.content(tokens).iter().chain(segment.function(tokens)).collect();
    let after_past = all
        .iter()
        .rposition(|token| token.is_ta_aux())
        .map_or(&[][..], |at| &all[at + 1..]);
    let modal_inside = all.iter().any(|token| {
        token.is(pos::NOMINALIZING_PARTICLE)
            || token.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
            || token.is_lemma(pos::AUX_VERB, "たい")
    });
    modal_inside || !after_past.iter().all(|token| token.is(pos::FINAL_PARTICLE))
}

fn leaves_unrealised(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let all = || segment.content(tokens).iter().chain(segment.function(tokens));
    let nearly_done = all().zip(all().skip(1)).any(|(verb, sou)| {
        (verb.is(pos::VERB) || verb.is(pos::AUX_VERB)) && sou.is_appearance_sou()
    });
    let perhaps = all().any(|token| token.surface.as_ref() == "かも")
        || all().zip(all().skip(1)).any(|(ka, mo)| ka.surface.as_ref() == "か" && mo.surface.as_ref() == "も");
    nearly_done || perhaps
}

fn is_ongoing_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment
        .content(tokens)
        .iter()
        .skip(1)
        .chain(segment.function(tokens))
        .any(te_aux::is_iru_auxiliary)
}

fn is_descriptive_predicate(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.kind != BunsetsuKind::Predicate
        || segment.content(tokens).last().is_none_or(|head| !head.is(pos::VERB))
}

fn is_action_without_subject(tokens: &[Token], segment: &Bunsetsu, subject_marked: bool) -> bool {
    !subject_marked
        && segment.kind == BunsetsuKind::Predicate
        && segment.content(tokens).last().is_some_and(|head| {
            head.is(pos::VERB) && !semantic_class::has_exact_lemma(head, SemClass::QuoteVerbFactive)
        })
}

fn ends_sentence_after(tokens: &[Token], segments: &[Bunsetsu], symbols: &[SymbolMask], at: usize) -> bool {
    let visible = |index: &usize| {
        !is_symbol_segment(&segments[*index]) || symbols[*index].intersects(SymbolMask::HAS_ANY_CHAR)
    };
    (at + 1..segments.len()).find(visible).is_none_or(|next| {
        is_symbol_segment(&segments[next]) && !is_comma_span(tokens, &segments[next].span)
    })
}

pub fn adjacent_main_clause_from(env: &FactData, from: usize) -> grammar::AdjacentMainClause {
    use grammar::{AdjacentMainClause, MainClause};
    let (tokens, segments) = (env.tokens, env.segments);
    let mut subject_marked = false;
    let mut nominative_marked = false;
    for at in from..segments.len() {
        let segment = &segments[at];
        match main_clause_step(env, at) {
            ClauseStep::Other => return AdjacentMainClause::Other,
            ClauseStep::Skip => match segment.kind {
                BunsetsuKind::Symbol => {}
                BunsetsuKind::Nominal | BunsetsuKind::Adverbial if marks_argument_only(tokens, segment) => {
                    subject_marked |= marks_subject(tokens, segment);
                    nominative_marked |= marks_nominative(tokens, segment);
                }
                _ if is_adnominal_modifier(tokens, segments, at) => {}
                _ => return AdjacentMainClause::Other,
            },
            ClauseStep::Classify => {
                if !ends_sentence_after(tokens, segments, env.symbols, at)
                    || closes_with_conjunction(tokens, segment)
                    || has_modal_tail(tokens, segment)
                {
                    return AdjacentMainClause::Other;
                }
                return match main_clause_of(tokens, segment, true) {
                    MainClause::PastPlain | MainClause::PastUnrealised | MainClause::PastNegated
                        if is_descriptive_predicate(tokens, segment) =>
                    {
                        AdjacentMainClause::Descriptive
                    }
                    MainClause::PastPlain | MainClause::PastUnrealised | MainClause::PastNegated
                        if is_ongoing_predicate(tokens, segment) =>
                    {
                        if subject_marked {
                            AdjacentMainClause::Ongoing
                        } else {
                            AdjacentMainClause::Consequent
                        }
                    }
                    MainClause::PastPlain if is_action_without_subject(tokens, segment, subject_marked) => {
                        AdjacentMainClause::Action
                    }
                    MainClause::PastPlain | MainClause::PastUnrealised | MainClause::PastNegated => AdjacentMainClause::Finding,
                    MainClause::PastPerceiving if nominative_marked => AdjacentMainClause::Finding,
                    _ => AdjacentMainClause::Other,
                };
            }
        }
    }
    AdjacentMainClause::Other
}
