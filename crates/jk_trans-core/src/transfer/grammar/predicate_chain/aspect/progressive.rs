use super::super::te_aux::completive_layer;
use super::*;
use crate::teiru_aspect;

const SAHEN_POTENTIAL_HEAD_SUFFIX: &str = "할 ";
const COMPLETIVE_STEM_ENDING: &str = "버리";
const RULE_ADNOMINAL_FINAL: &str = "chain.progressive_adnominal_final";
const NOTE_ADNOMINAL: &str = "ProgressiveAdnominal";
const NOTE_ADNOMINAL_FINAL: &str = "ProgressiveAdnominalFinal";

fn sahen_resultative_root(stem: &Stem) -> Option<&str> {
    let Some(AuxLayer::Potential { sahen: true, base_end }) = stem.aux() else {
        return None;
    };
    stem.text[..base_end].strip_suffix(SAHEN_POTENTIAL_HEAD_SUFFIX)
}

pub fn sahen_resultative_stem(stem: &Stem) -> Option<Stem> {
    let prefix = sahen_resultative_root(stem)?;
    let layer = Layer::new(LayerOp::Resultative, Join::Text, "되어 있", PredKind::Existence);
    Some(Stem::layered_text_regular_over(stem, prefix, PredKind::Action, layer))
}

fn sahen_completed_or_same(stem: &Stem) -> Stem {
    let Some(prefix) = sahen_resultative_root(stem) else {
        return stem.clone();
    };
    let completed = Stem::regular(format!("{prefix}{BECOMING_SURU_SUFFIX}"), PredKind::Action);
    completed.derived_from(stem)
}

fn dekiru_host_noun(content: &[Token]) -> Option<&Token> {
    let [.., noun, _dekiru] = content else {
        return None;
    };
    noun.is(pos::NOUN).then_some(noun)
}

pub fn is_sahen_potential(state: &ChainState, input: &ChainInput<'_>) -> bool {
    sahen_resultative_root(&state.stem).is_some()
        && dekiru_host_noun(input.content).is_none_or(|noun| {
            semantic_class::has_any_sym(
                noun.lemma.sym(),
                &[SemClass::SahenResultative, SemClass::SahenReady],
            )
        })
}

fn sahen_active_stem(stem: &Stem) -> Option<Stem> {
    let prefix = sahen_resultative_root(stem).filter(|prefix| !prefix.is_empty())?;
    let active = Stem::regular(format!("{prefix}{ACTIVE_SURU_SUFFIX}"), PredKind::Action);
    Some(active.derived_from(stem))
}

pub fn potential_base_or_same(stem: &Stem) -> Stem {
    stem.without_potential_layer()
        .filter(|inner| inner.text != stem.text)
        .or_else(|| sahen_active_stem(stem))
        .unwrap_or_else(|| stem.clone())
}

fn sahen_resultative_or_same(stem: &Stem) -> Stem {
    sahen_resultative_stem(stem).unwrap_or_else(|| stem.clone())
}

pub fn passive_resultative_is(state: &ChainState, input: &ChainInput<'_>, join: Join) -> bool {
    resultative_passive_join(state, input) == Some(join)
}

fn passive_unmeasured(input: &ChainInput<'_>) -> bool {
    teiru_aspect::passive_verdict(input.content).is_none()
}

fn resultative_stem(stem: &Stem, join: Join) -> Stem {
    Stem::layered_regular(stem, Layer::resultative(join))
}

fn contained_resultative_stem(stem: &Stem) -> Stem {
    let contained = stem.has_no_ops()
        && stem.source.as_ref().is_some_and(|source| {
            semantic_class::has(source.lemma.as_ref(), SemClass::ContainedStateVerb)
        });
    match stem.text.strip_suffix('가').filter(|_| contained) {
        Some(entered) => {
            let base = Stem::regular(entered, stem.kind).inherit_source(stem).derived_from(stem);
            resultative_stem(&base, Join::A)
        }
        None => resultative_stem(stem, Join::A),
    }
}

pub fn stative_descriptive_stem(stem: &Stem) -> Stem {
    Stem {
        kind: PredKind::Descriptive,
        ..stem.clone()
    }
}

pub fn is_naru_result_state(input: &ChainInput<'_>) -> bool {
    is_naru_content(input.content)
        && !is_dou_naru(input.content, input.prev_last())
}

