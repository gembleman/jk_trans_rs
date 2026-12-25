use crate::sense_keys;
use crate::transfer::context::closes_clause_negatively;
use super::*;
use crate::case_frame::CaseRole;

mod connective;
pub mod final_particle;
pub mod nominal_tail;
pub mod noun_clause_case;

pub use connective::{
    adjective_before_negative_potential, connective_consumed_one, connective_ending_call,
    connective_found, connective_hada_context, connective_is_and, connective_is_condition,
    connective_is_sequence_or_and, connective_nde_surface, connective_reads_source_tense,
    connective_tail_remains,
    connective_te_state_change_follow, match_connective_from_rung,
};
pub use final_particle::{final_particle_stage_proposal, rhetorical_verb_end};
pub use noun_clause_case::noun_clause_stage_proposal;
pub use nominal_tail::connective_tail_stage_proposal;

pub fn embedded_question_particle_tail(tail: &[Token]) -> Option<&'static [ir::Particle]> {
    match tail {
        [p] if p.is_surface(pos::CASE_PARTICLE, "を") => Some(&[ir::Particle::Object]),
        [p] if p.is_lemma(pos::BINDING_PARTICLE, "は") => Some(&[ir::Particle::Topic]),
        [p] if p.is_surface(pos::CASE_PARTICLE, "が") => Some(&[ir::Particle::Subject]),
        [p] if p.is_surface(pos::BINDING_PARTICLE, "も") => Some(&[ir::Particle::Also]),
        [p] if p.is_surface(pos::ADVERBIAL_PARTICLE, "まで") => Some(&[ir::Particle::Until]),
        [p, wa] if p.is_surface(pos::ADVERBIAL_PARTICLE, "まで") && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some(&[ir::Particle::Until, ir::Particle::Topic])
        }
        [p] if p.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_sym(p.surface.sym(), SemClass::SaeSuraSurface) => {
            Some(&[ir::Particle::EvenJocha])
        }
        [p, mo]
            if p.is(pos::ADVERBIAL_PARTICLE)
                && semantic_class::has_sym(p.surface.sym(), SemClass::SaeSuraSurface)
                && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            Some(&[ir::Particle::EvenJocha, ir::Particle::Also])
        }
        [dake, de] if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && de.surface.as_ref() == "で" => {
            Some(&[ir::Particle::Only, ir::Particle::Means])
        }
        [ni, p] if ni.is_surface(pos::CASE_PARTICLE, "に") && p.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some(&[ir::Particle::Dative, ir::Particle::Also])
        }
        [ni, p] if ni.is_surface(pos::CASE_PARTICLE, "に") && p.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some(&[ir::Particle::Dative, ir::Particle::Topic])
        }
        [dake] if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") => Some(&[ir::Particle::Only]),
        [dake, p] if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && p.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some(&[ir::Particle::Only, ir::Particle::Topic])
        }
        [dake, p] if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && p.is_surface(pos::CASE_PARTICLE, "が") => {
            Some(&[ir::Particle::Only, ir::Particle::Subject])
        }
        [dake, de, mo]
            if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && de.is_de_copula_or_case()
                && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            Some(&[ir::Particle::Only, ir::Particle::Means, ir::Particle::Also])
        }
        _ => None,
    }
}

pub fn governed_foci(
    foci: &'static [ir::Particle],
    next_is_factive: bool,
    ni_frame: Option<CaseRole>,
) -> &'static [ir::Particle] {
    let object = next_is_factive
        || matches!(
            ni_frame,
            Some(CaseRole::Object | CaseRole::ObjectKeepTopic | CaseRole::ObjectImpersonal)
        );
    let object_of_knowing = next_is_factive && foci == [ir::Particle::Subject];
    if object_of_knowing || (object && foci == [ir::Particle::Dative]) {
        &[ir::Particle::Object]
    } else {
        foci
    }
}

pub fn embedded_clause_particle_tail(tail: &[Token]) -> Option<&'static [ir::Particle]> {
    match tail {
        [p] if p.is_surface(pos::CASE_PARTICLE, "に") => Some(&[ir::Particle::Dative]),
        [p] if p.is_surface(pos::ADVERBIAL_PARTICLE, "しか") => Some(&[ir::Particle::Bakke]),
        _ => embedded_question_particle_tail(tail),
    }
}

