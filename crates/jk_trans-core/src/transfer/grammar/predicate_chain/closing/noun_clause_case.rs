use jk_trans_rules_ir::chain_ir::StageFn;
use crate::token::joined_surface;
use super::*;

#[derive(Clone, Copy)]
struct ClauseSite<'a> {
    state: &'a ChainState,
    input: &'a ChainInput<'a>,
    first: &'a Token,
    renyou: bool,
    is_ha: bool,
    is_mo: bool,
}

impl ClauseSite<'_> {
    fn done(&self, ending: FrameEnding, rule_id: &'static str, consumed: usize, op: &'static str) -> Option<Proposal> {
        Some(Proposal::done_note(self.state, ending, rule_id, consumed, op))
    }
}

pub fn noun_clause_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    match function {
        StageFn::NounClauseRenyouDeMoSuru => match_renyou_de_mo_suru(state, input),
        StageFn::NounClauseVoiceGiParticle => match_voice_gi_particle(state, input),
        StageFn::NounClauseNegated => match_negated_clause_case(state, input),
        StageFn::NounClauseYori => clause_stage(state, input, try_yori),
        StageFn::NounClauseRenyouTopic => clause_stage(state, input, try_renyou_topic),
        StageFn::NounClauseKanaNameTopic => clause_stage(state, input, try_kana_name_topic),
        StageFn::NounClauseMoContrast => clause_stage(state, input, try_mo_contrast),
        StageFn::NounClauseNounClause => clause_stage(state, input, try_noun_clause),
        _ => None,
    }
}

fn clause_stage(
    state: &ChainState,
    input: &ChainInput<'_>,
    stage: fn(&ClauseSite) -> Option<Proposal>,
) -> Option<Proposal> {
    debug_assert!(state.cursor == 0 && !input.tokens.is_empty() && input.tokens.len() <= 2);
    let renyou =
        input.head_is_verb() && input.head_cform().is_some_and(CForm::is_stem_continuative);
    let first = &input.tokens[0];
    let site = ClauseSite {
        state,
        input,
        first,
        renyou,
        is_ha: first.is_lemma(pos::BINDING_PARTICLE, "は"),
        is_mo: first.is_surface(pos::BINDING_PARTICLE, "も"),
    };
    stage(&site)
}



fn match_negated_clause_case(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    debug_assert!(state.cursor > 0 && input.tokens.len() == state.cursor + 1);
    let site = ClauseSite {
        state,
        input,
        first: &input.tokens[state.cursor],
        renyou: false,
        is_ha: input.tokens[state.cursor].is_lemma(pos::BINDING_PARTICLE, "は"),
        is_mo: input.tokens[state.cursor].is_surface(pos::BINDING_PARTICLE, "も"),
    };
    Some(try_noun_clause(&site).unwrap_or(Proposal::NoMatch))
}

fn match_voice_gi_particle(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    debug_assert!(state.cursor > 0 && input.tokens.len() == state.cursor + 1);
    let particle = &input.tokens[state.cursor];
    let josa = if particle.is_lemma(pos::BINDING_PARTICLE, "は") {
        "는"
    } else if particle.is_surface(pos::BINDING_PARTICLE, "も") {
        "도"
    } else {
        return Some(Proposal::NoMatch);
    };
    Some(Proposal::done_note(state, ir::gi_particle(josa), "chain.gi_particle", 1, "GiParticle"))
}

fn try_yori(site: &ClauseSite) -> Option<Proposal> {
    let input = site.input;
    if input.content.last().is_some_and(|t| t.lemma.as_ref() == "言う") {
        return Some(Proposal::NoMatch);
    }
    let josa = match input.tokens.get(1) {
        None => "보다",
        Some(wa) if input.tokens.len() == 2 && wa.is_lemma(pos::BINDING_PARTICLE, "は") => "보다는",
        _ => return Some(Proposal::NoMatch),
    };
    site.done(ir::gi_particle(josa), "chain.gi_particle", input.tokens.len(), "GiParticleYori")
}



fn try_renyou_topic(site: &ClauseSite) -> Option<Proposal> {
    debug_assert!(site.renyou && (site.is_ha || site.is_mo));
    let josa = if site.is_ha { "는" } else { "도" };
    site.done(ir::gi_particle(josa), "chain.gi_particle", 1, "GiParticle")
}

fn try_kana_name_topic(site: &ClauseSite) -> Option<Proposal> {
    let (state, input) = (site.state, site.input);
    let kana_verbs = !input.content.last().is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::PcTryKanaNameTopic))
        && !(input.content.last().is_some_and(|t| t.lemma.as_ref() == "成る") && state.stem.outer_is_become())
        && input
            .content
            .iter()
            .all(|t| t.is(pos::VERB) && t.surface.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー')));
    if !kana_verbs {
        return None;
    }
    let surface = joined_surface(input.content);
    let pron: String = input.content.iter().map(|t| t.pron.as_ref()).collect();
    let Some(name) = crate::kana::transliterate_name(&surface, &pron) else {
        return Some(Proposal::NoMatch);
    };
    Some(Proposal::Done(
        Stem::regular(name, PredKind::Action),
        state.inflection(FrameEnding::name_topic(site.is_mo), "chain.kana_name_topic"),
        vec![Note::new(0, 1, "KanaNameTopic")],
    ))
}

fn try_mo_contrast(site: &ClauseSite) -> Option<Proposal> {
    site.done(ir::relation(Rel::Concessive), "chain.mo_contrast", 1, "MoContrast")
}

fn try_noun_clause(site: &ClauseSite) -> Option<Proposal> {
    let (first, input) = (site.first, site.input);
    let particle = if site.is_ha {
        ir::Particle::Topic
    } else if site.is_mo {
        ir::Particle::Also
    } else if first.is_surface(pos::CASE_PARTICLE, "が") && input.head_is_verb() {
        if input.ctx.pair.object_ga() { ir::Particle::Object } else { ir::Particle::Subject }
    } else if first.is_surface(pos::CASE_PARTICLE, "を") {
        ir::Particle::Object
    } else {
        return Some(Proposal::NoMatch);
    };
    if (site.renyou && next_is_suru_bunsetsu(input))
        || input
            .next_first()
            .is_some_and(|t| semantic_class::has_sym(t.surface.sym(), SemClass::MamaYueSurface))
    {
        return Some(Proposal::NoMatch);
    }
    site.done(ir::noun_clause(particle), "chain.noun_clause", 1, "NounClauseCase")
}
