use super::*;
use super::step::Step;
use super::te_demand::benefactive_demand;
use super::super::interp::shimo_ichidan_ra;
use crate::verb_transitivity::{Transitivity, transitivity_of_verb};

const RULE_BENEFACTIVE_PROPOSITIVE: &str = "chain.benefactive_propositive";
const RULE_DEMAND_IMPERATIVE: &str = "chain.benefactive_demand_imperative";
const RULE_GIVE_FINAL: &str = "chain.benefactive_give_final";
const RULE_KEEP_PLAIN_FINAL: &str = "chain.benefactive_keep_plain";
const RULE_AUXILIARY_VOLITIONAL: &str = "chain.auxiliary_volitional";
const RULE_ADNOMINAL: &str = "chain.te_auxiliary_adnominal";
const RULE_ADNOMINAL_FINAL: &str = "chain.te_auxiliary_adnominal_final";
const RULE_TE_AUXILIARY: &str = "chain.te_auxiliary";

pub struct TeAuxRead<'a> {
    pub state: &'a ChainState,
    pub input: &'a ChainInput<'a>,
    pub op: &'static str,
    pub new_stem: &'a Stem,
    pub consumed: usize,
    pub source_benefactive: bool,
    pub last_consumed: &'a Token,
    pub ends_here: bool,
    pub after_aux: &'a [Token],
    pub tail_particles: bool,
}

impl<'a> TeAuxRead<'a> {
    pub fn of(state: &'a ChainState, input: &'a ChainInput<'a>, facts: &'a AuxMatch) -> Self {
        let (new_stem, consumed, op) = (&facts.stem, facts.consumed, facts.op);
        let after_aux = &input.tokens[state.cursor + consumed..];
        let tail_particles = !after_aux.is_empty()
            && after_aux.iter().all(|t| t.is_plain_final_particle(SemClass::FinalNeNaYoNasaiLemma));
        Self {
            state,
            input,
            op,
            new_stem,
            consumed,
            source_benefactive: facts.source_benefactive,
            last_consumed: &input.tokens[state.cursor + consumed - 1],
            ends_here: state.cursor + consumed == input.tokens.len(),
            after_aux,
            tail_particles,
        }
    }

    pub fn note_to_end(&self, name: &'static str) -> Vec<Note> {
        vec![Note::new(self.state.cursor, self.input.tokens.len(), name)]
    }

    pub fn is_cha_volitional(&self) -> bool {
        self.op == "Completive"
            && self.last_consumed.is_lemma(pos::AUX_VERB, "ちゃう")
            && self.last_consumed.form.is(JaForm::Volitional)
            && self.state.cursor > 0
            && self.input.tokens[self.state.cursor - 1].is_receive_benefactive_aux()
    }

    pub fn is_receive_benefactive(&self) -> bool {
        matches!(self.op, "Benefactive" | "BenefactiveHonorific")
            && self.last_consumed.is_receive_benefactive_aux()
    }

    pub fn is_morau_volitional(&self) -> bool {
        self.is_receive_benefactive() && self.last_consumed.form.is(JaForm::Volitional)
    }

    pub fn causative_before(&self) -> bool {
        self.state.cursor > 0
            && self.input.tokens[self.state.cursor - 1].is_causative_aux()
    }

    fn guesses_third_person_favor(&self) -> bool {
        self.last_consumed.is_lemma(pos::VERB_NON_INDEPENDENT, "呉れる")
            && self.input.ctx.before.third_person_subject()
    }

    pub fn closes_with_particles(&self) -> bool {
        self.ends_here || self.tail_particles
    }

    fn tail_ne_yo(&self) -> bool {
        self.tail_particles
            && self.after_aux.iter().all(|t| semantic_class::has_exact_lemma(t, SemClass::NeYoLemma))
    }

    pub fn aru_kept(&self) -> bool {
        self.op == "Preparative"
            && self.last_consumed.is_lemma_untagged(pos::VERB_NON_INDEPENDENT, "有る")
    }

    fn polite_desiderative(&self) -> bool {
        matches!(self.op, "DesiderativeBenefactiveHaNaiPolite" | "DesiderativeBenefactiveNotPolite")
    }

    fn notes_over_aux(&self, label: &'static str) -> Vec<Note> {
        vec![Note::new(self.state.cursor, self.state.cursor + self.consumed, label)]
    }
}

fn proposal_of(step: Step, carried: &Stem) -> Option<Proposal> {
    match step {
        Step::Pass => None,
        decided => decided.resolve(carried.clone()).ok(),
    }
}

pub fn benefactive_demand_proposal(read: &TeAuxRead) -> Option<Proposal> {
    proposal_of(benefactive_demand(read), read.new_stem)
}

pub fn kure_plain_question_proposal(read: &TeAuxRead) -> Option<Proposal> {
    proposal_of(kure_plain_question(read), read.new_stem)
}

pub fn demand_imperative_stem(read: &TeAuxRead) -> Stem {
    let Some(AuxLayer::Benefactive { base_end }) = read.new_stem.aux() else {
        return read.new_stem.clone();
    };
    let base = read.new_stem.text[..base_end].to_string();
    Stem::layered_text_over(
        read.new_stem,
        &base,
        PredKind::Action,
        benefactive_layer(benefactive::named::REQUEST_TE_MORAU_DEMAND),
    )
}

fn give_promise_lemma(token: &Token) -> bool {
    semantic_class::has_exact_lemma(token, SemClass::InterpGivePromiseLemma)
}

fn keep_plain_lemma(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::PcTokenPredHit4)
}

