use crate::token::{CopulaForm, pos};
use super::super::tail::darou::is_ne_na;
use super::adnominal::{TailStep, tail_stage};
use super::*;

#[derive(Clone, Copy)]
enum DakeTail {
    Bare,
    Final(FrameEnding),
    Guess,
    Past,
    Adnominal,
    AsMuchTopic,
    TteTopic,
    Relation(Rel),
    With(Option<Particle>),
    QuoteFocus(Particle),
    Isnt,
    Toka,
    WonderQuote,
    Negated(NegatedCopula),
}

#[derive(Clone, Copy)]
pub(super) enum NegatedCopula {
    Final,
    Past,
    Replace,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum DakeHost {
    Plain,
    Quoted,
}

pub(super) fn is_dake(token: &Token) -> bool {
    token.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
}

pub(super) fn is_plain_copula(token: &Token) -> bool {
    token.is_copula(CopulaForm::Plain) || token.is_copula(CopulaForm::Polite)
}

fn is_past_copula(token: &Token) -> bool {
    token.is_copula_past()
}

pub(super) fn is_no_or_n_particle_surface(token: &Token) -> bool {
    token.is(pos::PARTICLE) && semantic_class::has_sym(token.surface.sym(), SemClass::NominalizerNoNSurface)
}

pub(super) fn is_de_form(token: &Token) -> bool {
    token.is_de_copula_or_case()
}

fn is_gozaru(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "御座る") && token.form.is(JaForm::Continuative)
}

fn is_polite_masu(token: &Token) -> bool {
    token.is_masu() && token.form.is(JaForm::Terminal)
}

pub(super) fn is_ja_form(token: &Token) -> bool {
    token.is_ja_copula_or_case()
}

pub(super) fn is_nai(token: &Token) -> bool {
    token.is_nai_adjective()
        && (token.form.is(JaForm::Terminal) || token.form.is(JaForm::Adnominal))
}

fn polite_of(copula: &Token) -> bool {
    copula.has_desu_lemma()
}

fn copula_close(copula: Option<&Token>, after: &[Token]) -> Option<(DakeTail, bool)> {
    let polite = copula.is_some_and(polite_of);
    if finals_or_empty(after) {
        return Some((DakeTail::Final(FrameEnding::DECLARATIVE), polite));
    }
    let (conn, len) = conj_tail_head(after)?;
    let rel = ir::DAKE_RELATIONS.into_iter().find(|rel| ir::is_relation(conn, *rel))?;
    finals_or_empty(&after[len..]).then_some((DakeTail::Relation(rel), polite))
}

pub fn plain_host(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input
        .cform_before_or_head(state.cursor)
        .is_some_and(|form| form.function.ends_clause())
}

fn next_is_attributive_predicate(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    next.kind() == Some(BunsetsuKind::Predicate)
        && next
            .function_first_token
            .or(next.content_last_token)
            .is_some_and(|token| token.form.is(JaForm::Adnominal))
}

fn nominal_or_open_next(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    next.head_is_nominal
        || next.is_comma()
        || next.is_final()
        || next.punct.ellipsis_only_next
        || next_is_attributive_predicate(input)
}

pub fn next_is_benefit(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| {
        semantic_class::has_base(&token.lemma, SemClass::DakeBenefit)
            || semantic_class::has_sym(token.surface.sym(), SemClass::DakeBenefit)
    })
}

fn next_is_nounlike_sentence_end(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::NounlikeSentenceEnd)
    })
}

tail_stage!(pub fn adnominal_tail_dake_benefit(_input, _state, _rest) {
    TailStep::claim(1, ir::ONLY_WITH_ALSO)
});

pub fn adjectival_noun_head(state: &ChainState, input: &ChainInput<'_>) -> bool {
    state.cursor == 0 && input.content.last().is_some_and(|head| head.is(pos::ADJECTIVAL_NOUN))
}

