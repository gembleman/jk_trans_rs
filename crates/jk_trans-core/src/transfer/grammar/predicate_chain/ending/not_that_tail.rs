use super::explanation_tail::TailEnding;
use super::*;
use crate::transfer::grammar::predicate_chain::pattern::is_ka_any;
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark as is_ka_final;

struct NotThatQuery<'a> {
    tail: &'a [Token],
    formal: bool,
    sentence_final: bool,
    next_is_question_punct: bool,
    bare: ir::NotThatEnd,
}

type KindStage = fn(&NotThatQuery<'_>) -> Option<ir::NotThatEnd>;

const KIND_STAGES: &[KindStage] = &[
    try_empty_or_single,
    try_pair,
    try_triple,
    try_triple_after_no,
    try_quadruple,
    try_darou_widened,
    try_extended,
];

pub fn not_that_tail_ending(
    tail: &[Token],
    formal: bool,
    nai_renyou: bool,
    sentence_final: bool,
    next_is_question_punct: bool,
) -> Option<TailEnding> {
    if nai_renyou {
        return nai_renyou_ending(tail, formal, next_is_question_punct);
    }
    let kind = tail_kind(tail, formal, sentence_final, next_is_question_punct)?;
    Some((ir::not_that(formal, kind, false), false, false))
}

pub fn tail_asks_wonder_or_question(
    tail: &[Token],
    sentence_final: bool,
    next_is_question_punct: bool,
) -> bool {
    tail_kind(tail, false, sentence_final, next_is_question_punct)
        .is_some_and(|kind| kind.asks_wonder_or_question())
}

fn tail_kind(
    tail: &[Token],
    formal: bool,
    sentence_final: bool,
    next_is_question_punct: bool,
) -> Option<ir::NotThatEnd> {
    let query = NotThatQuery {
        tail,
        formal,
        sentence_final,
        next_is_question_punct,
        bare: ir::NotThatEnd::bare(next_is_question_punct),
    };
    KIND_STAGES.iter().find_map(|stage| stage(&query))
}

fn nai_renyou_ending(tail: &[Token], formal: bool, next_is_question_punct: bool) -> Option<TailEnding> {
    let question_tail = ir::not_that(formal, ir::NotThatEnd::bare(true), false);
    let connective_tail = ir::not_that(formal, ir::NotThatEnd::CONNECTIVE, false);
    let connective_or_question = if next_is_question_punct { question_tail } else { connective_tail };
    let ending = match tail {
        [] => connective_or_question,
        [t] if t.is_te_de() => connective_or_question,
        [t, desu] | [t, desu, _]
            if t.is_te_de()
                && desu.is_desu_aux()
                && is_explanation_desu(desu)
                && tail.get(2).is_none_or(is_ka_final) =>
        {
            ir::not_that(formal, ir::NotThatEnd::POLITE, false)
        }
        [t, rest @ ..] if t.is_te_de() && trailing_final_particles_only(rest) => connective_or_question,
        _ => return None,
    };
    Some((ending, false, false))
}

fn is_yo(t: &Token) -> bool {
    t.is_lemma(pos::FINAL_PARTICLE, "よ") && !t.has_wave_dash()
}

fn is_kashira(t: &Token) -> bool {
    t.is_lemma(pos::FINAL_PARTICLE, "かしら") && !t.has_wave_dash()
}

fn is_darou(t: &Token) -> bool {
    t.is_da_aux() && t.form.is(JaForm::Volitional)
}

fn is_tte_quote(t: &Token) -> bool {
    t.is_tte_surface_quote()
}

fn is_ne_na_yo(t: &Token) -> bool {
    t.is_ne_final_without_wave_mark() || t.is_na_final_without_wave_mark() || is_yo(t)
}

fn single_ka_kind(query: &NotThatQuery<'_>) -> ir::NotThatEnd {
    if query.formal && !query.sentence_final {
        ir::NotThatEnd::EMBEDDED_QUESTION
    } else if !query.sentence_final && query.tail[0].is(pos::ADVERBIAL_PARTICLE) {
        ir::NotThatEnd::WONDER
    } else if query.formal && !query.next_is_question_punct {
        ir::NotThatEnd::ISNT
    } else {
        query.bare
    }
}

fn try_empty_or_single(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    let bare = query.bare;
    let formal = query.formal;
    match query.tail {
        [] => Some(bare),
        [t] if t.is_lemma(pos::FINAL_PARTICLE, "の") => Some(bare),
        [t] if is_yo(t) => Some(bare),
        [t] if is_ka_any(t) => Some(single_ka_kind(query)),
        [t] if is_kashira(t) => Some(ir::NotThatEnd::WONDER),
        [desu] if is_explanation_desu(desu) => Some(ir::NotThatEnd::POLITE),
        [deshou] if deshou.is_desu_volitional() => Some(ir::NotThatEnd::POLITE_GUESS),
        [t] if t.is_desho_casual() => Some(ir::NotThatEnd::CASUAL_GUESS),
        [darou] if is_darou(darou) => Some(ir::NotThatEnd::CASUAL_GUESS),
        [tte] if !formal && is_tte_quote(tte) => Some(ir::NotThatEnd::QUOTED),
        _ => None,
    }
}

fn try_pair(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    let formal = query.formal;
    match query.tail {
        [deshi, ta] if is_polite_past(deshi, ta) => Some(ir::NotThatEnd::POLITE_PAST),
        [no, ka] if is_not_that_no(no) && is_ka_final(ka) => {
            let casual_marked = !formal && query.next_is_question_punct;
            Some(if casual_marked { query.bare } else { ir::NotThatEnd::ISNT })
        }
        [ka, na] if is_ka_final(ka) && na.is_na_final_without_wave_mark() => Some(ir::NotThatEnd::WONDER),
        [ks, ne] if is_kashira(ks) && ne.is_ne_final_without_wave_mark() => Some(ir::NotThatEnd::WONDER),
        [desu, ka] if is_explanation_desu(desu) && is_ka_final(ka) => Some(ir::NotThatEnd::POLITE),
        [deshou, ka] if deshou.is_desu_volitional() && is_ka_final(ka) => {
            Some(ir::NotThatEnd::POLITE_WONDER)
        }
        [deshou, ne] if deshou.is_desu_volitional() && ne.is_ne_final_without_wave_mark() => {
            Some(ir::NotThatEnd::POLITE_GUESS)
        }
        [darou, na] if is_darou(darou) && na.is_na_final_without_wave_mark() => Some(ir::NotThatEnd::CASUAL_GUESS),
        [darou, ne] if is_darou(darou) && ne.is_ne_final_without_wave_mark() => Some(ir::NotThatEnd::CASUAL_GUESS),
        [ka, mo] if !formal && is_ka_any(ka) && mo.is_mo_particle() => Some(ir::NotThatEnd::MAYBE),
        [n, de]
            if !formal
                && is_not_that_no(n)
                && (de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で") || de.is_de_copula()) =>
        {
            Some(ir::NotThatEnd::REASONED)
        }
        [ka, to] if is_ka_any(ka) && to.is_to_case_particle() => Some(ir::NotThatEnd::QUOTE_WONDER),
        [ka, tte] if is_ka_any(ka) && is_tte_quote(tte) => Some(ir::NotThatEnd::QUOTE_WONDER),
        [no, deshou] if !formal && is_not_that_no(no) && deshou.is_desu_volitional() => {
            Some(ir::NotThatEnd::POLITE_GUESS)
        }
        [no, desu] if formal && is_not_that_no(no) && is_explanation_desu(desu) => {
            Some(ir::NotThatEnd::POLITE)
        }
        [no, ks] if !formal && is_not_that_no(no) && is_kashira(ks) => Some(ir::NotThatEnd::WONDER),
        [no, darou] if !formal && is_not_that_no(no) && is_darou(darou) => {
            Some(ir::NotThatEnd::CASUAL_GUESS)
        }
        _ => None,
    }
}

fn is_polite_past(deshi: &Token, ta: &Token) -> bool {
    deshi.is_copula(CopulaForm::PolitePast) && ta.is_ta_aux()
}

fn is_degree_kurai(token: &Token) -> bool {
    token.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::KuraiSurface)
}

fn is_ke_recall(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "け") && token.surface.ends_with("っけ")
}

