use super::finish;
use super::te_aux::is_negation_morpheme;
use crate::ja_form::{FormVariant, JaForm};
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::bunsetsu::word_merge::is_function_word;
use crate::transfer::context::punct::{
    CLOSING_BRACKET_ONLY_PUNCT, EXCLAMATION_MARKS, SENTENCE_END_MARKS, is_comma_surface,
    is_dialogue_elongation,
};
use crate::transfer::grammar::{
    MoodSite, final_particle_mood, has_interrogative_before, is_sentence_stop, mood_token_before,
};
use crate::transfer::ir::{FrameEnding, KaClosing};
use crate::Token;

pub type NodeSpan = (usize, usize);

const QUESTION_KA_RUN_SITE: MoodSite = MoodSite::Predicate { after_verb_terminal: false };

fn reads_as_question_ka_run(run_before: Option<&Token>, run: &[Token]) -> bool {
    run.first().is_some_and(|token| token.is_lemma(pos::FINAL_PARTICLE, "か"))
        && final_particle_mood(run_before, run, QUESTION_KA_RUN_SITE)
            == Some((FrameEnding::QUESTION, run.len()))
}

fn question_ka_index(tokens: &[Token], (start, end): NodeSpan) -> Option<usize> {
    let node = tokens.get(start..end)?;
    let run_start = node
        .iter()
        .rposition(|token| !token.is(pos::FINAL_PARTICLE))
        .map_or(start, |before_run| start + before_run + 1);
    (run_start..end).find(|&index| {
        let run_before = mood_token_before(tokens, index);
        reads_as_question_ka_run(run_before, &tokens[index..end])
    })
}

pub fn node_ends_with_ka(tokens: &[Token], span: NodeSpan) -> bool {
    question_ka_index(tokens, span).is_some()
}

pub fn ka_follows_nominalizer(tokens: &[Token], span: NodeSpan) -> bool {
    question_ka_index(tokens, span)
        .and_then(|ka| ka.checked_sub(1).filter(|&before| before >= span.0))
        .and_then(|before| tokens.get(before))
        .is_some_and(|token| token.is(pos::NOMINALIZING_PARTICLE))
}

fn ends_asked_clause(token: &Token) -> bool {
    is_sentence_stop(token)
        || token.is(pos::BRACKET_OPEN)
        || (!token.is_vacant() && token.surface.chars().all(|mark| CLOSING_BRACKET_ONLY_PUNCT.contains(mark)))
}

fn is_guess_aux(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && token.form.is(JaForm::Volitional)
}

fn ends_negated_predicate(token: &Token) -> bool {
    !is_guess_aux(token)
        && (token.is_nai() || token.is_ta_aux() || token.is_n_negation() || token.is_desu_aux())
}

fn is_explanation_no(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "の") || token.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
}

pub fn asks_in_bare_form(tokens: &[Token], node_start: usize) -> bool {
    let rest = tokens.get(node_start..).unwrap_or(&[]);
    let clause_end = rest.iter().position(ends_asked_clause).unwrap_or(rest.len());
    let mut from_end = rest[..clause_end]
        .iter()
        .rev()
        .filter(|token| !(token.is(pos::SUPPLEMENTARY_SYMBOL) || is_dialogue_elongation(token)));
    match from_end.next() {
        Some(ka) if ka.is_lemma(pos::FINAL_PARTICLE, "か") => !from_end.next().is_some_and(is_guess_aux),
        Some(last) => is_explanation_no(last) || ends_negated_predicate(last),
        None => false,
    }
}

pub fn node_content_and_function(tokens: &[Token], (start, end): NodeSpan) -> (&[Token], &[Token]) {
    let node = tokens.get(start..end).unwrap_or(&[]);
    let content_end =
        node.iter().rposition(|token| !is_function_word(token)).map_or(0, |head| head + 1);
    node.split_at(content_end)
}

pub fn node_asks_volitional_act(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, function) = node_content_and_function(tokens, span);
    finish::is_volitional_act(content)
        && !function.iter().any(Token::is_passive_aux)
        && !ka_follows_nominalizer(tokens, span)
}

pub fn node_invites_by_negation(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, function) = node_content_and_function(tokens, span);
    finish::names_negated_invitation(content, function)
}

pub fn node_asks_listener_to_give(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, _) = node_content_and_function(tokens, span);
    matches!(
        content,
        [.., te, giver]
            if te.is_te_de()
                && semantic_class::has_sym(giver.lemma.sym(), SemClass::KudasaruGivingVerb)
    )
}

