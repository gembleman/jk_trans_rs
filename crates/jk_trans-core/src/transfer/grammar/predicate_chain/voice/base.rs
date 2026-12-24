use super::*;
use crate::active_passive_verbs;
use crate::verb_government::{GovernmentKey, governs_ni_dative, governs_quote};
use crate::verb_transitivity::is_intransitive_verb;

const TRANSITIVE_SENSE: &str = "-他動詞";

type VoiceBase = (Stem, &'static str);

const VOICE_RULE: &str = "chain.voice";
const PASSIVE_TO_ACTIVE: &str = "PassiveToActive";
const POTENTIAL_ADNOMINAL: &str = "PotentialAdnominal";
const MARKED_PASSIVE: &str = "Passive";
const VOICE_SPAN: usize = 1;
const CAUSATIVE_PASSIVE_SPAN: usize = 2;

pub fn voice_stage(function: StageFn, state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    match function {
        StageFn::VoiceHonorificReru => Some(plain_proposal(state, input, Some(honorific_reru(state, input)))),
        StageFn::VoiceReruIuTai => Some(plain_proposal(state, input, reru_iu_tai())),
        StageFn::VoiceSayPassive => say_passive(state, input).map(|found| plain_proposal(state, input, Some(found))),
        StageFn::VoicePassive => Some(passive_proposal(state, input, "Passive")),
        StageFn::VoicePassiveMarked => marked_passive_proposal(state, input),
        StageFn::VoicePassiveBeforeAuxiliary => Some(passive_proposal(state, input, "PassiveBeforeAuxiliary")),
        StageFn::VoicePassiveAdnominalPast => Some(passive_proposal(state, input, "PassiveAdnominalPast")),
        StageFn::VoicePassiveBeforeNagara => Some(passive_proposal(state, input, "PassiveBeforeNagara")),
        StageFn::VoicePassiveAgentNi => Some(passive_proposal(state, input, PASSIVE_AGENT_NI)),
        StageFn::VoiceCausativePassiveAgent => Some(causative_passive_agent(state, input)),
        StageFn::VoicePassiveByClause => Some(passive_proposal(state, input, "PassiveByClause")),
        StageFn::VoicePotentialAdnominal => Some(potential_adnominal(state, input)),
        StageFn::VoiceResultComplement => result_complement_voice(state, input),
        _ => None,
    }
}

fn apply_voice(
    state: &ChainState,
    input: &ChainInput<'_>,
    stem: Stem,
    extra_edits: Vec<Edit>,
    op: &'static str,
) -> Proposal {
    let mut edits = vec![Edit::Stem(stem), Edit::Other(VOICE_RULE)];
    edits.extend(extra_edits);
    Proposal::apply(state, input, VOICE_SPAN, edits, op)
}

fn plain_proposal(state: &ChainState, input: &ChainInput<'_>, found: Option<VoiceBase>) -> Proposal {
    match found {
        Some((stem, op)) => apply_voice(state, input, stem, Vec::new(), op),
        None => Proposal::NoMatch,
    }
}

fn mechanical_passive(state: &ChainState, input: &ChainInput<'_>) -> Option<PassiveFormation> {
    if expulsion_from_source(input, state).is_some()
        || receive_passive_stem(&state.stem, input, MARKED_PASSIVE).is_some()
    {
        return None;
    }
    let (stem, formation) = formed_voice_passive_stem(&state.stem, input);
    let kept = return_verb_passive_stem(&state.stem, &stem, input).is_none()
        && give_compound_passive_stem(&state.stem, &stem, state, input).is_none()
        && result_do_passive_stem(&state.stem, &stem, input).is_none();
    let generic = formation == PassiveFormation::Productive
        || LexicalPassive::new(stem).shape == LexicalPassiveShape::DoeEnding;
    (kept && generic).then_some(formation)
}

fn intransitive_head(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|verb| {
        !verb.lemma.as_ref().ends_with(TRANSITIVE_SENSE) && is_intransitive_verb(verb.lemma_base())
    }) && joined_verb_lead(input.content)
        .is_none_or(|lead| is_intransitive_verb(lead.lemma_base()))
}

fn humble_head(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|verb| {
        semantic_class::has_sym(verb.lemma.sym(), SemClass::HumbleAddresseeVerb)
    })
}

fn leans_passive(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|verb| {
        semantic_class::has(verb.lemma.as_ref(), SemClass::RareruPassiveLeaningVerb)
    })
}

fn passive_cued(input: &ChainInput<'_>) -> bool {
    leans_passive(input)
        || input.ctx.scope.agent_ni_before
        || input.ctx.scope.agent_active_node.is_some()
        || input.ctx.before.thing_ga()
        || rareru_after_quote_marker(input)
}

fn accomplished(after_voice: &[Token]) -> bool {
    let polite = usize::from(after_voice.first().is_some_and(Token::is_masu));
    after_voice.get(polite).is_some_and(|token| token.is_ta_aux() || token.is_te_de())
}