pub fn is_naru_plain_stem(state: &ChainState) -> bool {
    state.stem.is_sourced(&["成る"], LexVia::Dictionary) && state.stem.has_no_ops()
}

fn is_literary_result_stem(state: &ChainState) -> bool {
    state.stem.text.ends_with('되') && state.stem.outer_necessity().is_none()
}

pub struct CarriedLets<'a> {
    pub passive_open: bool,
    pub potential_dropped: bool,
    pub potential_base: &'a Stem,
    pub consequence_state: bool,
    pub sahen_ready: bool,
    pub surface_past: bool,
    pub ta_follows: bool,
    pub stative_ready: bool,
    pub keeps: bool,
    pub completive_past: bool,
    pub collocation_ready: bool,
    pub naru_ready: bool,
    pub result_ready: bool,
    pub colloquial: bool,
    pub contained: bool,
    pub plain_present: bool,
    pub imperative_homograph: bool,
}

fn progressing_stem(base: &Stem) -> Stem {
    Stem::layered_regular(base, Layer::progressive())
}

fn honorific_progressing_stem(base: &Stem) -> Stem {
    if respect_apart(base).is_some() {
        progressing_stem(base)
    } else {
        Stem::layered(base, Layer::progressive_honorific(PredKind::Existence))
    }
}

fn naru_result_stem(state: &ChainState, lets: &CarriedLets<'_>) -> Stem {
    if state.stem.outer_is_become() {
        return progressing_stem(&state.stem);
    }
    let join = if lets.colloquial { Join::A } else { Join::Text };
    resultative_stem(&state.stem, join)
}

fn state_result_stem(state: &ChainState, lets: &CarriedLets<'_>) -> Stem {
    let literary = is_literary_result_stem(state) && !lets.colloquial;
    if lets.contained && !literary {
        contained_resultative_stem(&state.stem)
    } else if literary {
        resultative_stem(&state.stem, Join::Text)
    } else {
        resultative_stem(&state.stem, Join::A)
    }
}

fn completed_stem(stem: &Stem) -> Stem {
    let completive = completive_layer(stem);
    let already_completive = stem.text.ends_with(COMPLETIVE_STEM_ENDING)
        || stem.outer_layer().is_some_and(|outer| outer.op == completive.op);
    if already_completive { stem.clone() } else { Stem::layered(stem, completive) }
}

pub fn progressive_carried(state: &ChainState, input: &ChainInput<'_>, lets: &CarriedLets<'_>) -> Stem {
    let stem = &state.stem;
    if lets.potential_dropped {
        return progressing_stem(lets.potential_base);
    }
    if lets.consequence_state {
        return resultative_stem(stem, Join::Text);
    }
    if lets.sahen_ready {
        return if lets.surface_past && !lets.ta_follows {
            sahen_completed_or_same(stem)
        } else {
            sahen_resultative_or_same(stem)
        };
    }
    if passive_resultative_is(state, input, Join::Text) && (lets.passive_open || passive_unmeasured(input)) {
        return resultative_stem(stem, Join::Text);
    }
    if passive_resultative_is(state, input, Join::A) && (lets.passive_open || passive_unmeasured(input)) {
        return resultative_stem(stem, Join::A);
    }
    if lets.stative_ready {
        return stative_descriptive_stem(stem);
    }
    if lets.keeps {
        return if lets.completive_past { completed_stem(stem) } else { stem.clone() };
    }
    if lets.collocation_ready {
        return resultative_stem(stem, Join::A);
    }
    if lets.naru_ready {
        return naru_result_stem(state, lets);
    }
    if lets.result_ready {
        return state_result_stem(state, lets);
    }
    if lets.plain_present {
        let stand_in = if lets.imperative_homograph {
            ProgressiveStandIn::ImperativeHomograph
        } else {
            ProgressiveStandIn::No
        };
        return stem.clone().with_progressive_stand_in(stand_in);
    }
    progressing_stem(stem)
}

pub fn is_progressive_drop(state: &ChainState, input: &ChainInput<'_>, facts: &ProgressiveFacts) -> bool {
    let ends_adnominal = state.cursor + facts.consumed == input.tokens.len()
        && input.tokens[state.cursor + facts.consumed - 1].form.is_plain(JaForm::Adnominal);
    input.progressive_drop(ends_adnominal)
}

