use crate::token::pos;
use crate::ja_form::JaForm;
use super::*;
use super::context::is_vocative;
use super::bunsetsu::is_da_auxiliary_de_ja;
use super::ir::{self, Rel};
use crate::transfer::grammar::predicate_chain::finish::is_volitional_act;
use crate::transfer::grammar::{AfterBreakMood, conj_tail_head};
use crate::semantic_class::{self, SemClass};

const SHORT_FRAGMENT_CHARS: usize = 3;

fn is_comma_token(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && token.surface.chars().all(|c| "、,".contains(c))
}

fn is_kana_only(token: &Token) -> bool {
    token.surface.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー' | '〜' | '~' | '…'))
}

fn is_short_fragment(chunk: &[Token]) -> bool {
    !chunk.is_empty()
        && !chunk.iter().any(Token::is_predicate_word)
        && chunk.iter().all(is_kana_only)
        && chunk.iter().map(|t| t.surface.chars().count()).sum::<usize>() <= SHORT_FRAGMENT_CHARS
}

fn is_interjection_chunk(chunk: &[Token]) -> bool {
    !chunk.is_empty() && chunk.iter().all(|t| t.is(pos::INTERJECTION))
}

fn closes_with_plain_particles(tail: &[Token]) -> bool {
    tail.iter().all(|t| t.is_final_particle_of(SemClass::FinalYoNeNaWaLemma))
}

fn closes_sentence(rest: &[Token]) -> bool {
    let particles_len = rest.iter().take_while(|t| t.is(pos::FINAL_PARTICLE)).count();
    let (particles, symbols) = rest.split_at(particles_len);
    closes_with_plain_particles(particles)
        && symbols.iter().all(|t| t.is(pos::SUPPLEMENTARY_SYMBOL) && !is_comma_token(t))
}

fn is_reason_relation(relation: ir::FrameEnding) -> bool {
    [Rel::Reason, Rel::Sequence].into_iter().any(|reason| relation == ir::relation(reason))
}

fn is_explanatory_copula(tokens: &[Token], index: usize) -> bool {
    index > 0 && tokens[index].has_da_or_desu_lemma() && tokens[index - 1].is_explanatory_no()
}

fn is_explanatory_no_de(tokens: &[Token], index: usize) -> bool {
    is_explanatory_copula(tokens, index)
        && is_da_auxiliary_de_ja(&tokens[index])
        && tokens[index].surface.as_ref() == "で"
}

fn clause_predicate_index(tokens: &[Token], last_index: usize) -> usize {
    match last_index.checked_sub(2) {
        Some(before_no) if is_explanatory_copula(tokens, last_index) => before_no,
        _ => last_index,
    }
}

fn ends_in_past(tokens: &[Token], last_index: usize) -> bool {
    tokens[clause_predicate_index(tokens, last_index)].is_ta_aux()
}

fn closes_with_reason(tokens: &[Token], last_index: usize, tail: &[Token]) -> bool {
    let connective_closes = conj_tail_head(tail).is_some_and(|(relation, head_len)| {
        is_reason_relation(relation) && closes_sentence(&tail[head_len..])
    });
    let no_de_closes = is_explanatory_no_de(tokens, last_index) && closes_sentence(tail);
    connective_closes || no_de_closes
}

fn segment_containing(segments: &[Bunsetsu], index: usize) -> Option<&Bunsetsu> {
    segments.iter().find(|segment| segment.span.start <= index && index < segment.span.end)
}

fn attempts_own_action(clause: &[Token]) -> bool {
    clause.iter().any(|token| {
        token.is(pos::VERB_NON_INDEPENDENT)
            && semantic_class::has_exact_lemma(token, SemClass::MiruMiseruLemma)
    })
}

fn narrates_own_action(tokens: &[Token], segment: &Bunsetsu, last_index: usize) -> bool {
    ends_in_past(tokens, last_index)
        && is_volitional_act(&tokens[segment.content.start..segment.content.end])
}

fn names_own_subject(tokens: &[Token], segments: &[Bunsetsu], last_index: usize) -> bool {
    segments.iter().any(|segment| {
        segment.kind == BunsetsuKind::Nominal
            && segment.span.end <= last_index
            && matches!(segment.function(tokens), [ga] if ga.is_surface(pos::CASE_PARTICLE, "が"))
    })
}

fn continues_own_action(tokens: &[Token], segments: &[Bunsetsu], last_index: usize) -> bool {
    let acts_again = segment_containing(segments, last_index).is_some_and(|segment| {
        attempts_own_action(&tokens[segment.span.start..segment.span.end])
            || narrates_own_action(tokens, segment, last_index)
    });
    acts_again && !names_own_subject(tokens, segments, last_index)
}

fn permission_judgement_index(tokens: &[Token], last_index: usize) -> usize {
    let index = clause_predicate_index(tokens, last_index);
    if index > 0 && tokens[index].has_da_or_desu_lemma() { index - 1 } else { index }
}