pub fn case_particle_run(tail: &[Token]) -> Option<Vec<ir::Particle>> {
    let single = |t: &Token| -> Option<ir::Particle> {
        if t.is(pos::BINDING_PARTICLE) {
            return match t.surface.as_ref() {
                "は" => Some(ir::Particle::Topic),
                "も" => Some(ir::Particle::Also),
                _ => None,
            };
        }
        let case = t.is(pos::CASE_PARTICLE) || t.is_de_copula();
        if !case {
            return None;
        }
        match t.surface.as_ref() {
            "が" => Some(ir::Particle::Subject),
            "を" => Some(ir::Particle::Object),
            "に" => Some(ir::Particle::Dative),
            _ if semantic_class::has_sym(t.surface.sym(), SemClass::MeansDeHeSurface) => Some(ir::Particle::Means),
            "の" => Some(ir::Particle::Genitive),
            "と" => Some(ir::Particle::With),
            _ => None,
        }
    };
    match tail {
        [one] => single(one).map(|p| vec![p]),
        [first, second] => {
            let (a, b) = (single(first)?, single(second)?);
            let second_focus = matches!(b, ir::Particle::Topic | ir::Particle::Also);
            (matches!(a, ir::Particle::Dative | ir::Particle::Means | ir::Particle::With) && second_focus)
                .then(|| vec![a, b])
        }
        _ => None,
    }
}

fn example_list_len(tail: &[Token]) -> Option<usize> {
    match tail {
        [to, ka, ..] if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") => Some(2),
        [toka, ..] if toka.is_surface(pos::ADVERBIAL_PARTICLE, "とか") => Some(1),
        _ => None,
    }
}

fn etcetera_len(tail: &[Token]) -> usize {
    tail.iter().take_while(|token| token.is_surface(pos::ADVERBIAL_PARTICLE, "など")).count()
}

fn listed_question_text(tail: &[Token]) -> Option<&'static str> {
    if let Some(len) = example_list_len(tail) {
        return match case_particle_run(&tail[len..]).as_deref() {
            None if tail.len() == len => Some(" 같은 거"),
            Some([ir::Particle::Topic]) => Some(" 같은 건"),
            Some([ir::Particle::Subject]) => Some(" 같은 게"),
            Some([ir::Particle::Object]) => Some(" 같은 걸"),
            Some([ir::Particle::Also]) => Some(" 같은 것도"),
            _ => None,
        };
    }
    let len = etcetera_len(tail);
    match (len, case_particle_run(&tail[len..]).as_deref()) {
        (0, _) => None,
        (1, None) if tail.len() == len => Some(" 등"),
        (_, None) if tail.len() == len => Some(" 등등"),
        (_, Some([ir::Particle::Topic])) => Some(" 등은"),
        (_, Some([ir::Particle::Subject])) => Some(" 등이"),
        (_, Some([ir::Particle::Object])) => Some(" 등을"),
        (_, Some([ir::Particle::Also])) => Some(" 등도"),
        (_, Some([ir::Particle::Dative])) => Some(" 등에"),
        (_, Some([ir::Particle::Genitive])) => Some(" 등의"),
        _ => None,
    }
}

pub fn embedded_question_copula_text(tail: &[Token]) -> Option<&'static str> {
    let tone = |t: &Token| t.is_plain_final_particle(SemClass::FinalNaYoNeLemma);
    let is_contrast = |t: &Token| {
        t.is(pos::CONJUNCTIVE_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::KeredoGaSurface)
    };
    let is_listing = |t: &Token| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "し");
    match tail {
        [dake, da] | [dake, da, _]
            if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && da.is(pos::AUX_VERB)
                && da.form.is(JaForm::Terminal)
                && da.has_da_or_desu_lemma()
                && tail.get(2).is_none_or(tone) =>
        {
            Some(if da.has_desu_lemma() { "뿐이에요" } else { "뿐이다" })
        }
        [dake, da, ta]
            if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && da.has_da_or_desu_lemma()
                && ta.is_lemma(pos::AUX_VERB, "た")
                && ta.form.is(JaForm::Terminal) =>
        {
            Some(if da.has_desu_lemma() { "뿐이었어요" } else { "뿐이었다" })
        }
        [da, ta]
            if da.is_da_or_desu_aux()
                && ta.is_lemma(pos::AUX_VERB, "た")
                && ta.form.is(JaForm::Terminal) =>
        {
            Some(if da.is_desu_aux() { "였어요" } else { "였다" })
        }
        [da] if da.is_da_aux() && da.form.is(JaForm::Terminal) => Some("다"),
        [da, shi] if da.is_da_aux() && da.form.is(JaForm::Terminal) && is_listing(shi) => {
            Some("이고")
        }
        [da, ga] if da.is_da_aux() && da.form.is(JaForm::Terminal) && is_contrast(ga) => {
            Some("인데")
        }
        [desu, ga] if desu.is_desu_aux() && desu.form.is(JaForm::Terminal) && is_contrast(ga) => {
            Some("인데요")
        }
        [da, t] if da.is_da_aux() && da.form.is(JaForm::Terminal) && tone(t) => Some("다"),
        [darou] if darou.is_da_aux() && darou.form.is(JaForm::Volitional) => Some("겠지"),
        [desu] if desu.is_desu_aux() && desu.form.is(JaForm::Terminal) => Some("예요"),
        [desu, t] if desu.is_desu_aux() && desu.form.is(JaForm::Terminal) && tone(t) => Some("예요"),
        _ => listed_question_text(tail),
    }
}