fn parse_tail(tail: &[Token], input: &ChainInput<'_>, host: DakeHost) -> Option<(DakeTail, bool)> {
    match tail {
        [] if host == DakeHost::Plain
            && input.after_token.is_some_and(|token| trailing_final_particles_only(std::slice::from_ref(token))) =>
        {
            Some((DakeTail::Final(FrameEnding::DECLARATIVE), false))
        }
        [] => Some((DakeTail::Bare, false)),
        [no] if no.is_surface(pos::CASE_PARTICLE, "の") && nominal_or_open_next(input) => {
            Some((DakeTail::Adnominal, false))
        }
        [no, ni] if no.is_surface(pos::CASE_PARTICLE, "の") && ni.is_surface(pos::CASE_PARTICLE, "に") => {
            Some((DakeTail::Relation(Rel::Background), false))
        }
        [jan] if jan.is_lemma(pos::FINAL_PARTICLE, "じゃん") => Some((DakeTail::Final(FrameEnding::REMINDER), false)),
        [copula, more @ ..] if is_plain_copula(copula) => copula_close(Some(copula), more),
        [copula, ta, more @ ..] if is_past_copula(copula) && ta.is_ta_aux() && finals_or_empty(more) => {
            Some((DakeTail::Past, polite_of(copula)))
        }
        [na, no, ni]
            if na.is_na_surface_copula()
                && is_no_or_n_particle_surface(no)
                && ni.is_surface(pos::CASE_PARTICLE, "に") =>
        {
            Some((DakeTail::Relation(Rel::Background), false))
        }
        [na, no, more @ ..]
            if na.is_na_surface_copula() && is_no_or_n_particle_surface(no) =>
        {
            match more {
                [copula, after @ ..] if is_plain_copula(copula) => {
                    copula_close(Some(copula), after)
                }
                after => copula_close(None, after),
            }
        }
        [tte] if host == DakeHost::Plain && is_tte_or_tsuu(tte) && input.ctx.next.kind() == Some(BunsetsuKind::Predicate) => {
            Some((DakeTail::TteTopic, false))
        }
        [wa] if host == DakeHost::Plain
            && wa.is_lemma(pos::BINDING_PARTICLE, "は")
            && input.next_first().is_some_and(|next| next.lemma.as_ref() == "有る") =>
        {
            Some((DakeTail::AsMuchTopic, false))
        }
        [de] if is_de_form(de) => Some((DakeTail::With(None), false)),
        [de, finals @ ..] if is_de_form(de) && trailing_final_particles_only(finals) => {
            Some((DakeTail::Relation(Rel::Reason), false))
        }
        [de] if is_de_form(de)
            && input.after_token.is_some_and(|token| trailing_final_particles_only(std::slice::from_ref(token))) =>
        {
            Some((DakeTail::Relation(Rel::Reason), false))
        }
        [de, gozai, masu, more @ ..]
            if is_de_form(de) && is_gozaru(gozai) && is_polite_masu(masu) && finals_or_empty(more) =>
        {
            Some((DakeTail::Final(FrameEnding::DECLARATIVE), true))
        }
        [de, wa] if is_de_form(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some((DakeTail::With(Some(Particle::Topic)), false))
        }
        [de, mo] if is_de_form(de) && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some((DakeTail::With(Some(Particle::Also)), false))
        }
        [ja] if is_ja_form(ja) && !input.next_first().is_some_and(|next| next.lemma_untagged() == "無い") => {
            Some((DakeTail::With(Some(Particle::Topic)), false))
        }
        [de, wa, nai, ka] if is_de_form(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") && is_nai(nai) && is_ka_any(ka) => {
            Some((DakeTail::Isnt, false))
        }
        [de, wa, nai, no, ka]
            if is_de_form(de)
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && is_nai(nai)
                && is_no_or_n_particle_surface(no)
                && is_ka_any(ka) =>
        {
            Some((DakeTail::Isnt, false))
        }
        [ja, nai, ka] if is_ja_form(ja) && is_nai(nai) && is_ka_any(ka) => Some((DakeTail::Isnt, false)),
        [to, ka] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") => {
            Some((DakeTail::Toka, false))
        }
        [ka, to] if is_ka_any(ka) && to.is_surface(pos::CASE_PARTICLE, "と") && input.closes_or_symbol() => {
            Some((DakeTail::WonderQuote, false))
        }
        [to, wa] if host == DakeHost::Plain && to.is_surface(pos::CASE_PARTICLE, "と") && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some((DakeTail::QuoteFocus(Particle::Topic), false))
        }
        [to, mo] if host == DakeHost::Plain && to.is_surface(pos::CASE_PARTICLE, "と") && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some((DakeTail::QuoteFocus(Particle::Also), false))
        }
        [da, more @ ..] => {
            let (used, mood, polite) = darou_noun_tail(da, more, DarouSite::of(input))?;
            if used != more.len() {
                return None;
            }
            Some((mood.map_or(DakeTail::Guess, DakeTail::Final), polite))
        }
    }
}