fn stated_as_aim(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|word| word.lemma.as_ref() == "様")
        && input
            .ctx
            .next
            .next_next_content_first_token
            .is_none_or(|word| word.lemma.as_ref() != "成る")
}

fn closes_the_sentence(token: &Token) -> bool {
    token.is_masu()
        || token.is_da_or_desu_aux()
        || token.is_nominalizing_no()
        || token.is_explanatory_no()
        || token.is(pos::FINAL_PARTICLE)
        || token.is(pos::SUPPLEMENTARY_SYMBOL)
}

fn asked_or_told(input: &ChainInput<'_>, tail: &[Token], formation: PassiveFormation) -> bool {
    let asked = input.ctx.next.punct.punct_run_has_question;
    let particle = tail.iter().any(|token| token.is(pos::FINAL_PARTICLE));
    let polite = formation == PassiveFormation::Productive
        && tail.iter().any(|token| token.is_masu() || token.is_desu_aux());
    (asked || particle || polite) && tail.iter().all(closes_the_sentence)
}

fn left_open(state: &ChainState, input: &ChainInput<'_>, formation: PassiveFormation) -> bool {
    let tail = input.tokens.get(state.cursor + 1..).unwrap_or_default();
    let conditional = formation == PassiveFormation::Productive
        && input
            .tokens
            .get(state.cursor)
            .is_some_and(|voice| voice.form.is(JaForm::Conditional));
    !accomplished(tail)
        && (tail.first().is_some_and(is_negative_aux)
            || stated_as_aim(input)
            || conditional
            || asked_or_told(input, tail, formation))
}

fn mechanical_passive_is_ability(state: &ChainState, input: &ChainInput<'_>) -> bool {
    mechanical_passive(state, input).is_some_and(|formation| {
        let never_passive = formation == PassiveFormation::Productive
            && (intransitive_head(input) || humble_head(input));
        never_passive || (!passive_cued(input) && left_open(state, input, formation))
    })
}

fn marked_passive_proposal(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let refused = ability_denied(input, state)
        || seen_thing_is_subject(input)
        || mechanical_passive_is_ability(state, input);
    (!refused).then(|| passive_proposal(state, input, MARKED_PASSIVE))
}

const PERSON_FACING_VERBS: [SemClass; 3] =
    [SemClass::NiStimulusVerb, SemClass::SoreNiDativeVerb, SemClass::DirectiveSpeechVerb];

fn addressed_to_someone(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|verb| {
        let key = GovernmentKey::of_lemma(verb.lemma_base(), false);
        governs_quote(key)
            || governs_ni_dative(key)
            || PERSON_FACING_VERBS
                .into_iter()
                .any(|class| semantic_class::has(verb.lemma_base(), class))
    }) || governs_person_ni_argument(input)
        || rareru_after_quote_marker(input)
}

fn wished_for(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens.get(state.cursor + 1).is_some_and(|next| next.is_lemma(pos::AUX_VERB, "たい"))
}

fn korean_has_no_passive(state: &ChainState, input: &ChainInput<'_>) -> bool {
    mechanical_passive(state, input) == Some(PassiveFormation::Productive)
        && intransitive_head(input)
        && !addressed_to_someone(input)
        && !wished_for(state, input)
}

fn receiver_or_agent_written(input: &ChainInput<'_>) -> bool {
    input.ctx.scope.passive_agent_before() || governed_subject(input.ctx).is_some()
}

fn followed_as_condition(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.tokens.get(state.cursor).is_some_and(|voice| {
        voice.form.is(JaForm::Conditional)
            || (!voice.form.is(JaForm::Volitional) && rareru_tail_is_conditional(input, state))
    })
}

fn favour_told_as_noun(state: &ChainState, input: &ChainInput<'_>, tail: Option<ActiveAuxTail>) -> bool {
    matches!(tail, Some(ActiveAuxTail::Benefactive))
        && input.tokens.get(state.cursor).is_some_and(|voice| !voice.form.is(JaForm::Volitional))
        && rareru_tail_is_conditional_or_nominal(input, state, NominalTailScope::Full)
}

fn unsaid_doer_active_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    let lemma = input.content.last()?.lemma_base();
    let object_free = !governs_object_argument(input);
    let told_actively = active_passive_verbs::prefers_active(lemma)
        && mechanical_passive(state, input) == Some(PassiveFormation::Productive)
        && !state.stem.outer_is_causative()
        && !receiver_or_agent_written(input)
        && (followed_as_condition(state, input)
            || favour_told_as_noun(state, input, active_aux_tail(lemma, object_free)));
    told_actively.then(|| active_voice_stem(&state.stem, lemma, object_free))
}