fn grants_permission(tokens: &[Token], last_index: usize, tail: &[Token]) -> bool {
    let index = permission_judgement_index(tokens, last_index);
    let judges_good = tokens[index].lemma_before_choice() == "良い" && !tokens[index].form.is(JaForm::Conditional);
    let before = &tokens[..index];
    let act = match before {
        [act @ .., te, mo] if te.is_te_de() && mo.is_surface(pos::BINDING_PARTICLE, "も") => act,
        [act @ .., te] if te.is_te_de() => act,
        _ => return false,
    };
    let permits_act = act.last().is_some_and(|token| token.lemma_before_choice() != "ない");
    judges_good && permits_act && closes_with_plain_particles(tail_particles(tail))
}

fn tail_particles(tail: &[Token]) -> &[Token] {
    let len = tail.iter().take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL)).count();
    &tail[..len]
}

fn is_request_predicate(last: &Token, tail: &[Token]) -> bool {
    if last.form.is(JaForm::Imperative) {
        return true;
    }
    if last.form.is(JaForm::Volitional) && !last.has_da_or_desu_lemma() {
        return true;
    }
    match tail.split_first() {
        Some((first, rest)) if first.is_te_de() => closes_with_plain_particles(rest),
        Some((first, rest)) if first.is_lemma(pos::FINAL_PARTICLE, "な") => closes_with_plain_particles(rest),
        _ => false,
    }
}

fn predicate_indices(tokens: &[Token], segments: &[Bunsetsu]) -> Vec<usize> {
    segments
        .iter()
        .flat_map(|segment| match segment.kind {
            BunsetsuKind::Predicate => segment.span.start..segment.span.end,
            BunsetsuKind::Nominal => segment.function.start..segment.function.end,
            _ => 0..0,
        })
        .filter(|&index| tokens[index].is_predicate_word())
        .collect()
}

fn is_fragment_particle(token: &Token) -> bool {
    (token.is(pos::FINAL_PARTICLE)
        && !semantic_class::has_exact_lemma(token, SemClass::KaKashiraLemma))
        || token.is_quote_particle()
        || token.is_surface(pos::CASE_PARTICLE, "って")
}

fn has_only_fragment_particles(tokens: &[Token], segments: &[Bunsetsu]) -> bool {
    segments.iter().all(|segment| {
        tokens[segment.function.start..segment.function.end].iter().all(is_fragment_particle)
    })
}

pub fn is_single_request(tokens: &[Token], segments: &[Bunsetsu]) -> bool {
    let mut predicates = segments.iter().filter(|segment| segment.kind == BunsetsuKind::Predicate);
    let only_predicate = predicates.next().is_some() && predicates.next().is_none();
    only_predicate
        && !segments.iter().any(|segment| tokens[segment.span.start..segment.span.end].iter().any(is_comma_token))
        && classify_after_break(tokens, segments) == AfterBreakMood::Request
        && asks_listener(tokens, segments)
}

fn asks_listener(tokens: &[Token], segments: &[Bunsetsu]) -> bool {
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
        return false;
    };
    let clause = &tokens[first.span.start..last.span.end];
    let Some(verb) = clause.iter().rposition(Token::is_predicate_word) else {
        return false;
    };
    let tail = &clause[verb + 1..];
    match clause[verb].form {
        form if form.is(JaForm::Imperative) => true,
        form if form.is(JaForm::Volitional) => {
            let drawn_out = tail.iter().take_while(|token| token.is(pos::SUPPLEMENTARY_SYMBOL)).count();
            closes_with_plain_particles(&tail[drawn_out..])
        }
        _ => tail.first().is_some_and(Token::is_te_de) && !narrates_in_brackets(tokens, last.span.end),
    }
}

fn narrates_in_brackets(tokens: &[Token], end: usize) -> bool {
    tokens[..end].iter().rfind(|token| token.is(pos::BRACKET)).is_some_and(|token| {
        token.surface.starts_with(['(', '（', '〔', '['])
    })
}

pub fn classify_after_break(tokens: &[Token], segments: &[Bunsetsu]) -> AfterBreakMood {
    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
        return AfterBreakMood::Fragment;
    };
    let rest = &tokens[first.span.start..last.span.end];
    let first_chunk_len = rest.iter().position(is_comma_token).unwrap_or(rest.len());
    let first_chunk = &rest[..first_chunk_len];
    if first.kind == BunsetsuKind::Nominal && first.function.is_empty() && is_vocative(tokens, first) {
        return AfterBreakMood::Fragment;
    }
    let predicates = predicate_indices(tokens, segments);
    let Some(&last_index) = predicates.last() else {
        return if has_only_fragment_particles(tokens, segments) {
            AfterBreakMood::Fragment
        } else {
            AfterBreakMood::Statement
        };
    };
    let asks_politely = first_chunk.first().is_some_and(|token| token.lemma.as_ref() == "下さる");
    if is_interjection_chunk(first_chunk) || is_short_fragment(first_chunk) || asks_politely {
        return AfterBreakMood::Fragment;
    }
    let last_token = &tokens[last_index];
    let tail = &tokens[last_index + 1..last.span.end];
    if is_request_predicate(last_token, tail) || grants_permission(tokens, last_index, tail) {
        AfterBreakMood::Request
    } else if closes_with_reason(tokens, last_index, tail)
        && !continues_own_action(tokens, segments, last_index)
    {
        AfterBreakMood::Reason
    } else if ends_in_past(tokens, last_index) {
        AfterBreakMood::Narration
    } else {
        AfterBreakMood::Statement
    }
}