pub fn benefactive_propositive(read: &TeAuxRead, wonder: bool) -> Proposal {
    let mood = if wonder {
        FrameEnding::WONDER
    } else if read.guesses_third_person_favor() {
        FrameEnding::GUESS_FINAL
    } else if read.tail_ne_yo() || read.input.ctx.before.joint_action() {
        FrameEnding::PROPOSITIVE
    } else {
        FrameEnding::CONFIRM
    };
    Proposal::Done(
        read.new_stem.clone(),
        read.state
            .inflection(mood.with_aux_mood(AuxMood::Benefactive), RULE_BENEFACTIVE_PROPOSITIVE),
        read.note_to_end("BenefactivePropositive"),
    )
}

pub fn demand_imperative(read: &TeAuxRead) -> Proposal {
    Proposal::Done(
        demand_imperative_stem(read),
        read.state
            .inflection(FrameEnding::IMPERATIVE, RULE_DEMAND_IMPERATIVE)
            .with_polarity(Polarity::Affirmative),
        read.note_to_end("BenefactiveDemandImperative"),
    )
}

fn topic_does_the_favor(read: &TeAuxRead) -> bool {
    let acts_on_topic = read
        .input
        .content
        .iter()
        .rfind(|token| !token.is_lemma(pos::VERB, "為る"))
        .is_some_and(|act| {
            transitivity_of_verb(act.lemma.as_ref()) == Some(Transitivity::Transitive)
        })
        && voice::governed_object_head(read.input).is_none();
    read.input.ctx.before.third_person_topic() && !acts_on_topic
}

pub fn benefactive_final_proposal(read: &TeAuxRead) -> Option<Proposal> {
    let last = read.last_consumed;
    let gives = give_promise_lemma(last) && !shimo_ichidan_ra(last);
    let (ending, rule_id) = if gives && topic_does_the_favor(read) {
        (FrameEnding::DECLARATIVE.with_final_shade(FinalShade::KeepPlain), RULE_GIVE_FINAL)
    } else if gives {
        (FrameEnding::DECLARATIVE.with_final_shade(FinalShade::GivePromise), RULE_GIVE_FINAL)
    } else if keep_plain_lemma(last) {
        (FrameEnding::DECLARATIVE.with_final_shade(FinalShade::KeepPlain), RULE_KEEP_PLAIN_FINAL)
    } else {
        return None;
    };
    Some(Proposal::Done(
        read.new_stem.clone(),
        read.state.inflection(ending, rule_id),
        read.notes_over_aux("BenefactiveFinal"),
    ))
}

pub fn auxiliary_volitional(read: &TeAuxRead, wonder: bool) -> Proposal {
    let confirms = read.input.ctx.before.first_person_ga()
        || (read.ends_here
            && read.op == "Preparative"
            && is_speech_receipt_head(read.input.content));
    let mood = if wonder {
        FrameEnding::WONDER
    } else if confirms {
        FrameEnding::CONFIRM
    } else {
        FrameEnding::PROPOSITIVE
    };
    Proposal::Done(
        read.new_stem.clone(),
        read.state
            .inflection(mood.with_aux_mood(AuxMood::Volitional), RULE_AUXILIARY_VOLITIONAL),
        read.notes_over_aux("AuxiliaryVolitional"),
    )
}

pub fn adnominal_end(read: &TeAuxRead) -> Proposal {
    let state = read.state;
    if read.input.ctx.next.head_is_nominal {
        let (ending, _) = adnominal_kind_before(read.input.adnominal_head_first());
        let adnominal = state.inflection(ending, RULE_ADNOMINAL);
        let notes = read.notes_over_aux("TeAuxiliaryAdnominal");
        if read.op == "DesiderativeBenefactive" {
            let hope = Stem::layered_regular(&state.stem, desire_layer(desire::named::HOPE_TE_HOSHII));
            return Proposal::Done(hope, adnominal, notes);
        }
        let inflection = state.inflection_past_if(adnominal, read.aru_kept());
        return Proposal::Done(read.new_stem.clone(), inflection, notes);
    }
    if read.input.closes_or_comma() {
        let final_form = state.inflection(FrameEnding::DECLARATIVE, RULE_ADNOMINAL_FINAL);
        return Proposal::Done(
            read.new_stem.clone(),
            state.inflection_past_if(final_form, read.aru_kept()),
            read.notes_over_aux("TeAuxiliaryAdnominalFinal"),
        );
    }
    Proposal::fail()
}

pub fn default_apply(read: &TeAuxRead) -> Proposal {
    let stem = Edit::Stem(read.new_stem.clone());
    let rule = Edit::Other(RULE_TE_AUXILIARY);
    let mut edits = if read.polite_desiderative() {
        vec![stem, rule, Edit::Polite(true)]
    } else if read.aru_kept() {
        vec![stem, Edit::CompletedAspect, rule]
    } else {
        vec![stem, rule]
    };
    if read.source_benefactive {
        edits.push(Edit::SourceBenefactive);
    }
    Proposal::apply(read.state, read.input, read.consumed, edits, read.op)
}

pub fn causee_ni_before(input: &ChainInput<'_>) -> bool {
    use crate::transfer::grammar::content_may_govern_ni;
    input.ctx.scope.causee_ni_before
        && !content_may_govern_ni(input.content)
}

fn kure_plain_question(read: &TeAuxRead) -> Step {
    match super::super::modal::kure_plain_question_request(read.state, read.input, read.new_stem, read.last_consumed) {
        Some(proposal) => Step::Return(proposal),
        None => Step::Pass,
    }
}
