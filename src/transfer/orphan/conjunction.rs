use jk_trans_text::kanji_char::is_unified_kanji;
use crate::semantic_class::{self, SemClass};
use crate::token::{CopulaForm, pos};
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{is_comma_surface, is_question_surface};
use crate::transfer::surface_marks::follows_free_aside;
use super::*;

struct ConjunctionInput<'a> {
    start: usize,
    span: &'a [Token],
    next: Option<&'a Token>,
    origins: Origins<'a>,
    segment_end: usize,
    prev_comma: bool,
    at_edge: bool,
    rest: &'a [Token],
}

type ConjunctionStage = for<'a> fn(&ConjunctionInput<'a>) -> Option<&'static str>;

const CONJUNCTION_STAGES: [ConjunctionStage; 10] = [
    try_ne_ijanai,
    try_kara_reason,
    try_comma_led_particle,
    try_kara_tte_koso,
    try_kedo_ga,
    try_no_continuation,
    try_nara_de_mo,
    try_tsuka_nado_de_ha,
    try_da_tte_tara,
    try_bare_ne,
];

fn is_kedo_token(token: &Token) -> bool {
    token.is(pos::CONJUNCTIVE_PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::ConjHeadKedo)
}

fn is_ne_or_sa(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::FinalNeSa)
}

fn starts_after_aside(tokens: &[Token], segment: &Bunsetsu, origins: Origins) -> bool {
    let start = segment.span.start;
    follows_free_aside(tokens, start) && origins.gap_before(start)
}

const ANGLE_BRACKET_PAIRS: [(&str, &str); 2] = [("<", ">"), ("≪", "≫")];

fn is_unopened_angle_mark(tokens: &[Token], at: usize) -> bool {
    let mark = tokens[at].surface.as_ref();
    let Some(&(open, close)) = ANGLE_BRACKET_PAIRS.iter().find(|(_, close)| mark == *close) else {
        return false;
    };
    let depth = tokens[..at].iter().fold(0usize, |depth, token| match token.surface.as_ref() {
        surface if surface == open => depth + 1,
        surface if surface == close => depth.saturating_sub(1),
        _ => depth,
    });
    depth == 0
}

fn previous_allows_conjunction(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let start = segment.span.start;
    if start == 0 {
        return true;
    }
    let previous = &tokens[start - 1];
    (is_punctuation(previous)
        && (!is_closing_bracket_punct(&previous.surface)
            || is_unopened_angle_mark(tokens, start - 1)))
        || (previous.is(pos::INTERJECTION)
            && matches!(
                bunsetsu::span_tokens(tokens, &segment.span),
                [da, tte] if is_orphan_da_terminal(da) && tte.is_tte_surface_quote()
            ))
}

pub(in crate::transfer) fn orphan_conjunction_translation(
    tokens: &[Token],
    segment: &Bunsetsu,
    origins: Origins,
) -> Option<&'static str> {
    let after_aside = starts_after_aside(tokens, segment, origins);
    if !after_aside && !previous_allows_conjunction(tokens, segment) {
        return None;
    }
    let start = segment.span.start;
    let input = ConjunctionInput {
        start,
        span: bunsetsu::span_tokens(tokens, &segment.span),
        next: tokens.get(segment.span.end),
        origins,
        segment_end: segment.span.end,
        prev_comma: start > 0 && tokens[start - 1].is(pos::COMMA),
        at_edge: start == 0 || after_aside || tokens[start - 1].is_sentence_end_mark(),
        rest: &tokens[segment.span.end..],
    };
    CONJUNCTION_STAGES.iter().find_map(|stage| stage(&input))
}

fn is_ne_followed_by_content(input: &ConjunctionInput<'_>, head: &Token) -> bool {
    let (origins, segment_end) = (input.origins, input.segment_end);
    !is_punctuation(head)
        && (origins.gap_before(segment_end)
            || ((origins.line_text().starts_with("ねー")
                || origins.line_text().starts_with("ねえ")
                || origins.line_text().starts_with("ねぇ"))
                && (head.is(pos::NOUN)
                    || (head.is(pos::PRONOUN) && (head.surface.chars().count() >= 2
                        || head.surface.chars().any(is_unified_kanji)))
                    || head.is(pos::ADNOMINAL)
                    || head.is(pos::ADJECTIVAL_NOUN)
                    || (head.is(pos::ADVERB) && !semantic_class::has(&head.surface.replace('ー', ""), SemClass::PersonSuffixWord))))
            || ((head.is(pos::NOUN_COMMON) || head.is(pos::ADJECTIVAL_NOUN_GENERAL))
                && head.surface.chars().count() >= 2
                && (head.surface.chars().any(is_unified_kanji)
                    || (head.is(pos::ADJECTIVAL_NOUN_GENERAL) && head.lemma.as_str().contains('-') && head.surface == head.orth_base
                        && head.surface.chars().all(|c| ('\u{30a1}'..='\u{30ff}').contains(&c))))))
}