fn plain_ending(tail: DakeTail, input: &ChainInput<'_>) -> Option<FrameEnding> {
    Some(match tail {
        DakeTail::Bare => {
            let next = &input.ctx.next;
            if next_is_nounlike_sentence_end(input) {
                return Some(ir::only_mood(FrameEnding::DECLARATIVE));
            }
            let noun_follows = next.content_first_token.is_some_and(|token| {
                [pos::NOUN, pos::PRONOUN, pos::ADNOMINAL, pos::PREFIX].into_iter().any(|class| token.is(class))
            });
            let particle_follows = input.after_token.is_some_and(|token| token.is(pos::PARTICLE));
            return (next.next_is_nominal()
                && noun_follows
                && !particle_follows
                && !next.is_comma()
                && !next.follow.nyan_tail())
                .then_some(ir::AS_MUCH_AS);
        }
        DakeTail::AsMuchTopic => ir::AS_MUCH_TOPIC,
        DakeTail::TteTopic => ir::only_quote_no(Particle::Topic),
        DakeTail::Final(mood) => ir::only_mood(mood),
        DakeTail::Guess => ir::ONLY_GUESS,
        DakeTail::Past => ir::ONLY_PAST,
        DakeTail::Adnominal => ir::ONLY_ADNOMINAL,
        DakeTail::Relation(rel) => ir::only_relation(rel),
        DakeTail::With(None) => ir::ONLY_WITH,
        DakeTail::With(Some(Particle::Also)) => ir::ONLY_WITH_ALSO,
        DakeTail::With(Some(_)) => ir::ONLY_WITH_TOPIC,
        DakeTail::QuoteFocus(Particle::Also) => ir::ONLY_QUOTE_ALSO,
        DakeTail::QuoteFocus(_) => ir::ONLY_QUOTE_TOPIC,
        DakeTail::Isnt => ir::ONLY_ISNT,
        DakeTail::Toka => ir::ONLY_TOKA,
        DakeTail::WonderQuote => ir::ONLY_WONDER_QUOTE,
        DakeTail::Negated(_) => return None,
    })
}

fn quoted_ending(tail: DakeTail) -> Option<FrameEnding> {
    Some(match tail {
        DakeTail::Bare => ir::QUOTE_DAKE_BARE,
        DakeTail::Final(mood) => ir::quote_dake_mood(mood),
        DakeTail::Past => ir::QUOTE_DAKE_PAST,
        DakeTail::Adnominal => ir::QUOTE_DAKE_ADNOMINAL,
        DakeTail::Relation(rel) => ir::quote_dake_relation(rel),
        DakeTail::With(None) => ir::QUOTE_DAKE_WITH,
        DakeTail::With(Some(Particle::Also)) => ir::QUOTE_DAKE_WITH_ALSO,
        DakeTail::With(Some(_)) => ir::QUOTE_DAKE_WITH_TOPIC,
        DakeTail::Guess => ir::QUOTE_DAKE_GUESS,
        DakeTail::QuoteFocus(_)
        | DakeTail::Isnt
        | DakeTail::Toka
        | DakeTail::WonderQuote
        | DakeTail::Negated(_)
        | DakeTail::AsMuchTopic
        | DakeTail::TteTopic => return None,
    })
}

tail_stage!(pub fn adnominal_tail_dake_tail(input, _state, rest) {
    let (host, tail) = match rest {
        [dake, tail @ ..] if is_dake(dake) => (DakeHost::Plain, tail),
        [_, _, tail @ ..] => (DakeHost::Quoted, tail),
        _ => return TailStep::Pass,
    };
    let Some((shape, polite)) = parse_tail(tail, input, host) else { return TailStep::Pass };
    let Some(ending) = (match host {
        DakeHost::Plain => plain_ending(shape, input),
        DakeHost::Quoted => quoted_ending(shape),
    }) else { return TailStep::Pass };
    TailStep::claim_polite(rest.len(), ending, polite)
});

