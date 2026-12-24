use crate::transfer::grammar::QuoteFollow;
use super::explanation_tail::{TailEnding, TailQuery};
use super::*;

struct CopulaTail<'a> {
    run_before: Option<&'a Token>,
    tail: &'a [Token],
    polite: bool,
    is_da: bool,
    next: ClauseSite,
    quote: QuoteFollow<'a>,
}

type CopulaStage = fn(&CopulaTail<'_>) -> Option<TailEnding>;

const COPULA_STAGES: &[CopulaStage] = &[
    try_mono_kkeol,
    try_embedded_question,
    try_question_ka,
    try_quotative_question,
    try_quotative_to,
    try_hearsay_to_particle,
    try_licensed_to_particle,
    try_tte_ba,
    try_tte_alone,
    try_na_tte,
    try_final_particle_mood,
    try_conjunction,
];

pub fn copula_tail_ending(query: &TailQuery<'_>) -> Option<TailEnding> {
    let first = query.first;
    let is_ja_da = query.next.is_final()
        && query.rest.len() == 1
        && (first.is_da_aux() || first.is_lemma(pos::CASE_PARTICLE, "で"))
        && semantic_class::has_sym(first.surface.sym(), SemClass::JaSurface);
    let is_da = first.is_copula(CopulaForm::Plain) || is_ja_da;
    let is_desu = is_explanation_desu(first);
    if !is_da && !is_desu {
        return None;
    }
    if query.rest.len() == 1 {
        return Some((FrameEnding::ASSERTIVE, is_desu, false));
    }
    let tail = explanation_tail_body(&query.rest[1..], is_desu);
    let copula = CopulaTail {
        run_before: mood_token_before(query.rest, query.rest.len() - tail.len()),
        tail,
        polite: is_desu,
        is_da,
        next: query.next,
        quote: query.quote,
    };
    COPULA_STAGES.iter().find_map(|stage| stage(&copula))
}

fn explanation_tail_body(tail: &[Token], is_desu: bool) -> &[Token] {
    match tail {
        [no, after @ ..]
            if is_desu
                && !after.is_empty()
                && is_not_that_no(no)
                && !no.has_wave_dash() =>
        {
            after
        }
        _ => tail,
    }
}

fn is_tte(token: &Token) -> bool {
    token.is_surface(pos::ADVERBIAL_PARTICLE, "って")
}

pub fn is_hearsay_final(token: &Token) -> bool {
    let sa_na_yo = semantic_class::has_sym(token.surface.sym(), SemClass::SaNaYoFinalSurface);
    (token.is(pos::FINAL_PARTICLE) && sa_na_yo) || token.is_surface(pos::ADVERBIAL_PARTICLE, "か")
}

fn try_mono_kkeol(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [mon, after @ ..] = copula.tail
        && mon.is_lemma(pos::FINAL_PARTICLE, "もの")
        && !mon.has_wave_dash()
        && finals_or_empty(after)
    {
        let ending = finalize_at_utterance_end(ir::KKEOL, copula.tail, &copula.next);
        return Some((ending, copula.polite, false));
    }
    None
}

fn try_embedded_question(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if copula.is_da
        && let [ka, after @ ..] = copula.tail
        && ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か")
        && !ka.has_wave_dash()
        && finals_or_empty(after)
    {
        return Some((ir::EMBEDDED_QUESTION_PLAIN, copula.polite, false));
    }
    None
}

fn try_question_ka(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    match copula.tail {
        [ka] if ka.is_lemma(pos::FINAL_PARTICLE, "か") => Some((FrameEnding::QUESTION, copula.polite, false)),
        _ => None,
    }
}

fn try_quotative_question(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [ka, quote] = copula.tail
        && ka.is_ka_particle()
        && !ka.has_wave_dash()
        && (quote.is_to_case_particle() || is_tte(quote))
    {
        return Some((ir::quotative(QuoteMood::Question), copula.polite, false));
    }
    None
}

fn try_quotative_to(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [to] = copula.tail
        && (to.is_surface(pos::CASE_PARTICLE, "と")
            || (to.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
                && (copula.quote.licenses_tte_quote() || copula.next.is_final_or_comma())))
    {
        return Some((ir::quotative(QuoteMood::Declarative), copula.polite, false));
    }
    None
}

fn try_hearsay_to_particle(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if copula.next.is_final_or_comma()
        && let [to, particle] = copula.tail
        && to.is_enumeration_to()
        && is_hearsay_final(particle)
    {
        return Some((FrameEnding::HEARSAY, copula.polite, false));
    }
    None
}

fn try_licensed_to_particle(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [to, particle] = copula.tail
        && copula.quote.licenses_tte_quote()
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && let Some(kind) = quote_particle_tail_kind(particle)
    {
        return Some((kind, copula.polite, false));
    }
    None
}

fn try_tte_ba(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [tte, ba] = copula.tail
        && is_tte(tte)
        && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
    {
        return Some((ir::insistent(QuoteMood::Declarative), copula.polite, false));
    }
    None
}

fn try_tte_alone(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [tte] = copula.tail
        && is_tte(tte)
    {
        let ending = if copula.quote.licenses_tte_quote() {
            ir::quotative(QuoteMood::Declarative)
        } else {
            FrameEnding::HEARSAY
        };
        return Some((ending, copula.polite, false));
    }
    None
}

fn try_na_tte(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    if let [na, tte] = copula.tail
        && na.is_surface(pos::FINAL_PARTICLE, "な")
        && is_tte(tte)
    {
        return Some((ir::WONDER_EXCLAIM, copula.polite, false));
    }
    None
}

fn try_final_particle_mood(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    let site = MoodSite::Predicate { after_verb_terminal: false };
    if let Some((mood, consumed)) =
        final_particle_mood(copula.run_before, copula.tail, site)
        && consumed == copula.tail.len()
    {
        return Some((mood, copula.polite, false));
    }
    None
}

fn try_conjunction(copula: &CopulaTail<'_>) -> Option<TailEnding> {
    let (conn, head_len) = conj_tail_head(copula.tail)?;
    let conn = if ir::is_relation(conn, Rel::And) { ir::relation(Rel::Reason) } else { conn };
    let conn_rest = &copula.tail[head_len..];
    if finals_or_empty(conn_rest) {
        let ending = finalize_connective(conn, copula.tail, &copula.next);
        return Some((ending, copula.polite, false));
    }
    None
}