fn try_triple(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    let formal = query.formal;
    match query.tail {
        [deshi, ta, ke] if is_polite_past(deshi, ta) && is_ke_recall(ke) => {
            Some(ir::NotThatEnd::POLITE_PAST_RECALL)
        }
        [deshi, ta, ka] if is_polite_past(deshi, ta) && is_ka_final(ka) => {
            Some(ir::NotThatEnd::POLITE_PAST)
        }
        [no, ka, na]
            if no.is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
                && is_ka_final(ka)
                && na.is_na_final_without_wave_mark() =>
        {
            Some(ir::NotThatEnd::WONDER)
        }
        [desu, ka, ne] if is_explanation_desu(desu) && is_ka_final(ka) && ne.is_ne_final_without_wave_mark() => {
            Some(ir::NotThatEnd::POLITE)
        }
        [desu, yo, ne] if is_explanation_desu(desu) && is_yo(yo) && ne.is_ne_final_without_wave_mark() => {
            Some(ir::NotThatEnd::POLITE_CONFIRM)
        }
        [ka, mo, x] if !formal && is_ka_any(ka) && mo.is_mo_particle() && is_ne_na_yo(x) => {
            Some(ir::NotThatEnd::MAYBE)
        }
        [ka, mo, desu] if !formal && is_ka_any(ka) && mo.is_mo_particle() && is_explanation_desu(desu) => {
            Some(ir::NotThatEnd::MAYBE_POLITE)
        }
        [ka, to, ka2] if is_ka_any(ka) && to.is_to_case_particle() && is_ka_any(ka2) => {
            Some(ir::NotThatEnd::WONDER_ENUM)
        }
        [no, ka, quote]
            if !formal
                && is_not_that_no(no)
                && is_ka_any(ka)
                && (quote.is_to_case_particle() || is_tte_quote(quote)) =>
        {
            Some(ir::NotThatEnd::QUOTE_WONDER)
        }
        [ka, tte, kurai] if !formal && is_ka_any(ka) && is_tte_quote(tte) && is_degree_kurai(kurai) => {
            Some(ir::NotThatEnd::WONDER_DEGREE)
        }
        [deshou, ka, quote]
            if deshou.is_desu_volitional()
                && is_ka_any(ka)
                && (quote.is_to_case_particle() || is_tte_quote(quote)) =>
        {
            Some(ir::NotThatEnd::QUOTE_WONDER)
        }
        [ka, na, tte] if is_ka_final(ka) && na.is_na_final_without_wave_mark() && is_tte_quote(tte) => {
            Some(ir::NotThatEnd::QUOTE_WONDER_NA)
        }
        [ka, na, to] if is_ka_final(ka) && na.is_na_final_without_wave_mark() && to.is_to_case_particle() => {
            Some(ir::NotThatEnd::QUOTE_WONDER_NA)
        }
        _ => None,
    }
}