fn try_ne_ijanai(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [ne] if input.start == 0
            && ne.is_surface(pos::FINAL_PARTICLE, "ね")
            && input.origins.line_text().starts_with('ね')
            && input.next.is_some_and(|head| is_ne_followed_by_content(input, head)) =>
        {
            Some("있잖아")
        }
        _ => None,
    }
}

fn try_kara_reason(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    let next = input.next;
    match input.span {
        [da, kara, desu, rest @ ..]
            if input.at_edge
                && is_orphan_da_terminal(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && desu.is_copula(CopulaForm::Polite)
                && next.is_none_or(is_punctuation)
                && (rest.is_empty()
                    || matches!(rest, [yo] if yo.is_surface(pos::FINAL_PARTICLE, "よ"))) =>
        {
            Some("그렇기 때문이에요")
        }
        [da, kara, rest @ ..]
            if !input.prev_comma
                && is_orphan_da_or_desu(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && let Some(found) = orphan_cause_no_ka(rest, next, false) =>
        {
            Some(found)
        }
        [da, ta, kara, rest @ ..]
            if !input.prev_comma
                && is_orphan_da_sokuon(da)
                && ta.is_ta_aux()
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && let Some(found) = orphan_cause_no_ka(rest, next, true) =>
        {
            Some(found)
        }
        _ => None,
    }
}

fn try_comma_led_particle(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    let before_comma = input.next.is_some_and(|next| next.is(pos::COMMA));
    match input.span {
        [ja]
            if ja.surface.as_ref() == "じゃ"
                && (ja.is(pos::CASE_PARTICLE) || ja.is_da_aux())
                && before_comma =>
        {
            Some("그럼")
        }
        [sa] if sa.is_surface(pos::FINAL_PARTICLE, "さ") && before_comma => Some("자"),
        _ => None,
    }
}

fn try_kara_tte_koso(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [da, kara] if is_orphan_da_or_desu(da) && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") => {
            Some("그러니까")
        }
        [da, kara, tte]
            if is_orphan_da_terminal(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && tte.is_tte_surface_quote() =>
        {
            Some("그렇다고 해서")
        }
        [de, mo, da, kara, tte]
            if de.is_surface(pos::CASE_PARTICLE, "で")
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && is_orphan_da_terminal(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && tte.is_tte_surface_quote() =>
        {
            Some("근데 그렇다고 해서")
        }
        [da, kara, koso]
            if is_orphan_da_or_desu(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && koso.is_surface(pos::BINDING_PARTICLE, "こそ") =>
        {
            Some("그렇기 때문에")
        }
        [nara, ba, koso]
            if nara.is_plain_conditional_da()
                && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
                && koso.is_surface(pos::BINDING_PARTICLE, "こそ") =>
        {
            Some("그렇기에")
        }
        [nara, koso] if nara.is_plain_conditional_da() && koso.is_surface(pos::BINDING_PARTICLE, "こそ") => Some("그렇기에"),
        _ => None,
    }
}

fn try_kedo_ga(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    let before_comma = input.next.is_some_and(|next| next.is(pos::COMMA));
    match input.span {
        [da, tail] if is_orphan_da_or_desu(da) && is_kedo_token(tail) => Some("하지만"),
        [da, kedo, ne] if is_orphan_da_or_desu(da) && is_kedo_token(kedo) && is_ne_or_sa(ne) && before_comma => {
            Some("하지만 말이야")
        }
        [kedo, ne] if is_kedo_token(kedo) && is_ne_or_sa(ne) && before_comma => Some("하지만 말이야"),
        [da, kedo, mo]
            if is_orphan_da_or_desu(da)
                && kedo.is_surface(pos::CONJUNCTIVE_PARTICLE, "けれど")
                && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            Some("하지만")
        }
        [da, ga]
            if is_orphan_da_or_desu(da)
                && ga.is_surface(pos::CONJUNCTIVE_PARTICLE, "が")
                && ga.lemma.as_ref() == "が" =>
        {
            Some("하지만")
        }
        _ => None,
    }
}

fn try_no_continuation(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [na, no, de]
            if na.is_plain_adnominal_da()
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && is_orphan_da_de(de) =>
        {
            Some("그래서")
        }
        [na, no, ni]
            if na.is_plain_adnominal_da()
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && ni.is_surface(pos::CASE_PARTICLE, "に") =>
        {
            Some("그런데")
        }
        [na, no, ka, more @ ..]
            if na.is_plain_adnominal_da()
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && ka.surface.as_ref() == "か"
                && let Some(found) = orphan_bare_no_ka(more, input.next, input.at_edge) =>
        {
            Some(found)
        }
        [na, no, kashira, more @ ..]
            if (input.at_edge || input.prev_comma)
                && na.is_plain_adnominal_da()
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && kashira.is_surface(pos::FINAL_PARTICLE, "かしら")
                && more.iter().all(|token| token.is(pos::FINAL_PARTICLE)) =>
        {
            Some("그런 걸까")
        }
        _ => None,
    }
}

fn is_orphan_de_mo_before_nai(span: &[Token], next: Option<&Token>) -> bool {
    matches!(span, [de, mo] if is_orphan_de(de) && mo.is_surface(pos::BINDING_PARTICLE, "も"))
        && next.is_some_and(Token::is_nai_adjective)
}

pub(in crate::transfer) fn orphan_de_mo_negates_next(tokens: &[Token], segment: &Bunsetsu) -> bool {
    is_orphan_de_mo_before_nai(
        bunsetsu::span_tokens(tokens, &segment.span),
        tokens.get(segment.span.end),
    )
}

fn try_nara_de_mo(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [nara] if nara.is_plain_conditional_da() => Some("그럼"),
        [nara, ba] if nara.is_plain_conditional_da() && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => Some("그렇다면"),
        [de, mo, da, tara]
            if is_orphan_de(de)
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && is_orphan_da_sokuon(da)
                && tara.is_tara_aux() =>
        {
            Some("근데 그렇다면")
        }
        [desu, no, de]
            if is_orphan_desu(desu)
                && desu.form.is_plain(JaForm::Adnominal)
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && is_orphan_da_de(de) =>
        {
            Some("그래서")
        }
        [desu, tara] if desu.is_copula(CopulaForm::PolitePast) && tara.is_tara_aux() => Some("그럼"),
        [_, _] if is_orphan_de_mo_before_nai(input.span, input.next) => Some("그렇지도"),
        [de, mo] if is_orphan_de(de) && mo.is_surface(pos::BINDING_PARTICLE, "も") => Some("근데"),
        [de, mo, tail]
            if is_orphan_de(de)
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && tail.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(tail.surface.sym(), SemClass::FinalNeSa) =>
        {
            Some("근데")
        }
        [de, mo, da, kara, ka]
            if is_orphan_de(de)
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && is_orphan_da_or_desu(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && ka.surface.as_ref() == "か" =>
        {
            Some("근데 그래서인가")
        }
        _ => None,
    }
}

fn try_tsuka_nado_de_ha(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [tsu, ka]
            if tsu.surface.as_ref() == "つ"
                && ka.surface.as_ref() == "か"
                && input.next.is_some_and(|next| next.is(pos::COMMA)) =>
        {
            Some("그보다")
        }
        [nado, ha]
            if nado.is_surface(pos::ADVERBIAL_PARTICLE, "など")
                && ha.is_lemma(pos::BINDING_PARTICLE, "は")
                && input.next.is_some_and(|next| !is_punctuation(next)) =>
        {
            Some("같은 건")
        }
        [de, ha] if is_orphan_de(de) && ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some("그럼"),
        [de1, ha1, de2, ha2]
            if is_orphan_de(de1)
                && ha1.is_lemma(pos::BINDING_PARTICLE, "は")
                && is_orphan_de(de2)
                && ha2.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            Some("그럼")
        }
        _ => None,
    }
}