#[derive(Clone, Copy, Eq, PartialEq)]
enum CopulaHead {
    JustDid,
    Purpose,
}

pub fn host_verb_reads_tame_as_cause(state: &ChainState, input: &ChainInput<'_>) -> bool {
    last_token_before(input, state.cursor)
        .is_some_and(|token| semantic_class::has_base(&token.lemma, SemClass::TameCauseVerb))
}

fn copula_head(rest: &[Token]) -> Option<(CopulaHead, &[Token])> {
    let [head, tail @ ..] = rest else { return None };
    let kind = if super::mood::bakari_only::is_bakari(head) { CopulaHead::JustDid } else { CopulaHead::Purpose };
    Some((kind, tail))
}

fn is_conditional_nara(token: &Token) -> bool {
    token.is_da_aux() && token.surface.as_ref() == "なら"
}

fn is_to_areba(to: &Token, are: &Token, ba: &Token) -> bool {
    to.surface.as_ref() == "と"
        && (to.is(pos::CASE_PARTICLE) || to.is(pos::CONJUNCTIVE_PARTICLE))
        && are.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && (are.form.is(JaForm::Conditional) || are.form.is(JaForm::Irrealis))
        && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
}

fn explanation_darou_mood(
    darou: &Token,
    more: &[Token],
    input: &ChainInput<'_>,
) -> Option<(FrameEnding, bool)> {
    let (used, mood, polite) = darou_noun_tail(darou, more, DarouSite::of(input))?;
    (used == more.len()).then_some(mood.map(|mood| (mood, polite)))?
}

fn parse_copula_head_tail(
    tail: &[Token],
    input: &ChainInput<'_>,
    head: CopulaHead,
) -> Option<(DakeTail, bool)> {
    match tail {
        [nara] if is_conditional_nara(nara) => Some((DakeTail::Relation(Rel::CondDeclarative), false)),
        [to, are, ba] if head == CopulaHead::Purpose && is_to_areba(to, are, ba) => {
            Some((DakeTail::Relation(Rel::CondDeclarative), false))
        }
        [na, no, darou, more @ ..]
            if na.is_na_surface_copula()
                && is_no_or_n_particle_surface(no)
                && explanation_darou_mood(darou, more, input).is_some() =>
        {
            explanation_darou_mood(darou, more, input).map(|(mood, polite)| (DakeTail::Final(mood), polite))
        }
        finals if head == CopulaHead::Purpose && trailing_final_particles_only(finals) => {
            Some((DakeTail::Final(purpose_finals_mood(finals)), false))
        }
        [ni, ne] if head == CopulaHead::Purpose && ni.is_ni_case_particle() && is_ne_na(ne) => {
            Some((DakeTail::Final(FrameEnding::CONFIRM), false))
        }
        [ni, copula, finals @ ..]
            if head == CopulaHead::Purpose
                && ni.is_ni_case_particle()
                && is_plain_copula(copula)
                && finals_or_empty(finals) =>
        {
            Some((DakeTail::Final(FrameEnding::DECLARATIVE), polite_of(copula)))
        }
        [copula, ta, ..]
            if head == CopulaHead::Purpose
                && is_past_copula(copula)
                && ta.is_lemma(pos::AUX_VERB, "たら")
                && ta.form.is_plain(JaForm::Conditional) =>
        {
            None
        }
        [copula, tte, finals @ ..]
            if head == CopulaHead::Purpose
                && is_plain_copula(copula)
                && is_tte_or_tsuu(tte)
                && finals_or_empty(finals)
                && (!finals.is_empty() || input.closes_or_terminal_punct()) =>
        {
            Some((DakeTail::Final(FrameEnding::HEARSAY), polite_of(copula)))
        }
        [copula, finals @ ..]
            if head == CopulaHead::Purpose
                && is_plain_copula(copula)
                && trailing_final_particles_only(finals) =>
        {
            Some((DakeTail::Final(purpose_finals_mood(finals)), polite_of(copula)))
        }
        _ => {
            let negated = (head == CopulaHead::Purpose).then(|| negated_copula(tail, input)).flatten();
            match negated {
                Some(form) => Some((DakeTail::Negated(form), false)),
                None => parse_tail(tail, input, DakeHost::Plain),
            }
        }
    }
}