const HONORIFIC_ORA_CONSUMED: usize = 3;

pub fn honorific_ora_passive(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    Proposal::apply(
        state,
        input,
        HONORIFIC_ORA_CONSUMED,
        vec![
            Edit::Stem(honorific_progressing_stem(&state.stem)),
            Edit::Rule(RULE_PROGRESSIVE, ChainTag::Progressive),
        ],
        "HonorificProgressive",
    )
}

pub fn perfect_negation_proposal(
    state: &ChainState,
    input: &ChainInput<'_>,
    facts: &ProgressiveFacts,
) -> Option<Proposal> {
    let negation_at = state.cursor + facts.consumed;
    let negation_follows = input.perfect_negation_at == Some(negation_at)
        && input.tokens.get(negation_at..).is_some_and(starts_with_negation);
    negation_follows
        .then(|| {
            let negated = negated_teiru_reading(
                ProgressiveNegation::Action,
                input.content,
                &input.ctx.before,
                NegationEntry::Chain,
            )?;
            let edits = vec![Edit::NegatedTeiru(negated)];
            Transition::new(state, input, facts.consumed, edits, "ProgressivePerfectNegation")
        })
        .flatten()
        .map(Proposal::Apply)
}

pub struct ProgressiveFacts {
    pub consumed: usize,
}

pub fn progressive_facts(state: &ChainState, input: &ChainInput<'_>) -> Option<ProgressiveFacts> {
    let consumed = progressive_prefix_len(input.tokens, state.cursor)?;
    Some(ProgressiveFacts { consumed })
}

fn last_consumed<'a>(input: &'a ChainInput<'_>, state: &ChainState, facts: &ProgressiveFacts) -> &'a Token {
    &input.tokens[state.cursor + facts.consumed - 1]
}

pub fn is_volitional_verb(state: &ChainState, input: &ChainInput<'_>, facts: &ProgressiveFacts) -> bool {
    let last = last_consumed(input, state, facts);
    last.form.is(JaForm::Volitional) && last.is(pos::VERB)
}

pub fn is_oro_volitional(state: &ChainState, input: &ChainInput<'_>, facts: &ProgressiveFacts) -> bool {
    is_volitional_verb(state, input, facts) && last_consumed(input, state, facts).surface.starts_with("おろ")
}

pub fn has_speech_head(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|token| {
        semantic_class::has_sym(token.lemma.sym(), SemClass::PcHasSpeechHead)
    })
}

fn contracted_modifier(
    state: &ChainState,
    input: &ChainInput<'_>,
    facts: &ProgressiveFacts,
) -> bool {
    let last = last_consumed(input, state, facts);
    facts.consumed == 1
        && is_contracted_iru(last)
        && semantic_class::has_sym(last.surface.sym(), SemClass::TeruDeruSurface)
        && contracted_progressive_modifier_continues(input)
}

fn adnominal_inflection(state: &ChainState, input: &ChainInput<'_>) -> Inflection {
    let (ending, rule_id) =
        adnominal_dake_choice(input, "chain.progressive_adnominal_dake", "chain.progressive_adnominal");
    state.inflection(ending, rule_id)
}

pub fn adnominal_end(
    state: &ChainState,
    input: &ChainInput<'_>,
    facts: &ProgressiveFacts,
    carried: &Stem,
    past_now: bool,
) -> Proposal {
    let note_over_progressive =
        |label| vec![Note::new(state.cursor, state.cursor + facts.consumed, label)];
    if input.ctx.next.head_is_nominal || contracted_modifier(state, input, facts) {
        let adnominal = state.inflection_past_if(adnominal_inflection(state, input), past_now);
        return Proposal::Done(carried.clone(), adnominal, note_over_progressive(NOTE_ADNOMINAL));
    }
    if input.closes_or_comma() {
        let final_form = state.inflection(FrameEnding::DECLARATIVE, RULE_ADNOMINAL_FINAL);
        return Proposal::Done(
            carried.clone(),
            state.inflection_past_if(final_form, past_now),
            note_over_progressive(NOTE_ADNOMINAL_FINAL),
        );
    }
    Proposal::fail()
}