pub fn is_uncertain_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::PcIsUncertainVerb)
}

pub fn is_stative_negation_host(input: &ChainInput<'_>, cursor: usize) -> bool {
    let host = cursor
        .checked_sub(2)
        .map_or_else(|| input.content.last(), |before| input.tokens.get(before));
    host.is_some_and(|verb| {
        (verb.is(pos::VERB) || verb.is(pos::VERB_NON_INDEPENDENT))
            && (semantic_class::has_sym(verb.lemma.untagged_sym(), SemClass::PcIsStativeNegationHost)
                || verb.has_potential_spelling_class(&[SemClass::PcIsStativeNegationHost]))
    })
}

pub fn is_speech_receipt_head(content: &[Token]) -> bool {
    let Some(last) = content.last() else {
        return false;
    };
    let lemma = last.lemma.as_ref();
    if semantic_class::has(lemma, SemClass::SpeechReceiptVerb) {
        return true;
    }
    if semantic_class::has(lemma, SemClass::SuruLemma)
        && let Some(noun) = content.len().checked_sub(2).and_then(|index| content.get(index))
    {
        return semantic_class::has_sym(noun.surface.sym(), SemClass::SpeechReceiptNoun);
    }
    false
}

pub fn is_elided_move_tail(tail: &[Token]) -> bool {
    let is_copula = |t: &Token| t.is_da_or_desu_aux();
    let after_copula = match tail {
        [copula, rest @ ..] if is_copula(copula) => rest,
        _ => tail,
    };
    !tail.is_empty() && after_copula.iter().all(|t| t.is(pos::FINAL_PARTICLE))
}

pub fn next_is_suru_bunsetsu(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    let suru = |t: &Token| t.is_lemma(pos::VERB_NON_INDEPENDENT, "為る");
    next.kind() == Some(BunsetsuKind::Predicate)
        && next.content_first_token.is_some_and(suru)
        && next.content_last_token.is_some_and(suru)
}

pub fn next_is_de_mo_negative(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    next.kind() == Some(BunsetsuKind::Predicate)
        && !input.ctx.pair.lexical_de_mo_clause
        && next.content_second_token.is_none()
        && next
            .content_first_token
            .is_some_and(|only| closes_clause_negatively(only, next.function_tokens))
}

pub fn is_renyou_verb_before(state: &ChainState, input: &ChainInput<'_>) -> bool {
    if state.cursor == 0 {
        return input.head_is_verb() && input.head_cform().is_some_and(CForm::is_stem_continuative);
    }
    let previous = &input.tokens[state.cursor - 1];
    let renyou_aux = previous.is(pos::AUX_VERB) && previous.has_voice_lemma();
    let renyou_auxiliary_verb = previous.is(pos::VERB_NON_INDEPENDENT);
    input.head_is_verb() && (renyou_aux || renyou_auxiliary_verb) && previous.form.is_plain(JaForm::Continuative)
}

fn match_renyou_de_mo_suru(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    debug_assert!(input.tokens.len() >= state.cursor + 2);
    Some(Proposal::done_note(
        state,
        ir::gi_particle("라도"),
        "chain.gi_particle",
        input.tokens.len() - state.cursor,
        "GiParticleRado",
    ))
}

pub fn terminal_ending(closes_or_comma: bool) -> Option<FrameEnding> {
    if closes_or_comma {
        return Some(FrameEnding::DECLARATIVE);
    }
    None
}

pub fn is_time_head_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && crate::semantic_class::has_sym(token.lemma.sym(), crate::semantic_class::SemClass::TimeHeadNoun)
}

pub fn is_since_head_noun(token: &Token) -> bool {
    token.is(pos::NOUN)
        && crate::semantic_class::has_sym(token.lemma.sym(), crate::semantic_class::SemClass::SinceHeadNoun)
}

pub fn is_presumptive_head_noun(token: &Token) -> bool {
    token.is(pos::NOUN)
        && crate::semantic_class::has_sym(token.lemma.sym(), crate::semantic_class::SemClass::PresumptiveHeadNoun)
}

pub fn is_prospective_head_noun(token: &Token) -> bool {
    token.is(pos::NOUN)
        && crate::semantic_class::has_text(token.lemma.text(), crate::semantic_class::SemClass::ProspectiveHeadNoun)
}

pub fn is_prospective_head_noun_in_any_sense(token: &Token) -> bool {
    token.is(pos::NOUN)
        && crate::semantic_class::has_in_any_sense(
            token.lemma.as_ref(),
            crate::semantic_class::SemClass::ProspectiveHeadNoun,
        )
}