fn purpose_finals_mood(finals: &[Token]) -> FrameEnding {
    match finals {
        [particle] if semantic_class::has_exact_lemma(particle, SemClass::NeNaFinalLemma) => FrameEnding::EXCLAMATIVE,
        [yo, ne] if yo.lemma.as_ref() == "よ" && ne.lemma.as_ref() == "ね" => FrameEnding::CONFIRM,
        _ => FrameEnding::DECLARATIVE,
    }
}

fn is_nai_word(token: &Token) -> bool {
    token.is(pos::ADJECTIVE_NON_INDEPENDENT) && token.lemma_untagged() == "無い"
}

fn is_nai_in_form(token: &Token, form: CForm) -> bool {
    is_nai_word(token) && token.form == form
}

fn is_nai_in_function(token: &Token, function: JaForm) -> bool {
    is_nai_word(token) && token.form.is(function)
}

pub(super) fn negated_copula(tail: &[Token], input: &ChainInput<'_>) -> Option<NegatedCopula> {
    let after_copula = match tail {
        [ja, rest @ ..] if is_ja_form(ja) => rest,
        [de, wa, rest @ ..] if is_de_form(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") => rest,
        [de, rest @ ..] if is_de_form(de) => rest,
        _ => return None,
    };
    match after_copula {
        [nai, ta, finals @ ..]
            if is_nai_in_form(nai, CForm::CONTINUATIVE_SOKUONBIN)
                && ta.is_ta_aux()
                && ta.form.is_plain(JaForm::Terminal)
                && finals_or_empty(finals) =>
        {
            Some(NegatedCopula::Past)
        }
        [nai, te] if is_nai_in_function(nai, JaForm::Continuative) && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") => {
            Some(NegatedCopula::Replace)
        }
        [nai] if is_nai_in_function(nai, JaForm::Continuative) => Some(NegatedCopula::Replace),
        [nai, finals @ ..]
            if is_nai(nai) && (trailing_final_particles_only(finals) || finals.is_empty() && input.closes_or_terminal_punct()) =>
        {
            Some(NegatedCopula::Final)
        }
        _ => None,
    }
}

fn copula_head_ending(head: CopulaHead, tail: DakeTail) -> Option<FrameEnding> {
    Some(match (head, tail) {
        (CopulaHead::JustDid, DakeTail::Final(mood)) => ir::just_did_mood(mood),
        (CopulaHead::Purpose, DakeTail::Final(mood)) => ir::purpose_mood(mood),
        (CopulaHead::JustDid, DakeTail::Relation(Rel::Background)) => return None,
        (CopulaHead::JustDid, DakeTail::Relation(rel)) => ir::just_did_relation(rel),
        (CopulaHead::Purpose, DakeTail::Relation(rel)) => ir::purpose_relation(rel),
        (CopulaHead::JustDid, DakeTail::Adnominal) => ir::JUST_DID_ADNOMINAL,
        (CopulaHead::JustDid, DakeTail::QuoteFocus(Particle::Topic)) => ir::JUST_DID_QUOTE_TOPIC,
        (CopulaHead::Purpose, DakeTail::QuoteFocus(Particle::Topic)) => ir::PURPOSE_QUOTE_TOPIC,
        (CopulaHead::Purpose, DakeTail::Past) => ir::PURPOSE_FINAL_PAST,
        (CopulaHead::Purpose, DakeTail::Negated(NegatedCopula::Final)) => ir::PURPOSE_NEGATE,
        (CopulaHead::Purpose, DakeTail::Negated(NegatedCopula::Past)) => ir::PURPOSE_NEGATE_PAST,
        (CopulaHead::Purpose, DakeTail::Negated(NegatedCopula::Replace)) => ir::PURPOSE_NEGATE_REPLACE,
        _ => return None,
    })
}

tail_stage!(pub fn adnominal_tail_copula_head(input, _state, rest) {
    let Some((head, tail)) = copula_head(rest) else { return TailStep::Pass };
    let Some((shape, polite)) = parse_copula_head_tail(tail, input, head) else {
        return TailStep::Pass;
    };
    let Some(ending) = copula_head_ending(head, shape) else { return TailStep::Pass };
    let ending = match shape {
        DakeTail::Relation(_) => finalize_at_utterance_end(ending, rest, &input.ctx.next),
        _ => ending,
    };
    TailStep::claim_polite(rest.len(), ending, polite)
});