fn gives_reason_with_kara(rest: &[Token]) -> bool {
    let sentence = rest.iter().position(Token::is_sentence_end_mark).map_or(rest, |end| &rest[..end]);
    sentence
        .iter()
        .rev()
        .find(|token| !token.is_vacant() && !token.is(pos::FINAL_PARTICLE) && !token.is(pos::SUPPLEMENTARY_SYMBOL))
        .is_some_and(|token| token.is_surface(pos::CONJUNCTIVE_PARTICLE, "から"))
}

fn try_da_tte_tara(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [da, tte] if is_orphan_da_terminal(da) && tte.is_tte_surface_quote() => {
            Some(if input.at_edge && !gives_reason_with_kara(input.rest) { "아니" } else { "그야" })
        }
        [da, tara] if is_orphan_da_sokuon(da) && tara.is_tara_aux() => Some("그럼"),
        [da, kara, ne]
            if is_orphan_da_or_desu(da)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && ne.is(pos::FINAL_PARTICLE)
                && ne.surface.as_ref() == "ね"
                && input.next.is_some_and(is_punctuation) =>
        {
            Some("그러니까 말이야")
        }
        _ => None,
    }
}

fn try_bare_ne(input: &ConjunctionInput<'_>) -> Option<&'static str> {
    match input.span {
        [ne] if ne.is(pos::FINAL_PARTICLE) && ne.lemma.as_ref() == "ね" => match input.next {
            Some(next) if is_punctuation(next) => match next.surface.as_ref() {
                s if is_question_surface(s) && ne.surface.as_ref() != "ね" => Some("그렇지"),
                s if is_comma_surface(s) && ne.surface.as_ref() != "ね" => Some("있잖아"),
                s if is_comma_surface(s) => Some("있지"),
                _ => Some("그치"),
            },
            None => Some("그치"),
            _ => None,
        },
        _ => None,
    }
}