fn try_triple_after_no(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    let formal = query.formal;
    match query.tail {
        [no, deshou, ne]
            if !formal && is_not_that_no(no) && deshou.is_desu_volitional() && ne.is_ne_final_without_wave_mark() =>
        {
            Some(ir::NotThatEnd::POLITE_GUESS)
        }
        [no, deshou, ka]
            if !formal && is_not_that_no(no) && deshou.is_desu_volitional() && is_ka_final(ka) =>
        {
            Some(ir::NotThatEnd::POLITE_WONDER)
        }
        [no, desu, ka]
            if formal && is_not_that_no(no) && is_explanation_desu(desu) && is_ka_final(ka) =>
        {
            Some(ir::NotThatEnd::POLITE)
        }
        [no, deshou, ka]
            if formal && is_not_that_no(no) && deshou.is_desu_volitional() && is_ka_final(ka) =>
        {
            Some(ir::NotThatEnd::POLITE_WONDER)
        }
        [no, ka, mo] if formal && is_not_that_no(no) && is_ka_any(ka) && mo.is_mo_particle() => {
            Some(ir::NotThatEnd::MAYBE)
        }
        [no, darou, na] if !formal && is_not_that_no(no) && is_darou(darou) && na.is_na_final_without_wave_mark() => {
            Some(ir::NotThatEnd::CASUAL_GUESS)
        }
        [no, darou, ne] if !formal && is_not_that_no(no) && is_darou(darou) && ne.is_ne_final_without_wave_mark() => {
            Some(ir::NotThatEnd::CASUAL_GUESS)
        }
        _ => None,
    }
}

fn try_quadruple(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    match query.tail {
        [ka, na, tte, kurai]
            if !query.formal
                && is_ka_final(ka)
                && na.is_na_final_without_wave_mark()
                && is_tte_quote(tte)
                && is_degree_kurai(kurai) =>
        {
            Some(ir::NotThatEnd::WONDER_DEGREE)
        }
        [ka, mo, desu, ne]
            if !query.formal
                && is_ka_any(ka)
                && mo.is_mo_particle()
                && is_explanation_desu(desu)
                && (ne.is_ne_final_without_wave_mark() || is_yo(ne)) =>
        {
            Some(ir::NotThatEnd::MAYBE_POLITE)
        }
        _ => None,
    }
}

fn try_darou_widened(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    not_that_darou_widened(query.tail, query.sentence_final)
}

fn try_extended(query: &NotThatQuery<'_>) -> Option<ir::NotThatEnd> {
    not_that_tail_extended(query.tail, query.formal, query.bare)
}