pub fn adnominal_kind_before(next_content_first_token: Option<&Token>) -> (FrameEnding, &'static str) {
    let Some(token) = next_content_first_token else {
        return (FrameEnding::ADNOMINAL, "chain.bare_adnominal");
    };
    if is_presumptive_head_noun(token) {
        return (FrameEnding::ADNOMINAL_DAKE, "chain.bare_adnominal_dake");
    }
    if token.is(pos::NOUN)
        && (is_time_head_noun(token)
            || crate::semantic_class::has(
                token.lemma.as_ref(),
                crate::semantic_class::SemClass::ProspectiveHeadNoun,
            ))
    {
        return (
            FrameEnding::ADNOMINAL_PROSPECTIVE,
            "chain.bare_adnominal_prospective",
        );
    }
    if token.is_lemma(pos::NOUN, "筈") {
        return (FrameEnding::ADNOMINAL_DAKE, "chain.hazu_adnominal");
    }
    if !token.is_lemma(pos::NOUN, sense_keys::MAE_AP)
        && ["前", sense_keys::YUE_TTAEMUN, sense_keys::NASHI_EOPGI]
            .iter()
            .any(|&head| token.is_lemma(pos::NOUN, head))
    {
        return (FrameEnding::NOMINALIZED, "chain.bare_nominalized");
    }
    if token.is_lemma(pos::NOUN, "度")
        && crate::semantic_class::has_sym(token.surface.sym(), crate::semantic_class::SemClass::TabiSurface)
    {
        return (FrameEnding::ADNOMINAL_PROSPECTIVE, "chain.bare_adnominal_prospective");
    }
    if token.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") || token.is_lemma(pos::ADVERBIAL_PARTICLE, "のみ") {
        return (FrameEnding::ADNOMINAL_DAKE, "chain.bare_adnominal_dake");
    }
    (FrameEnding::ADNOMINAL, "chain.bare_adnominal")
}

fn is_verbal_prospective_head(token: Option<&Token>) -> bool {
    token.is_some_and(|t| {
        t.is(pos::NOUN)
            && (crate::semantic_class::has(
                t.lemma.as_ref(),
                crate::semantic_class::SemClass::VerbalProspectiveHead,
            ) || crate::head_noun_tense::takes_prospective_verb(t.lemma.without_gloss()))
    })
}

pub fn heads_content_clause(noun: &Token) -> bool {
    is_prospective_head_noun_in_any_sense(noun) || is_verbal_prospective_head(Some(noun))
}

pub fn adnominal_kind_before_wake(
    input: &ChainInput<'_>,
    head_content_first_token: Option<&Token>,
    predicate_is_verb: bool,
) -> (FrameEnding, &'static str) {
    if predicate_is_verb && is_verbal_prospective_head(head_content_first_token)
        || is_intended_ki(input, head_content_first_token)
    {
        return (
            FrameEnding::ADNOMINAL_PROSPECTIVE,
            "chain.bare_adnominal_prospective",
        );
    }
    if is_wake_nai_prospective(input, head_content_first_token) {
        return (
            FrameEnding::ADNOMINAL_PROSPECTIVE,
            "chain.wake_nai_adnominal_prospective",
        );
    }
    adnominal_kind_before(head_content_first_token)
}

pub fn is_intended_ki(input: &ChainInput<'_>, head_content_first_token: Option<&Token>) -> bool {
    let next = &input.ctx.next;
    let left_open = input.next_function_first().is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "が"))
        && next.next_next_kind != Some(BunsetsuKind::Predicate);
    let names_ki = |token: Option<&Token>| token.is_some_and(|token| token.is_lemma_untagged(pos::NOUN, "気"));
    names_ki(head_content_first_token)
        && names_ki(input.next_first())
        && !left_open
        && te_aux::progressive_prefix_len(input.tokens, 0).is_none()
        && input.content.last().is_some_and(|head| {
            head.is(pos::VERB) && !head.has_exist_lemma() && head.lemma_untagged() != "言う"
        })
        && !next
            .next_next_content_first_token
            .is_some_and(|token| token.is(pos::VERB) && token.lemma_untagged() == "為る")
}

pub fn is_wake_nai_prospective(
    input: &ChainInput<'_>,
    head_content_first_token: Option<&Token>,
) -> bool {
    let next = &input.ctx.next;
    head_content_first_token.is_some_and(|token| token.is_lemma(pos::NOUN, "訳"))
        && !input.next_function_first().is_some_and(|particle| particle.surface.as_ref() == "で")
        && next.next_next_kind == Some(BunsetsuKind::Predicate)
        && next.next_next_content_first_token.is_some_and(|token| {
            token.is_lemma_untagged(pos::ADJECTIVE, "無い")
                || (token.is(pos::VERB) && (token.has_exist_lemma() || token.lemma_untagged() == "行く"))
        })
}