pub fn ka_closing_of(
    tokens: &[Token],
    span: NodeSpan,
    third_person_subject: impl FnOnce() -> bool,
    second_person_argument: impl FnOnce() -> bool,
    in_choice_pair: impl FnOnce() -> bool,
) -> Option<KaClosing> {
    if !node_ends_with_ka(tokens, span) {
        return None;
    }
    let (_, end) = span;
    let closes_sentence = |token: &Token| {
        token.surface.chars().any(|character| SENTENCE_END_MARKS.contains(&character))
    };
    let trails_ka = |token: &Token| {
        is_dialogue_elongation(token)
            || (token.is(pos::SUPPLEMENTARY_SYMBOL) && !is_comma_surface(&token.surface))
    };
    let exclaims = |token: &Token| {
        token.surface.chars().any(|character| EXCLAMATION_MARKS.contains(&character))
    };
    let after_ka = tokens.get(end..).unwrap_or(&[]);
    let closing_at = after_ka.iter().position(closes_sentence).unwrap_or(after_ka.len());
    let (trail, closing) = after_ka.split_at(closing_at);
    let clause_after_comma = trail
        .split_first()
        .filter(|(first, _)| is_comma_surface(&first.surface))
        .map(|(_, clause)| clause);
    if let Some(clause) = clause_after_comma {
        return (reads_as_self_suggestion(tokens, span, clause)
            && !third_person_subject()
            && !second_person_argument()
            && !in_choice_pair())
        .then_some(KaClosing::Statement);
    }
    if !trail.iter().all(trails_ka) {
        return None;
    }
    let exclaimed = closing
        .iter()
        .take_while(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
        .any(exclaims);
    Some(if exclaimed && ka_clause_has_degree_cue(tokens, end) {
        KaClosing::Exclamation
    } else if exclaimed
        && ka_follows_predicate_nominalizer(tokens, span)
        && !third_person_subject()
    {
        KaClosing::Rebuke
    } else {
        KaClosing::Statement
    })
}

fn heads_quote_verb(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, _) = node_content_and_function(tokens, span);
    content
        .last()
        .is_some_and(|head| semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteVerbCore))
}

fn is_negated_predicate(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, function) = node_content_and_function(tokens, span);
    function.iter().any(is_negation_morpheme)
        || content.last().is_some_and(|head| head.form.variant == FormVariant::Hatsuonbin)
}

fn is_name_run_member(token: &Token) -> bool {
    token.is(pos::NOUN) || token.is(pos::ADJECTIVAL_NOUN) || token.is(pos::SUFFIX_NOMINAL)
}

fn is_abusive_vocative_clause(clause: &[Token]) -> bool {
    let name_end = clause.iter().rposition(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL));
    name_end.is_some_and(|last| {
        let name = &clause[..=last];
        name.iter().all(is_name_run_member)
            && name.iter().any(|token| {
                semantic_class::has_sym(token.lemma.sym(), SemClass::AbusiveVocativeNoun)
            })
    })
}

fn reads_as_self_suggestion(tokens: &[Token], span: NodeSpan, clause_after_comma: &[Token]) -> bool {
    node_asks_volitional_act(tokens, span)
        && !is_negated_predicate(tokens, span)
        && !is_abusive_vocative_clause(clause_after_comma)
        && !heads_quote_verb(tokens, span)
        && !has_interrogative_before(tokens, span.1)
}

fn ka_clause_has_degree_cue(tokens: &[Token], end: usize) -> bool {
    let before_ka = tokens.get(..end).unwrap_or(&[]);
    for (index, token) in before_ka.iter().enumerate().rev() {
        let concessive_te_mo = token.is_surface(pos::BINDING_PARTICLE, "も")
            && index
                .checked_sub(1)
                .and_then(|before| before_ka.get(before))
                .is_some_and(Token::is_te_de);
        let ends_sentence = token
            .surface
            .chars()
            .any(|character| character != '…' && SENTENCE_END_MARKS.contains(&character));
        if token.is(pos::PERIOD) || ends_sentence || concessive_te_mo {
            return false;
        }
        if semantic_class::has_sym(token.lemma.sym(), SemClass::DegreeCueLemma) {
            return true;
        }
    }
    false
}

fn ka_follows_predicate_nominalizer(tokens: &[Token], span: NodeSpan) -> bool {
    let (content, function) = node_content_and_function(tokens, span);
    ka_follows_nominalizer(tokens, span)
        && content.last().is_some_and(|host| host.is(pos::VERB) || host.is(pos::ADJECTIVE))
        && !function.iter().any(Token::is_da_or_desu_aux)
}