fn passive_proposal(state: &ChainState, input: &ChainInput<'_>, op: &'static str) -> Proposal {
    if let Some((expelled, particle)) = expulsion_from_source(input, state) {
        return apply_voice(state, input, expelled, vec![Edit::ObjectToSource(particle)], op);
    }
    if let Some(received) = receive_passive_stem(&state.stem, input, op) {
        return apply_voice(state, input, received, Vec::new(), op);
    }
    let stem = voice_passive_stem(&state.stem, input);
    match agent_active_stem(input, state, &stem, op) {
        Some(active) if !resultative_follows(state, input, &stem) => {
            apply_voice(state, input, active, vec![Edit::AgentActive], PASSIVE_TO_ACTIVE)
        }
        _ if korean_has_no_passive(state, input) => {
            let told_of_agent = input.ctx.scope.agent_active_node.is_some();
            let edits = if told_of_agent { vec![Edit::AgentActive] } else { Vec::new() };
            apply_voice(state, input, state.stem.clone(), edits, PASSIVE_TO_ACTIVE)
        }
        _ => {
            if let Some(active) = unsaid_doer_active_stem(state, input) {
                return apply_voice(state, input, active, Vec::new(), PASSIVE_TO_ACTIVE);
            }
            let stem = return_verb_passive_stem(&state.stem, &stem, input)
                .or_else(|| give_compound_passive_stem(&state.stem, &stem, state, input))
                .or_else(|| result_do_passive_stem(&state.stem, &stem, input))
                .unwrap_or(stem);
            let stem = subject_marked_phrase(input, state, stem);
            let shift = promotable_object_particle(input, state, &stem).map(Edit::ObjectToSubject);
            apply_voice(state, input, stem, shift.into_iter().collect(), op)
        }
    }
}

fn state_after_voice(state: &ChainState, input: &ChainInput<'_>, stem: &Stem) -> ChainState {
    let mut after_voice = state.clone();
    after_voice.stem = stem.clone();
    after_voice.advance(input, VOICE_SPAN);
    after_voice
}

fn resultative_follows(state: &ChainState, input: &ChainInput<'_>, passive: &Stem) -> bool {
    let after_voice = state_after_voice(state, input, passive);
    progressive_facts(&after_voice, input).is_some()
        && [Join::A, Join::Text]
            .into_iter()
            .any(|join| passive_resultative_is(&after_voice, input, join))
}

fn head_is_honorific_lexeme(input: &ChainInput<'_>) -> bool {
    input
        .head_single_token
        .is_some_and(|head| semantic_class::has_sym(head.lemma.sym(), SemClass::HonorificLexemeVerb))
}

fn honorific_reru(state: &ChainState, input: &ChainInput<'_>) -> VoiceBase {
    let stem = &state.stem;
    if head_is_honorific_lexeme(input) {
        return (stem.clone(), "HonorificReru");
    }
    let honorific = match stem.text.as_str() {
        "말하" => Stem::new("말씀하시", PredKind::Action).marked(PredOp::Honorific),
        "먹" | "마시" => Stem::new("드시", PredKind::Action).marked(PredOp::Honorific),
        "자" => Stem::new("주무시", PredKind::Action).marked(PredOp::Honorific),
        _ => Stem::layered(stem, Layer::honorific(Join::Eu, "시")),
    };
    (honorific, "HonorificReru")
}

fn reru_iu_tai() -> Option<VoiceBase> {
    Stem::from_rule_form("듣다", PredKind::Action)
        .map(|listen| (marked_passive(listen), "PassiveBeforeDesiderative"))
}

fn marked_passive(stem: Stem) -> Stem {
    stem.marked(PredOp::Passive { form: PassiveForm::Bada, lexical: true })
}

fn causative_passive_agent(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    match causative_passive_agent_stem(input, state) {
        Some(stem) => Proposal::apply(
            state,
            input,
            CAUSATIVE_PASSIVE_SPAN,
            vec![Edit::Stem(stem), Edit::Other(VOICE_RULE), Edit::AgentActive],
            "CausativePassiveAgent",
        ),
        None => Proposal::NoMatch,
    }
}

fn result_complement_voice(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let voice = ResultSuruVoice::following(input, state.cursor);
    if voice.owned_by_collocation(input) {
        return None;
    }
    let stem = result_suru_voice_stem(&state.stem, input, voice)?;
    let edits = vec![Edit::Stem(stem), Edit::Other(VOICE_RULE)];
    Some(Proposal::apply(state, input, voice.span(), edits, voice.label()))
}

fn say_passive(state: &ChainState, input: &ChainInput<'_>) -> Option<VoiceBase> {
    let (text, op) = say_passive_stem(input, state)?;
    let stem = match op {
        "PassiveSayInstruction" => Stem::from_rule_form("말을 듣다", PredKind::Action)?,
        _ => Stem::new(text, PredKind::Action),
    };
    Some((marked_passive(stem), op))
}

fn potential_adnominal(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let (ending, rule_id) = adnominal_kind_before(input.adnominal_head_first());
    Proposal::done_note_with_stem(
        potential_stem(&state.stem),
        state,
        ending,
        rule_id,
        state.cursor + VOICE_SPAN,
        POTENTIAL_ADNOMINAL,
    )
}
