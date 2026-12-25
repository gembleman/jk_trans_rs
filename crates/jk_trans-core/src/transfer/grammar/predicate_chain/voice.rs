use crate::transfer::construction::Demonstrative;
use crate::transfer::context::facts::FactEnv;
use crate::transfer::grammar::nominal_chain::role::argument_is_person;
use crate::transfer::grammar::nominal_chain::head::{has_person_tail_evidence, is_dative_personal};
use crate::transfer::idiom_value::{Idiom, IdiomRow, KeyKind, idiom_value};
use crate::transfer::lexical_passive::{is_compound_passive, lexical_passive_of, reads_as_passive};
use crate::hada_verb;
use crate::passive_use::undergoing_for_unused;
use crate::conjugate::Negator;
use crate::sahen_passive::{SahenPassive, SahenPassiveForm};
use crate::noun_class::NounClass;
use crate::transfer::bunsetsu::{sahen_host_causes, sahen_host_passive_form, sahen_host_transitivity};
use crate::verb_transitivity::Transitivity;
use crate::token::{HouSense, ctype, joined_surface, pos};
use super::*;
use crate::dictionary::CollocationVoice;
use crate::transfer::grammar::{NeighborContext, ResultComplement};
use crate::sahen_active::SubjectMark;
use super::te_aux::starts_with_negation;
use super::stem::aux_verb::compound_layer::{is_v2_after_voice, v2_prefix_of};
use crate::transfer::table_eval::columns::EnumIn;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, require_tail_pair};
use crate::transfer::table_eval;
use crate::lemma::TailKind;
use crate::transfer::lexicon::is_kanji_char;
use crate::transfer::table_eval::static_tables::{
    COMPELLED_OBLIGATION_TAIL_REF, CompelledObligationTailRowIn, RESULT_CAUSATION_REF,
    ResultCausationRowIn, necessity_tail,
};
use jk_trans_rules_ir::generate_schema::{
    ArgumentClass, CompelledEnding, CompelledTense, Polarity, ResultCausation, Truth,
};

pub mod base;
pub mod construction;

pub use base::voice_stage;
pub use jk_trans_rules_ir::generate_schema::CompelledForm;
use construction::construction_plain_stage;
use jk_trans_rules_ir::chain_ir::StageFn;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LexicalPassiveShape {
    DoeEnding,
    JiEnding,
    ObjectTaking,
    Other,
}

#[derive(Clone)]
pub struct LexicalPassive {
    pub stem: Stem,
    pub shape: LexicalPassiveShape,
}

impl LexicalPassive {
    pub fn new(stem: Stem) -> Self {
        let shape = if stem.text.ends_with('되') {
            LexicalPassiveShape::DoeEnding
        } else if stem.text.ends_with('지') {
            LexicalPassiveShape::JiEnding
        } else if stem.text.ends_with('받') || stem.text.ends_with("당하") {
            LexicalPassiveShape::ObjectTaking
        } else {
            LexicalPassiveShape::Other
        };
        Self { stem, shape }
    }

    fn is_mechanical(&self) -> bool {
        matches!(self.shape, LexicalPassiveShape::DoeEnding | LexicalPassiveShape::JiEnding)
    }

    fn takes_object(&self) -> bool {
        self.shape == LexicalPassiveShape::ObjectTaking
    }

    fn arrives_from(&self, active: &Stem) -> bool {
        self.stem.text.strip_suffix('오') == Some(active.a_form().as_ref())
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum KataReading {
    OnlyKata,
    AnyKana,
}

pub fn kata_head(input: &ChainInput<'_>, reading: KataReading) -> bool {
    input.ctx.next.head_is_nominal
        && input.adnominal_head_first().is_some_and(|noun| {
            noun.surface.as_ref() == "方"
                && (reading == KataReading::AnyKana
                    || input.ctx.adnominal_head_hou_sense == Some(HouSense::Person))
        })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PassiveFormation {
    Lexical,
    Productive,
}

pub fn formed_voice_passive_stem(base: &Stem, input: &ChainInput<'_>) -> (Stem, PassiveFormation) {
    let unlisted = input.passive_lexical_stem.is_none() && input.sino_verbal_passive_stem.is_none();
    if unlisted && let Some(formed) = passive_under_v2_prefix(base, input) {
        return formed;
    }
    let formed = formed_passive_stem(
        base,
        input.is_suru_bunsetsu,
        input.passive_lexical_stem.as_ref(),
        input.sino_verbal_passive_stem.as_ref(),
    );
    let verb = input.content.last().map_or("", |token| token.lemma_base());
    undergoing_for_unused(base, &formed.0, verb).map_or(formed, |undergone| (undergone, PassiveFormation::Lexical))
}

fn passive_under_v2_prefix(base: &Stem, input: &ChainInput<'_>) -> Option<(Stem, PassiveFormation)> {
    let prefix = format!("{} ", v2_prefix_of(input.content)?);
    let main_text = base.text.strip_prefix(&prefix)?;
    let main = Stem::new(main_text, base.kind).derived_from(base);
    let suru = matches!(input.content, [.., suru, _] if suru.lemma.as_ref() == "為る");
    let (passive, formation) = formed_passive_stem(&main, suru, None, None);
    let marker = passive.outer_op();
    let prefixed = passive.with_prefix(&prefix);
    let marked = match marker {
        Some(op) => prefixed.marked(op),
        None => prefixed,
    };
    Some((marked, formation))
}

pub fn voice_passive_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    formed_voice_passive_stem(base, input).0
}

pub fn voice_passive_by_content_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    let lexical = input
        .content
        .split_last()
        .and_then(|(verb, prefix)| passive_entry_of_verb(input.dictionary, &joined_surface(prefix), verb, None))
        .and_then(passive_stem_from_entry);
    lexical.map_or_else(|| voice_passive_stem(base, input), |stem| lexical_passive(&LexicalPassive::new(stem)))
}

const PASSIVE_AGENT_NI: &str = "PassiveAgentNi";

fn governs_object_argument(input: &ChainInput<'_>) -> bool {
    governed_object(input.ctx).is_some()
}

fn names_left_place(noun: &Token) -> bool {
    let classes = crate::noun_class::token_noun_classes(noun);
    !classes.iter().any(|class| matches!(class, NounClass::Person | NounClass::Time))
        && classes.iter().any(|class| matches!(class, NounClass::Place | NounClass::Group | NounClass::Org))
}

pub fn expulsion_from_source(input: &ChainInput<'_>, state: &ChainState) -> Option<(Stem, usize)> {
    let lemma = input.content.last()?.lemma.as_ref();
    let expelled = idiom_value(Idiom::ExpulsionPassive, KeyKind::Lemma, lemma)?;
    let (env, _, object) = governed_object(input.ctx)?;
    let source = &env.segments[object];
    if !names_left_place(source.content(env.tokens).last()?) {
        return None;
    }
    let particle = source.function.end.checked_sub(1)?;
    let op = PredOp::Passive { form: PassiveForm::Eojida, lexical: true };
    let stem = Stem::regular(expelled.korean.to_string(), PredKind::Action).derived_from(&state.stem);
    Some((stem.marked(op), particle))
}

pub fn governed_object_head<'a>(input: &ChainInput<'a>) -> Option<&'a Token> {
    let (env, _, object) = governed_object(input.ctx)?;
    env.segments[object].content(env.tokens).last()
}

pub fn object_is_another_persons(input: &ChainInput<'_>) -> bool {
    let Some((env, _, object)) = governed_object(input.ctx) else {
        return false;
    };
    let before = &env.tokens[..env.segments[object].content.start];
    matches!(before, [.., owner, no] if no.is_no_case_particle()
        && !semantic_class::has_sym(owner.lemma.sym(), SemClass::ReflexivePronoun)
        && argument_is_person(std::slice::from_ref(owner)))
}

pub(super) fn governed_object<'a>(
    ctx: &NeighborContext<'a>,
) -> Option<(FactEnv<'a>, usize, usize)> {
    let (env, index) = ctx.prev.lazy.env_and_index()?;
    let agent_particle = ctx.scope.agent_particle_token;
    let complement = match ctx.scope.result_before {
        ResultComplement::Adverbial => index.checked_sub(1),
        ResultComplement::Absent | ResultComplement::Instrumental => None,
    };
    let object = env
        .kakari
        .dependents(index)
        .chain(index.checked_sub(1))
        .filter(|&dependent| is_object_argument(&env, dependent, index, agent_particle, complement))
        .max()?;
    Some((env, index, object))
}

pub(super) fn clause_writes_object(ctx: &NeighborContext<'_>) -> bool {
    ctx.prev.lazy.env_and_index().is_some_and(|(env, index)| {
        env.tokens[..env.segments[index].content.start]
            .iter()
            .rev()
            .take_while(|token| !(token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::PERIOD)))
            .any(|token| token.is_surface(pos::CASE_PARTICLE, "を"))
    })
}

pub(super) fn clause_names_place(ctx: &NeighborContext<'_>) -> bool {
    ctx.prev.lazy.env_and_index().is_some_and(|(env, index)| {
        env.tokens[..env.segments[index].content.start]
            .iter()
            .rev()
            .take_while(|token| !(token.is(pos::VERB) || token.is(pos::PERIOD)))
            .any(Token::is_ni_case_particle)
    })
}

fn subject_mark(env: &FactEnv<'_>, segment: usize) -> Option<SubjectMark> {
    let bunsetsu = &env.segments[segment];
    let (particle, before) = bunsetsu.function(env.tokens).split_last()?;
    if bunsetsu.kind != BunsetsuKind::Nominal
        || before.iter().any(|token| token.is(pos::CASE_PARTICLE))
    {
        return None;
    }
    if particle.is_surface(pos::CASE_PARTICLE, "が") {
        Some(SubjectMark::Ga)
    } else if particle.is_surface(pos::BINDING_PARTICLE, "は")
        || particle.is_surface(pos::BINDING_PARTICLE, "も")
    {
        Some(SubjectMark::Topic)
    } else {
        None
    }
}

pub(super) fn governed_subject<'a>(
    ctx: &NeighborContext<'a>,
) -> Option<(SubjectMark, &'a Token)> {
    let (env, index) = ctx.prev.lazy.env_and_index()?;
    let (subject, mark) = env
        .kakari
        .dependents(index)
        .chain(index.checked_sub(1))
        .filter(|&dependent| is_nearest_predicate_in_sentence(&env, dependent, index, None))
        .filter_map(|dependent| Some((dependent, subject_mark(&env, dependent)?)))
        .max_by_key(|&(dependent, _)| dependent)?;
    let head = env.segments[subject].content(env.tokens).last()?;
    Some((mark, head))
}

const BECOMES_TO_ACT_ENDING: &str = "게 되";
const PHRASE_OBJECT_TO_SUBJECT: [(&str, &str); 2] = [("을 ", "이 "), ("를 ", "가 ")];

pub fn subject_marked_phrase(input: &ChainInput<'_>, state: &ChainState, mut passive: Stem) -> Stem {
    if input.ctx.scope.agent_active_node.is_some()
        || state.stem.outer_is_causative()
        || !cannot_keep_object(&passive)
    {
        return passive;
    }
    let object = PHRASE_OBJECT_TO_SUBJECT
        .into_iter()
        .filter_map(|(object, subject)| passive.text.rfind(object).map(|at| (at, object, subject)))
        .max_by_key(|&(at, ..)| at);
    if let Some((at, object, subject)) = object {
        passive.text.replace_range(at..at + object.len(), subject);
    }
    passive
}

pub fn promotable_object_particle(
    input: &ChainInput<'_>,
    state: &ChainState,
    passive: &Stem,
) -> Option<usize> {
    let lemma = input.content.last()?.lemma.as_ref();
    let table_passive = input.passive_lexical_stem.is_none() && is_affix_passive(&state.stem, passive);
    if input.ctx.scope.agent_active_node.is_some()
        || !(cannot_keep_object(passive) || table_passive)
        || state.stem.outer_is_causative()
        || is_path_object_verb(lemma)
    {
        return None;
    }
    let (env, predicate, object) = governed_object(input.ctx)?;
    if has_subject_argument(&env, predicate) && !is_intransitive_lexical_passive(passive) {
        return None;
    }
    env.segments[object].function.end.checked_sub(1)
}

fn cannot_keep_object(passive: &Stem) -> bool {
    passive.outer_passive_form().is_some()
        && !passive.text.ends_with(BECOMES_TO_ACT_ENDING)
        && (LexicalPassive::new(passive.clone()).is_mechanical()
            || semantic_class::has(&passive.text, SemClass::SubjectOnlyPassiveStem)
            || crate::verb_government::korean_stem_never_takes_object(&passive.text))
}

fn is_intransitive_lexical_passive(passive: &Stem) -> bool {
    cannot_keep_object(passive) && !LexicalPassive::new(passive.clone()).is_mechanical()
}

fn is_path_object_verb(lemma: &str) -> bool {
    crate::verb_transitivity::is_intransitive_verb(lemma)
        || semantic_class::has(lemma, SemClass::PathMotionVerb)
}

fn has_subject_argument(env: &FactEnv<'_>, predicate: usize) -> bool {
    env.kakari
        .dependents(predicate)
        .chain(predicate.checked_sub(1))
        .any(|segment| is_marked_nominal(env, segment, "が"))
}

fn is_marked_nominal(env: &FactEnv<'_>, segment: usize, particle: &str) -> bool {
    let bunsetsu = &env.segments[segment];
    bunsetsu.kind == BunsetsuKind::Nominal
        && bunsetsu
            .function(env.tokens)
            .last()
            .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, particle))
}

fn is_object_argument(
    env: &FactEnv<'_>,
    segment: usize,
    predicate: usize,
    agent_particle: Option<usize>,
    complement: Option<usize>,
) -> bool {
    is_marked_nominal(env, segment, "を")
        && !opens_postposition_frame(env, segment, agent_particle)
        && is_nearest_predicate_in_sentence(env, segment, predicate, complement)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArgumentCase {
    Ni,
    Wo,
}

#[derive(Clone, Copy)]
struct GovernedArguments {
    ni: ArgumentClass,
    wo: ArgumentClass,
    ni_is_speaker: bool,
    ni_beyond_place: bool,
}

fn argument_case(env: &FactEnv<'_>, segment: usize) -> Option<ArgumentCase> {
    let bunsetsu = &env.segments[segment];
    let function = bunsetsu.function(env.tokens);
    let content = &env.tokens[bunsetsu.content.start..bunsetsu.content.end];
    if bunsetsu.kind != BunsetsuKind::Nominal {
        None
    } else if crate::transfer::grammar::nominal_chain::content::ni_argument_marker(function).is_some()
        && !crate::transfer::grammar::nominal_chain::is_adverbial_ni_content(content)
    {
        Some(ArgumentCase::Ni)
    } else if function.last().is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "を")) {
        Some(ArgumentCase::Wo)
    } else {
        None
    }
}

fn argument_class(env: &FactEnv<'_>, segment: usize) -> ArgumentClass {
    let content = &env.segments[segment].content;
    let is_person = env.tokens[content.start..content.end].last().is_some_and(|head| {
        head.is(pos::PRONOUN) || is_dative_personal(head) || has_person_tail_evidence(head)
    });
    if is_person { ArgumentClass::Person } else { ArgumentClass::Other }
}

fn governed_arguments(input: &ChainInput<'_>) -> GovernedArguments {
    let mut found = GovernedArguments {
        ni: ArgumentClass::Absent,
        wo: ArgumentClass::Absent,
        ni_is_speaker: false,
        ni_beyond_place: false,
    };
    let Some((env, index)) = input.ctx.prev.lazy.env_and_index() else {
        return found;
    };
    let agent_particle = input.ctx.scope.agent_particle_token;
    let complement = match input.ctx.scope.result_before {
        ResultComplement::Adverbial => index.checked_sub(1),
        ResultComplement::Absent | ResultComplement::Instrumental => None,
    };
    for dependent in env.kakari.dependents(index) {
        let Some(case) = argument_case(&env, dependent) else {
            continue;
        };
        if complement == Some(dependent)
            || opens_postposition_frame(&env, dependent, agent_particle)
            || !is_nearest_predicate_in_sentence(&env, dependent, index, complement)
        {
            continue;
        }
        let class = argument_class(&env, dependent);
        let content = &env.segments[dependent].content;
        found.ni_is_speaker |= case == ArgumentCase::Ni
            && crate::transfer::grammar::nominal_chain::is_first_person_content(
                &env.tokens[content.start..content.end],
            );
        found.ni_beyond_place |= case == ArgumentCase::Ni
            && !env.tokens[content.start..content.end].last().is_some_and(names_place_or_time);
        let slot = match case {
            ArgumentCase::Ni => &mut found.ni,
            ArgumentCase::Wo => &mut found.wo,
        };
        if *slot != ArgumentClass::Person {
            *slot = class;
        }
    }
    found
}

fn names_place_or_time(noun: &Token) -> bool {
    let classes = crate::noun_class::token_noun_classes(noun);
    noun.is(pos::NOUN_PROPER_PLACE)
        || semantic_class::has_sym(noun.surface.sym(), SemClass::PlacePronounSurface)
        || (!classes.contains(&NounClass::Person)
            && classes.iter().any(|class| matches!(class, NounClass::Place | NounClass::Time)))
}

pub(super) fn governs_non_place_ni_argument(input: &ChainInput<'_>) -> bool {
    governed_arguments(input).ni_beyond_place
}

pub(super) fn governs_person_ni_argument(input: &ChainInput<'_>) -> bool {
    governed_arguments(input).ni == ArgumentClass::Person
}

pub(super) fn governs_ni_argument(input: &ChainInput<'_>) -> bool {
    governed_arguments(input).ni != ArgumentClass::Absent
}

fn governs_speaker_ni(input: &ChainInput<'_>) -> bool {
    governed_arguments(input).ni_is_speaker
}

fn concessive_tail(tail: &[Token]) -> bool {
    tail.first().is_some_and(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::VoiceConcessiveTailSurface)
            || (token.is_te_de() && tail.get(1).is_some_and(|next| next.surface.as_ref() == "も"))
    })
}

#[derive(Default)]
struct ObjectScan {
    depth: isize,
    floor: isize,
    sentence_ended: bool,
}

impl ObjectScan {
    fn advance(&mut self, tokens: &[Token]) {
        for token in tokens {
            self.depth += nesting_step(token);
            self.floor = self.floor.min(self.depth);
            self.sentence_ended |= token.is_sentence_end_mark();
        }
    }

    fn is_enclosed(&self) -> bool {
        self.depth > self.floor
    }
}

fn nesting_step(token: &Token) -> isize {
    if token.is(pos::BRACKET_OPEN) {
        1
    } else if token.is(pos::BRACKET_CLOSE) {
        -1
    } else {
        0
    }
}

fn is_nearest_predicate_in_sentence(
    env: &FactEnv<'_>,
    object: usize,
    predicate: usize,
    complement: Option<usize>,
) -> bool {
    let mut scan = ObjectScan::default();
    for index in object + 1..=predicate {
        let segment = &env.segments[index];
        let lead_end = segment.content.start.clamp(segment.span.start, segment.span.end);
        scan.advance(&env.tokens[segment.span.start..lead_end]);
        if scan.sentence_ended {
            return false;
        }
        let is_predicate_segment =
            segment.kind == BunsetsuKind::Predicate && complement != Some(index);
        let bears_predicate = index == predicate || is_predicate_segment;
        if bears_predicate && !scan.is_enclosed() {
            return index == predicate;
        }
        if index == predicate {
            return false;
        }
        scan.advance(&env.tokens[lead_end..segment.span.end]);
    }
    false
}

fn opens_postposition_frame(
    env: &FactEnv<'_>,
    segment: usize,
    agent_particle: Option<usize>,
) -> bool {
    env.segments.get(segment + 1).is_some_and(|following| {
        matches!(following.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial)
            && is_frame_complement(following, env.tokens, agent_particle)
    })
}

fn is_frame_complement(
    following: &Bunsetsu,
    tokens: &[Token],
    agent_particle: Option<usize>,
) -> bool {
    let function = following.function(tokens);
    let ni_is_agent = agent_particle.is_some_and(|particle| particle + 1 == following.function.end);
    (ends_with_postposition_frame(function) && !ni_is_agent) || ends_with_toshite(function)
}

fn ends_with_postposition_frame(function: &[Token]) -> bool {
    function.last().is_some_and(Token::is_postposition_frame)
}

fn is_case_particle_base(token: &Token, base: &str) -> bool {
    let written: &str =
        if token.orth_base.is_empty() { token.surface.as_ref() } else { &token.orth_base };
    token.is(pos::CASE_PARTICLE) && written == base
}

fn ends_with_toshite(function: &[Token]) -> bool {
    let [.., to, suru, te] = function else {
        return false;
    };
    is_case_particle_base(to, "と")
        && suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && te.is_te_de()
}

fn has_object_taking_passive_verb(input: &ChainInput<'_>) -> bool {
    input.passive_lexical_stem.as_ref().is_some_and(LexicalPassive::takes_object)
}

fn receive_converse(base: &Stem) -> Option<&'static IdiomRow> {
    idiom_value(Idiom::ReceiveConverse, KeyKind::KoreanStem, &base.text)
}

fn receive_passive_stem(base: &Stem, input: &ChainInput<'_>, op: &str) -> Option<Stem> {
    let converse = receive_converse(base)?;
    let dative_agent_passive = op == PASSIVE_AGENT_NI && input.ctx.scope.agent_active_dative;
    let own_object_passive = has_object_taking_passive_verb(input);
    let ni_beside_compound_agent = input.ctx.scope.ni_beside_compound_agent;
    if dative_agent_passive
        || own_object_passive
        || ni_beside_compound_agent
        || !governs_object_argument(input)
    {
        return None;
    }
    let received = Stem::regular(converse.korean, PredKind::Action).derived_from(base);
    Some(received.marked(PredOp::Passive { form: PassiveForm::Bada, lexical: true }))
}

const GIVE_STEM_END: char = '주';
const RECEIVE_STEM_END: char = '받';

fn suppletive_receiving(given: &str, progressive: bool) -> Option<String> {
    let word_starts = std::iter::once(0).chain(given.match_indices(' ').map(|(at, _)| at + 1));
    word_starts.into_iter().find_map(|start| {
        let (lead, verb) = given.split_at(start);
        let row = idiom_value(Idiom::GiveConverse, KeyKind::KoreanStem, verb)?;
        Some(format!("{lead}{}", row.pick(progressive)))
    })
}

fn thing_is_subject(input: &ChainInput<'_>) -> bool {
    !governs_object_argument(input)
        && input
            .ctx
            .prev
            .lazy
            .env_and_index()
            .is_some_and(|(env, predicate)| has_subject_argument(&env, predicate))
}

fn previous_segment_is_continuative_verb(env: &FactEnv<'_>, predicate: usize) -> bool {
    predicate.checked_sub(1).is_some_and(|previous| {
        let last = &env.tokens[env.segments[previous].span.end - 1];
        (last.is(pos::VERB) || last.is(pos::AUX_VERB)) && last.has_continuative_surface()
    })
}

fn is_bare_demonstrative_adverb(env: &FactEnv<'_>, segment: usize) -> bool {
    let bunsetsu = &env.segments[segment];
    bunsetsu.function(env.tokens).is_empty()
        && matches!(bunsetsu.content(env.tokens), [only]
            if only.is(pos::ADVERB) && Demonstrative::from_iu_token(only).is_some())
}

fn is_quoted_complement(env: &FactEnv<'_>, segment: usize) -> bool {
    let last = env.segments[segment].span.end - 1;
    env.tokens[last].is_quote_particle()
        && last.checked_sub(1).is_some_and(|before| {
            let quoted = &env.tokens[before];
            !quoted.is(pos::ADVERB) && !quoted.is(pos::CASE_PARTICLE)
        })
}

fn says_how_the_reply_went(env: &FactEnv<'_>, predicate: usize) -> bool {
    env.kakari
        .dependents(predicate)
        .chain(predicate.checked_sub(1))
        .any(|segment| {
            is_quoted_complement(env, segment) || is_bare_demonstrative_adverb(env, segment)
        })
}

fn is_reply_manner(env: &FactEnv<'_>, segment: usize) -> bool {
    let bunsetsu = &env.segments[segment];
    let marked = bunsetsu
        .function(env.tokens)
        .last()
        .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "で") || last.is_ni_case_or_copula());
    marked
        && bunsetsu.content(env.tokens).last().is_some_and(|noun| {
            semantic_class::has_text(&noun.surface, SemClass::ReplyMannerNoun)
                || crate::noun_class::token_noun_classes(noun).contains(&NounClass::Manner)
        })
}

fn says_reply_manner(env: &FactEnv<'_>, predicate: usize) -> bool {
    env.kakari
        .dependents(predicate)
        .chain(predicate.checked_sub(1))
        .any(|segment| is_reply_manner(env, segment))
}

pub fn return_verb_passive_stem(
    base: &Stem,
    passive: &Stem,
    input: &ChainInput<'_>,
) -> Option<Stem> {
    if passive.text != format!("{}지", base.a_form()) {
        return None;
    }
    let head = input.head_single_token?;
    let reply = idiom_value(Idiom::ReturnReply, KeyKind::Lemma, head.lemma_base())?;
    let (env, predicate) = input.ctx.prev.lazy.env_and_index()?;
    if previous_segment_is_continuative_verb(&env, predicate) {
        let countered = Stem::regular(reply.pick(true), PredKind::Action).derived_from(base);
        let undergone = Layer::passive(PassiveForm::Eojida, Join::A, "지");
        return Some(Stem::layered_regular(&countered, undergone));
    }
    let returns_a_thing = governs_object_argument(input) || thing_is_subject(input);
    let replies = says_how_the_reply_went(&env, predicate) || says_reply_manner(&env, predicate);
    if returns_a_thing || !replies {
        return None;
    }
    let replied = Stem::regular(reply.korean, PredKind::Action).derived_from(base);
    Some(replied.marked(PredOp::Passive { form: PassiveForm::Bada, lexical: true }))
}

pub fn give_compound_passive_stem(
    base: &Stem,
    passive: &Stem,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Stem> {
    if passive.text != format!("{}지", base.a_form()) {
        return None;
    }
    let lead = base.text.strip_suffix(GIVE_STEM_END).filter(|lead| !lead.is_empty())?;
    let presentable = input
        .tokens
        .get(state.cursor + 1)
        .is_some_and(|next| next.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様"));
    if presentable {
        return Some(base.clone());
    }
    if thing_is_subject(input) {
        let become_stem = format!("{}지", lead.trim_end());
        let thing_passive = Stem::regular(become_stem, PredKind::Action).derived_from(base);
        return Some(thing_passive.marked(PredOp::Passive { form: PassiveForm::Eojida, lexical: true }));
    }
    let progressive = progressive_prefix_len(input.tokens, state.cursor + 1).is_some();
    let received = suppletive_receiving(&base.text, progressive)
        .unwrap_or_else(|| format!("{lead}{RECEIVE_STEM_END}"));
    let received = Stem::regular(received, PredKind::Action).derived_from(base);
    Some(received.marked(PredOp::Passive { form: PassiveForm::Bada, lexical: true }))
}

const PLAIN_DO_STEM: &str = "하";

fn object_marked_in_clause(env: &FactEnv<'_>, predicate: usize) -> bool {
    (0..predicate)
        .rev()
        .take_while(|&segment| env.segments[segment].kind != BunsetsuKind::Symbol)
        .any(|segment| is_marked_nominal(env, segment, "を"))
}

fn becomes_the_state_before(input: &ChainInput<'_>) -> bool {
    let Some((env, predicate)) = input.ctx.prev.lazy.env_and_index() else {
        return false;
    };
    let state_before = predicate.checked_sub(1).is_some_and(|previous| {
        let bunsetsu = &env.segments[previous];
        matches!(bunsetsu.content(env.tokens), [only] if only.is(pos::ADJECTIVAL_NOUN_LIKE))
            && bunsetsu
                .function(env.tokens)
                .last()
                .is_some_and(Token::is_ni_case_or_copula)
    });
    state_before && !governs_object_argument(input) && !object_marked_in_clause(&env, predicate)
}

pub fn object_precedes_result(env: &FactEnv<'_>, predicate: usize) -> bool {
    predicate.checked_sub(2).is_some_and(|object| is_marked_nominal(env, object, "を"))
}

pub fn result_do_passive_stem(
    base: &Stem,
    passive: &Stem,
    input: &ChainInput<'_>,
) -> Option<Stem> {
    if passive.text != format!("{}지", base.a_form()) || base.text != PLAIN_DO_STEM {
        return None;
    }
    if becomes_the_state_before(input) {
        return Some(result_become_stem(base));
    }
    let undergo = Layer::passive_dang();
    Some(Stem::layered_text_regular_over(base, "", PredKind::Action, undergo))
}

pub fn voice_causative_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    result_suru_voice_stem(base, input, ResultSuruVoice::Causative)
        .unwrap_or_else(|| {
            let caused = if asks_leave_to_act(input) {
                Stem::layered_regular(base, Layer::causative())
            } else {
                causative_stem(base, input.is_suru_bunsetsu)
            };
            if spares_the_causing(input.tokens) { spared_causative(base, caused) } else { caused }
        })
}

fn asks_leave_to_act(input: &ChainInput<'_>) -> bool {
    input.is_suru_bunsetsu
        && requests_the_causing(input)
        && asks_to_act_himself(input.content)
        && !makes_an_object_change(input)
        && !makes_another_act(input)
}

fn requests_the_causing(input: &ChainInput<'_>) -> bool {
    let [_, te, after @ ..] = input.tokens else {
        return false;
    };
    te.is_te_de()
        && match after {
            [] => input.closes_or_terminal_punct(),
            [next, ..] => {
                next.is(pos::FINAL_PARTICLE)
                    || next.is_lemma(pos::VERB_NON_INDEPENDENT, "下さる")
                    || next.is_lemma(pos::VERB_NON_INDEPENDENT, "呉れる")
                    || next.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
            }
        }
}

fn asks_to_act_himself(content: &[Token]) -> bool {
    content.split_last().is_some_and(|(_, host)| {
        host.last().is_some_and(|noun| noun.is(pos::NOUN)) && !sahen_host_causes(host)
    })
}

fn makes_an_object_change(input: &ChainInput<'_>) -> bool {
    let [host @ .., _] = input.content else {
        return false;
    };
    governed_arguments(input).wo != ArgumentClass::Absent
        && sahen_host_transitivity(host) == Some(Transitivity::Intransitive)
}

fn makes_another_act(input: &ChainInput<'_>) -> bool {
    let scope = &input.ctx.scope;
    let person_agent = scope.agent_active_node.is_some()
        && scope.agent_active_dative
        && !scope.agent_active_first_person;
    let governed = governed_arguments(input);
    person_agent || (governed.ni == ArgumentClass::Person && !governed.ni_is_speaker)
}

fn spares_the_causing(function: &[Token]) -> bool {
    matches!(
        function,
        [_, nai, te, ..] if nai.is_lemma(pos::AUX_VERB, "ない") && nai.surface.as_ref() == "なく" && te.is_te_de()
    )
}

fn spared_causative(base: &Stem, caused: Stem) -> Stem {
    let periphrastic = caused
        .outer_layer()
        .is_some_and(|layer| layer.op == LayerOp::Causative(CausativeForm::Ge));
    if periphrastic { Stem::layered_regular(base, Layer::causative_spared()) } else { caused }
}

pub fn has_te_receive(tokens: &[Token]) -> bool {
    tokens.windows(2).any(|pair| pair[0].is_te_de() && pair[1].is_receive_benefactive_aux())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ResultSuruVoice {
    Causative,
    CausativePassive,
}

impl ResultSuruVoice {
    pub fn following(input: &ChainInput<'_>, cursor: usize) -> Self {
        if input.tokens.get(cursor + 1).is_some_and(Token::is_passive_aux) {
            Self::CausativePassive
        } else {
            Self::Causative
        }
    }

    pub const fn span(self) -> usize {
        match self {
            Self::Causative => 1,
            Self::CausativePassive => 2,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Causative => "Causative",
            Self::CausativePassive => "CausativePassive",
        }
    }

    pub fn owned_by_collocation(self, input: &ChainInput<'_>) -> bool {
        let voice = match self {
            Self::Causative => CollocationVoice::Causative,
            Self::CausativePassive => CollocationVoice::CausativePassive,
        };
        collocation_voice_phrase(input, voice).is_some()
    }
}

const RESULT_BECOME_STEM: &str = "되";
const RESULT_PREVENT_STEM: &str = "두";
const RESULT_PREVENT_LAYER: &str = "게 두";

fn is_causative_suru_site(
    content_first: Option<&Token>,
    content_second: Option<&Token>,
    function: &[Token],
) -> bool {
    content_second.is_none()
        && content_first.is_some_and(Token::is_suru_verb)
        && function.first().is_some_and(Token::is_causative_aux)
        && !has_te_receive(function)
}

pub fn next_is_causative_result_suru(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    next.kind() == Some(BunsetsuKind::Predicate)
        && is_causative_suru_site(
            next.content_first_token,
            next.content_second_token,
            next.function_tokens,
        )
}

fn is_result_suru_site(input: &ChainInput<'_>) -> bool {
    !input.is_suru_bunsetsu
        && !input.has_honorific_prefix
        && !input.ctx.phrase_stem
        && is_causative_suru_site(input.content.first(), input.content.get(1), input.tokens)
}

fn causative_negated(function: &[Token]) -> bool {
    let after_causative = function.get(1..).unwrap_or_default();
    let after_masu = match after_causative {
        [masu, rest @ ..] if masu.is_masu() => rest,
        other => other,
    };
    starts_with_negation(after_masu)
}

fn result_causation(input: &ChainInput<'_>, voice: ResultSuruVoice) -> Option<ResultCausation> {
    let governed = governed_arguments(input);
    let negated = voice == ResultSuruVoice::Causative && causative_negated(input.tokens);
    let negation = if negated { Polarity::Neg } else { Polarity::Aff };
    let input = ResultCausationRowIn {
        ni: EnumIn::Value(governed.ni),
        wo: EnumIn::Value(governed.wo),
        negation: EnumIn::Value(negation),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(RESULT_CAUSATION_REF, &input)
    else {
        return None;
    };
    Some(row.out())
}

fn result_prevent_stem(base: &Stem) -> Stem {
    let keep = Stem::regular(RESULT_PREVENT_STEM, PredKind::Action).derived_from(base);
    keep.marked(PredOp::CausativeLexical)
}

fn result_become_stem(base: &Stem) -> Stem {
    let become_stem = Stem::regular(RESULT_BECOME_STEM, PredKind::Action).derived_from(base);
    lexical_passive(&LexicalPassive::new(become_stem))
}

fn result_potential_stem(base: &Stem) -> Stem {
    potential_stem(&base.clone().marked(PredOp::CausativeLexical))
}

fn result_suru_passive_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    if governs_object_argument(input) {
        result_potential_stem(base)
    } else {
        result_become_stem(base)
    }
}

pub fn result_suru_voice_stem(
    base: &Stem,
    input: &ChainInput<'_>,
    voice: ResultSuruVoice,
) -> Option<Stem> {
    if !is_result_suru_site(input) || input.ctx.scope.result_before != ResultComplement::Adverbial {
        return None;
    }
    let reading = result_causation(input, voice)?;
    match (voice, reading) {
        (ResultSuruVoice::Causative, ResultCausation::Prevent) => Some(result_prevent_stem(base)),
        (ResultSuruVoice::Causative, ResultCausation::Become | ResultCausation::Act) => {
            Some(base.clone().marked(PredOp::CausativeLexical))
        }
        (ResultSuruVoice::CausativePassive, ResultCausation::Act) => None,
        (ResultSuruVoice::CausativePassive, _) => Some(result_suru_passive_stem(base, input)),
    }
}

pub fn collocation_voice_phrase(input: &ChainInput<'_>, voice: CollocationVoice) -> Option<Stem> {
    input
        .ctx
        .collocation_voice
        .filter(|found| found.voice == voice)
        .and_then(|found| found.stem())
        .or_else(|| input.long_causative.clone().filter(|_| voice == CollocationVoice::Causative))
}

fn result_state_causative_phrase(input: &ChainInput<'_>) -> bool {
    input
        .ctx
        .collocation_voice
        .is_some_and(|found| found.voice == CollocationVoice::Causative && found.result_state)
}

fn prevents_result_row(input: &ChainInput<'_>) -> bool {
    result_state_causative_phrase(input)
        && !input.is_suru_bunsetsu
        && is_causative_suru_site(input.content.first(), input.content.get(1), input.tokens)
        && result_causation(input, ResultSuruVoice::Causative) == Some(ResultCausation::Prevent)
}

fn result_prevent_phrase(phrase: &Stem) -> Stem {
    let layer = Layer::new(
        LayerOp::Causative(CausativeForm::Ge),
        Join::Go,
        RESULT_PREVENT_LAYER,
        PredKind::Action,
    );
    let result = match phrase_causation(phrase) {
        PhraseCausation::None => phrase.clone(),
        PhraseCausation::Sikida { head } => {
            Stem::regular(format!("{head}{RESULT_BECOME_STEM}"), phrase.kind).derived_from(phrase)
        }
        PhraseCausation::GeMake { head } => Stem::regular(head, phrase.kind).derived_from(phrase),
    };
    Stem::layered_regular(&result, layer)
}

pub fn causative_lexical_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    if result_state_causative_phrase(input)
        && result_causation(input, ResultSuruVoice::Causative) == Some(ResultCausation::Act)
    {
        if phrase_causation(base) != PhraseCausation::None {
            return base.clone().marked(PredOp::CausativeLexical);
        }
        return voice_causative_stem(base, input);
    }
    collocation_voice_phrase(input, CollocationVoice::Causative).map_or_else(
        || base.clone(),
        |phrase| {
            if prevents_result_row(input) {
                result_prevent_phrase(&phrase)
            } else {
                phrase.marked(PredOp::CausativeLexical)
            }
        },
    )
}

pub fn causative_passive_lexical_stem(base: &Stem, input: &ChainInput<'_>) -> Stem {
    collocation_voice_phrase(input, CollocationVoice::CausativePassive)
        .map_or_else(|| base.clone(), |phrase| lexical_passive(&LexicalPassive::new(phrase)))
}

pub fn compelled_stem(base: &Stem, input: &ChainInput<'_>, state: &ChainState) -> Stem {
    let verb_lemma = input.content.last().map_or("", |token| token.lemma.as_ref());
    let after_passive = input.tokens.get(state.cursor + 2..).unwrap_or_default();
    let sahen_verb = input.content.last().is_some_and(|token| token.conjugation_type.is(ctype::SA_IRREGULAR));
    let object_before = input
        .prev_last()
        .is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "を"));
    let obligation_tail = (!input.is_suru_bunsetsu && (!sahen_verb || object_before)).then_some(after_passive);
    compelled_become_stem(base, input.ctx, verb_lemma, CompelledForm::Long, obligation_tail)
}

fn match_itte_kuru_after_ni(tokens: &[Token], ni_iku_len: usize) -> Option<usize> {
    let iku = tokens.get(ni_iku_len.checked_sub(1)?)?;
    let te = tokens.get(ni_iku_len)?;
    let kuru = tokens.get(ni_iku_len + 1)?;
    (iku.lemma.as_ref() == "行く" && te.is_te_de() && kuru.is_lemma(pos::VERB_NON_INDEPENDENT, "来る"))
        .then_some(ni_iku_len + 2)
}

fn go_to_do_stem(stem: &Stem, move_stem: &Stem) -> Stem {
    let suffix = format!("러 {}", move_stem.text);
    let mut layer = Layer::phrase_owned(Join::Eu, suffix, PredKind::Action);
    if move_stem.outer_is_honorific_come() {
        layer = layer.with_pred(PredOp::HonorificCome);
    }
    Stem::layered(stem, layer)
}

pub fn volitional_go_to_do_chain(
    stem: &Stem,
    input: &ChainInput<'_>,
    chain_trace: Option<&mut Vec<String>>,
    reads: &mut Vec<(usize, ReadRole)>,
    argument_shift: &mut ArgumentShift,
) ->Option<(Stem, Inflection)> {
    let len = match_ni_iku_kuru(input.tokens)?;
    let move_verb = input.tokens.get(len.checked_sub(1)?)?;
    if !move_verb.is(pos::VERB) || !move_verb.form.is(JaForm::Volitional) {
        return None;
    }
    let move_stem = input.move_verb_stem.as_ref()?;
    let mut content = input.content.to_vec();
    content.push(move_verb.clone());
    let rest_input = ChainInput {
        tokens: &input.tokens[len..],
        content: &content,
        honored_verb: None,
        head_single_token: None,
        function_start: input.function_start + len,
        perfect_negation_at: None,
        ..input.clone()
    };
    let mut chain_trace = chain_trace;
    if let Some(trace) = chain_trace.as_deref_mut() {
        ChainTrace(Some(trace)).note(input.tokens, 0, len, "GoToDo");
    }
    let going = go_to_do_stem(stem, move_stem);
    parse_function_chain_reading(&going, &rest_input, chain_trace, reads, argument_shift)
}

enum ActiveAuxTail {
    Benefactive,
    Completive,
}

pub fn sahen_passive_form(
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    content: &[Token],
    is_suru_bunsetsu: bool,
) -> Option<SahenPassive> {
    let row = if is_suru_bunsetsu {
        let (suru, host) = content.split_last()?;
        if !suru.is_suru_verb() {
            return None;
        }
        sahen_host_passive_form(host)
    } else {
        ctx.suru_passive?.host_form
    };
    row.filter(|row| row.form != SahenPassiveForm::Active || ctx.scope.agent_active_node.is_some())
}

pub fn agent_active_stem(input: &ChainInput<'_>, state: &ChainState, passive: &Stem, op: &str) -> Option<Stem> {
    let lemma = input.content.last()?.lemma.as_ref();
    let agentless = input.ctx.scope.agent_active_node.is_none();
    let keeps_object = clause_writes_object(input.ctx)
        && semantic_class::has(lemma, SemClass::ObjectKeepingAdversityVerb);
    if agentless && !keeps_object && !semantic_class::has(lemma, SemClass::AgentlessAdversityVerb) {
        return None;
    }
    if is_compound_passive(&state.stem.text) || agent_active_form_blocked(input, state, op) {
        return None;
    }
    let object_free = !governs_object_argument(input);
    if scene_keeps_passive(input, state, lemma, object_free) {
        return None;
    }
    let host_form = sahen_passive_form(input.ctx, input.content, input.content_ends_in_suru);
    let sahen_active = host_form.is_some_and(|row| row.form == SahenPassiveForm::Active);
    if lemma_keeps_passive(lemma, sahen_active)
        || !passive_can_turn_active(input, state, passive, lemma, sahen_active)
    {
        return None;
    }
    Some(active_voice_stem(&state.stem, lemma, object_free))
}

fn agent_active_form_blocked(input: &ChainInput<'_>, state: &ChainState, op: &str) -> bool {
    let patient_limited_by_mitai = input.tokens[state.cursor..].windows(2).any(|pair| {
        pair[0].is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && pair[1].is_mitai_stem()
    });
    patient_limited_by_mitai
        || input.tokens[state.cursor..].iter().any(is_easy_hard_suffix)
        || !matches!(
            op,
            "Passive" | "PassiveBeforeAuxiliary" | "PassiveAdnominalPast" | "PassiveBeforeNagara" | PASSIVE_AGENT_NI | "PassiveByClause"
        )
        || input.tokens.get(state.cursor + 1).is_some_and(|next| next.is_lemma(pos::AUX_VERB, "たい"))
        || input.has_honorific_prefix
        || input.head_is_potential_like
}

fn is_active_recipient_verb(
    input: &ChainInput<'_>,
    state: &ChainState,
    lemma: &str,
    object_free: bool,
) -> bool {
    let adnominal_past = input.ctx.next.head_is_nominal
        && input.tokens.get(state.cursor + 1).is_some_and(Token::is_ta_aux);
    semantic_class::has(lemma, SemClass::ActiveRecipientVerb)
        || (adnominal_past
            && object_free
            && semantic_class::has(lemma, SemClass::ActiveRecipientObjectlessVerb))
        || (lemma == "為る"
            && input
                .content
                .iter()
                .rev()
                .nth(1)
                .is_some_and(|noun| {
                    semantic_class::has_sym(noun.surface.sym(), SemClass::ActiveRecipientNoun)
                }))
}

fn scene_keeps_passive(
    input: &ChainInput<'_>,
    state: &ChainState,
    lemma: &str,
    object_free: bool,
) -> bool {
    let recipient_verb = is_active_recipient_verb(input, state, lemma, object_free);
    (recipient_verb && input.ctx.scope.agent_active_dative)
        || (input.ctx.scope.agent_active_first_person
            && semantic_class::has(lemma, SemClass::AgentActiveFirstPersonVerb))
        || (!input.ctx.scope.agent_active_dative
            && semantic_class::has(lemma, SemClass::MovementFromVerb))
}

fn lemma_keeps_passive(lemma: &str, sahen_active: bool) -> bool {
    (lemma == "為る" && !sahen_active)
        || semantic_class::has(lemma, SemClass::AlreadyPassiveVocabVerb)
        || semantic_class::has(lemma, SemClass::VictimPassive)
}

fn passive_can_turn_active(
    input: &ChainInput<'_>,
    state: &ChainState,
    passive: &Stem,
    lemma: &str,
    sahen_active: bool,
) -> bool {
    let lexical = input.passive_lexical_stem.as_ref();
    let mechanical_lexical = input.ctx.suru_passive.is_none()
        && lexical.is_some_and(LexicalPassive::is_mechanical);
    let plain_passive = lexical.is_none()
        && (input.sino_verbal_passive_stem.is_some()
            || input.is_suru_bunsetsu
            || passive.text == format!("{}지", state.stem.a_form())
            || (passive.text == state.stem.text && !reads_as_passive(&state.stem.text))
            || is_affix_passive(&state.stem, passive));
    let lexical_exception = lexical.is_some() && semantic_class::has(lemma, SemClass::ActiveLexicalPassiveVerb);
    let unmerged_sahen_active = sahen_active && !input.is_suru_bunsetsu;
    let incoming = lexical.is_some_and(|passive| passive.arrives_from(&state.stem));
    plain_passive || mechanical_lexical || lexical_exception || unmerged_sahen_active || incoming
}

fn active_aux_tail(lemma: &str, object_free: bool) -> Option<ActiveAuxTail> {
    if semantic_class::has(lemma, SemClass::ActiveBenefactiveVerb) {
        Some(ActiveAuxTail::Benefactive)
    } else if semantic_class::has(lemma, SemClass::ActiveAdversityVerb) && (object_free || lemma == "越す") {
        Some(ActiveAuxTail::Completive)
    } else {
        None
    }
}

fn active_voice_stem(stem: &Stem, lemma: &str, object_free: bool) -> Stem {
    match active_aux_tail(lemma, object_free) {
        Some(ActiveAuxTail::Benefactive) => {
            let given = benefactive_layer(benefactive::named::GIVE_TE);
            Stem::layered_regular(stem, given)
        }
        Some(ActiveAuxTail::Completive) => {
            Stem::layered_regular(stem, Layer::te_aux(TeAuxKind::Completive))
        }
        None => stem.clone(),
    }
}

const COMPELLED_ADVERB: &str = "억지로 ";

fn has_causative_spelling(lemma: &str) -> bool {
    crate::symbol_table::sense_tag_base(lemma).unwrap_or(lemma).ends_with("せる")
}

pub fn compelled_become_stem(
    stem: &Stem,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    verb_lemma: &str,
    form: CompelledForm,
    obligation_tail: Option<&[Token]>,
) -> Stem {
    use crate::semantic_class::{SemClass, has};
    if has(verb_lemma, SemClass::CompulsionHeardVerb) && obligation_tail.is_some_and(denies_hearing) {
        return stem.clone().negated_by(Negator::Mot);
    }
    let neutral = has(verb_lemma, SemClass::CompulsionNeutralVerb);
    let uncompelled = neutral || has(verb_lemma, SemClass::Nonvolitional) || has_causative_spelling(verb_lemma);
    if !uncompelled && obligation_tail.is_some_and(|tail| compelled_obligation_applies(ctx, form, tail)) {
        return Stem::layered(stem, necessity_layer(necessity::named::MUST_PLAIN, NecessityForm::Nakya));
    }
    let mut passive = Stem::layered_regular(stem, Layer::passive(PassiveForm::GeDoe, Join::Go, "게 되"));
    let adverbless = neutral || has(verb_lemma, SemClass::CompulsionAdverblessVerb);
    if ctx.scope.agent_ni_before && !ctx.prev.forced_manner_before() && !adverbless {
        passive.text.insert_str(0, COMPELLED_ADVERB);
    }
    passive
}

fn denies_hearing(after_passive: &[Token]) -> bool {
    let aspect_free = match after_passive {
        [te, iru, rest @ ..] if te.is(pos::CONJUNCTIVE_PARTICLE) && iru.is(pos::VERB) => rest,
        [teru, rest @ ..] if teru.is_lemma(pos::AUX_VERB, "てる") => rest,
        rest => rest,
    };
    let polite = usize::from(aspect_free.first().is_some_and(Token::is_masu));
    let [negation, rest @ ..] = aspect_free.get(polite..).unwrap_or_default() else {
        return false;
    };
    let denies = negation.is_lemma(pos::AUX_VERB, "ず")
        || negation.is_lemma(pos::AUX_VERB, "ぬ")
        || (negation.is_lemma(pos::AUX_VERB, "ない")
            && matches!(negation.surface.as_ref(), "ない" | "なかっ" | "なく"));
    denies && rest.first().is_none_or(|next| next.surface.as_ref() != "と")
}

fn needs_final_clause(ending: CompelledEnding) -> bool {
    matches!(ending, CompelledEnding::Close | CompelledEnding::FinalParticle)
}

fn compelled_tail_shape(after_passive: &[Token]) -> Option<(CompelledTense, CompelledEnding)> {
    let polite = usize::from(after_passive.first().is_some_and(|token| token.is_masu()));
    let rest = after_passive.get(polite..).unwrap_or_default();
    let (ta, after_ta) = match rest {
        [] => return Some((CompelledTense::Nonpast, CompelledEnding::Close)),
        [ta, after_ta @ ..] if ta.is_ta_aux() => (ta, after_ta),
        _ => return None,
    };
    let ending = match after_ta {
        [] if ta.form.is(JaForm::Terminal) => CompelledEnding::Close,
        [] if ta.form.is(JaForm::Adnominal) => CompelledEnding::Adnominal,
        [particle] if ta.form.is(JaForm::Terminal) && particle.is(pos::CONJUNCTIVE_PARTICLE) => {
            CompelledEnding::Conjunctive
        }
        particles
            if ta.form.is(JaForm::Terminal) && particles.iter().all(|token| token.is(pos::FINAL_PARTICLE)) =>
        {
            CompelledEnding::FinalParticle
        }
        _ => return None,
    };
    Some((CompelledTense::Past, ending))
}

fn closes_with_final_denied_past(
    after_passive: &[Token],
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> bool {
    let Some(last) = after_passive.iter().rposition(|token| !token.is(pos::FINAL_PARTICLE)) else {
        return false;
    };
    let past = &after_passive[last];
    starts_with_negation(after_passive)
        && past.is_ta_aux()
        && past.form.is(JaForm::Terminal)
        && after_passive[..last].iter().all(|token| token.is(pos::AUX_VERB))
        && ctx.next.is_final()
}

fn compelled_obligation_applies(
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    form: CompelledForm,
    after_passive: &[Token],
) -> bool {
    let Some((tense, ending)) = compelled_tail_shape(after_passive) else {
        return false;
    };
    let input = CompelledObligationTailRowIn {
        form: EnumIn::Value(form),
        tense: EnumIn::Value(tense),
        ending: EnumIn::Value(ending),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(COMPELLED_OBLIGATION_TAIL_REF, &input)
    else {
        return false;
    };
    matches!(row.out(), Truth::Holds)
        && (!needs_final_clause(ending) || ctx.next.is_final())
        && !ctx.scope.passive_agent_before()
        && !ctx.prev.forced_manner_before()
}

fn closes_with_final_past(after_passive: &[Token], ctx: &crate::transfer::grammar::NeighborContext<'_>) -> bool {
    compelled_tail_shape(after_passive) == Some((CompelledTense::Past, CompelledEnding::Close))
        && ctx.next.is_final()
}

pub fn causative_passive_agent_stem(input: &ChainInput<'_>, state: &ChainState) -> Option<Stem> {
    let after_passive = input.tokens.get(state.cursor + 2..)?;
    let verb = input.content.last()?;
    let bare_sahen = verb.conjugation_type.is(ctype::SA_IRREGULAR) && !input.is_suru_bunsetsu;
    person_agent_causative_stem(
        &state.stem,
        input.ctx,
        verb.lemma.as_ref(),
        verb.lemma_base(),
        bare_sahen,
        input.is_suru_bunsetsu,
        after_passive,
    )
}

pub fn causative_passive_able(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let (Some(verb), Some(after_passive)) =
        (input.content.last(), input.tokens.get(state.cursor + 2..))
    else {
        return false;
    };
    let takes_causee = crate::verb_transitivity::transitivity_of_verb(verb.lemma_base())
        != Some(Transitivity::Transitive);
    let does_own_task = input.content.len() == 1 && verb.is_suru_verb();
    takes_causee
        && !does_own_task
        && !input.ctx.scope.passive_agent_before()
        && input.ctx.scope.agent_active_node.is_none()
        && reads_as_able(after_passive)
        && governed_or_adjacent_object(input).is_some_and(argument_is_person)
}

fn governed_or_adjacent_object<'a>(input: &ChainInput<'a>) -> Option<&'a [Token]> {
    governed_object_content(input).or_else(|| {
        let (env, index) = input.ctx.prev.lazy.env_and_index()?;
        let before = index.checked_sub(1)?;
        is_marked_nominal(&env, before, "を").then(|| env.segments[before].content(env.tokens))
    })
}

fn reads_as_able(after_passive: &[Token]) -> bool {
    if starts_with_negation(after_passive) {
        return true;
    }
    let Some(ta) = after_passive.iter().position(Token::is_ta_aux) else {
        return true;
    };
    after_passive.get(ta + 1).is_some_and(|next| {
        next.is_ka_particle() || (next.is_da_aux() && next.form.is(JaForm::Conditional))
    })
}

pub fn person_agent_causative_stem(
    stem: &Stem,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    verb_lemma: &str,
    base_lemma: &str,
    bare_sahen: bool,
    is_suru_bunsetsu: bool,
    after_passive: &[Token],
) -> Option<Stem> {
    use crate::semantic_class::{SemClass, has};
    let person_dative_agent = ctx.scope.agent_active_node.is_some()
        && ctx.scope.agent_active_dative
        && !ctx.scope.agent_active_first_person;
    if !person_dative_agent {
        return None;
    }
    let denied = crate::verb_transitivity::is_intransitive_verb(base_lemma)
        && closes_with_final_denied_past(after_passive, ctx);
    if !denied && !closes_with_final_past(after_passive, ctx) {
        return None;
    }
    let uncompelled = has(verb_lemma, SemClass::CompulsionNeutralVerb)
        || has(verb_lemma, SemClass::Nonvolitional)
        || has_causative_spelling(verb_lemma)
        || bare_sahen;
    if uncompelled {
        return None;
    }
    let mut caused = causative_stem(stem, is_suru_bunsetsu);
    if denied {
        caused = spared_causative(stem, caused);
    }
    let adverbless = denied || has(verb_lemma, SemClass::CompulsionAdverblessVerb);
    if !ctx.prev.forced_manner_before() && !adverbless {
        caused.text.insert_str(0, COMPELLED_ADVERB);
    }
    Some(caused)
}

pub fn causative_stem(stem: &Stem, is_suru_bunsetsu: bool) -> Stem {
    let sahen_noun = if is_suru_bunsetsu {
        sahen_root(stem).filter(|noun| !noun.ends_with(char::is_whitespace))
    } else {
        hada_passive_noun(stem)
    };
    if let Some(noun) = sahen_noun {
        sikida_stem(stem, noun)
    } else {
        Stem::layered_regular(stem, Layer::causative())
    }
}

fn sikida_stem(stem: &Stem, noun: &str) -> Stem {
    let layer = Layer::new(
        LayerOp::Causative(CausativeForm::Sikida),
        Join::Text,
        "시키",
        PredKind::Action,
    );
    Stem::layered_text_over(stem, noun, PredKind::Action, layer)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PhraseCausation<'a> {
    None,
    Sikida { head: &'a str },
    GeMake { head: &'a str },
}

fn phrase_causation(phrase: &Stem) -> PhraseCausation<'_> {
    let text = phrase.text.as_str();
    let last_word = text.rsplit(char::is_whitespace).next().unwrap_or_default();
    let is_sikida = last_word
        .strip_suffix("시키")
        .is_some_and(|noun| !noun.is_empty() && hada_verb::is_hada_verb(noun));
    if let Some(head) = text.strip_suffix("시키").filter(|_| is_sikida) {
        return PhraseCausation::Sikida { head };
    }
    let ge_head = text
        .strip_suffix("게 만들")
        .or_else(|| text.strip_suffix("게 하"));
    match ge_head {
        Some(head) => PhraseCausation::GeMake { head },
        None => PhraseCausation::None,
    }
}

fn hada_passive_noun(stem: &Stem) -> Option<&str> {
    if stem.layer_data().is_some() {
        return None;
    }
    let noun = stem.text.strip_suffix('되')?;
    let is_noun = !noun.is_empty() && !noun.contains(char::is_whitespace);
    (is_noun && hada_verb::is_hada_verb(noun)).then_some(noun)
}

fn rareru_pins_potential(lemma: &str) -> bool {
    crate::semantic_class::has(lemma, crate::semantic_class::SemClass::RareruPotentialVerb)
}

fn rareru_passive_tail_allowed(input: &ChainInput<'_>, state: &ChainState) -> bool {
    use crate::transfer::rewrite_table::CommonList;
    let rest = input.tokens.get(state.cursor + 1..).unwrap_or_default();
    let polite = usize::from(rest.first().is_some_and(|token| token.is_masu()));
    match rest.get(polite) {
        None => true,
        Some(next) if next.form.is(JaForm::Conditional) => false,
        Some(next) if next.is_te_de() || next.is_ta_aux() => true,
        Some(next) if next.surface.as_ref() == "と" => input.ctx.next.say_verb_ahead(),
        Some(next) => {
            CommonList::ConnectiveParticles.contains_exact(&next.surface)
                || CommonList::RareruPassiveExtentTails.contains_exact(&next.surface)
                || tensed_noun_head_tail(next) == Some(TailNeed::Open)
        }
    }
}

fn rareru_after_quote_marker(input: &ChainInput<'_>) -> bool {
    input.prev_last().is_some_and(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::VoiceQuoteMarkerSurface)
    })
}

fn rareru_is_capable_verb(lemma: &str) -> bool {
    rareru_pins_potential(lemma) || crate::semantic_class::has(lemma, crate::semantic_class::SemClass::RareruAbilityVerb)
}

pub fn rareru_object_potential(input: &ChainInput<'_>) -> bool {
    input.ctx.before.object()
        && input.content.last().is_some_and(|verb| {
            crate::semantic_class::has_sym(verb.lemma.sym(), crate::semantic_class::SemClass::RareruObjectPotentialVerb)
        })
}

pub fn rareru_object_without_receive_reading(input: &ChainInput<'_>, state: &ChainState) -> bool {
    governs_object_argument(input)
        && !has_object_taking_passive_verb(input)
        && receive_converse(&state.stem).is_none()
}

fn rareru_head_noun_is(input: &ChainInput<'_>, state: &ChainState, class: crate::semantic_class::SemClass) -> bool {
    input.tokens.get(state.cursor + 1).is_none()
        && input
            .next_first()
            .is_some_and(|noun| crate::semantic_class::has_sym(noun.surface.sym(), class))
}

fn rareru_ability_head(input: &ChainInput<'_>, state: &ChainState, lemma: &str) -> bool {
    rareru_is_capable_verb(lemma)
        && rareru_head_noun_is(input, state, crate::semantic_class::SemClass::RareruAbilityHeadNoun)
}

fn rareru_potential_context(input: &ChainInput<'_>, state: &ChainState, lemma: &str) -> bool {
    let cues = &input.ctx.before;
    let speaker = rareru_is_capable_verb(lemma) && input.ctx.before.speaker_cue();
    let person_head = rareru_head_noun_is(input, state, crate::semantic_class::SemClass::RareruPotentialHeadNoun);
    speaker || person_head || cues.colloquial_quote_near() || cues.potential_frame_sentence()
}

pub fn rareru_is_literary_passive(input: &ChainInput<'_>, state: &ChainState) -> bool {
    use crate::semantic_class::{SemClass, has};
    let cues = &input.ctx.before;
    let Some(head) = input.content.last() else {
        return false;
    };
    let lemma = head.lemma.as_ref();
    let negated = input.tokens.get(state.cursor + 1).is_some_and(is_negative_aux);
    let modifies_person = input.tokens.get(state.cursor + 1).is_none()
        && input.next_first().is_some_and(|noun| has(noun.surface.as_ref(), SemClass::Person));
    if negated || modifies_person || cues.object() || cues.achievement() || !rareru_passive_tail_allowed(input, state) {
        return false;
    }
    let after_quote_marker = rareru_after_quote_marker(input);
    let potential_context = rareru_potential_context(input, state, lemma);
    if rareru_ability_head(input, state, lemma) || (potential_context && !after_quote_marker) {
        return false;
    }
    let evaluative = after_quote_marker && has(lemma, SemClass::RareruEvaluativeVerb);
    let thing_passive = has(lemma, SemClass::RareruThingPassiveVerb)
        || !(rareru_pins_potential(lemma) || has(lemma, SemClass::RareruAbilityVerb));
    evaluative
        || has(lemma, SemClass::RareruPassiveLeaningVerb)
        || (cues.thing_marked_sentence() && thing_passive)
}

pub fn starts_concessive_te(tokens: &[Token], cursor: usize) -> bool {
    let Some(first) = tokens.get(cursor) else {
        return false;
    };
    semantic_class::has_sym(first.surface.sym(), SemClass::VoiceConcessiveTeSurface)
        || (first.is_te_de() && tokens.get(cursor + 1).is_some_and(|next| next.surface.as_ref() == "も"))
}

pub fn is_negative_aux(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        && (semantic_class::has_exact_lemma(token, SemClass::NaiNuZuLemma)
            || (token.lemma.as_ref() == "ます" && token.surface.as_ref() == "ませ"))
}

fn limits_what_is_possible(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let place_or_thing = match segment.function(tokens) {
        [shika] => shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか"),
        [de, shika] => {
            de.is_surface(pos::CASE_PARTICLE, "で") && shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか")
        }
        _ => false,
    };
    place_or_thing && !argument_is_person(segment.content(tokens))
}

pub(crate) fn negated_ability_is_marked(
    tokens: &[Token],
    segments: &[Bunsetsu],
    predicate: usize,
) -> bool {
    segments[..predicate]
        .iter()
        .rev()
        .take_while(|segment| matches!(segment.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial))
        .any(|segment| {
            limits_what_is_possible(tokens, segment)
                || segment.content(tokens).last().is_some_and(|word| {
                    semantic_class::has_sym(word.lemma.sym(), SemClass::AbilityDenialAdverb)
                })
        })
}

fn ability_denied(input: &ChainInput<'_>, state: &ChainState) -> bool {
    input.tokens.get(state.cursor + 1).is_some_and(is_negative_aux)
        && input.ctx.prev.lazy.env_and_index().is_some_and(|(env, index)| {
            negated_ability_is_marked(env.tokens, env.segments, index)
        })
}

pub fn rareru_negated_potential(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let Some(after) = input.tokens.get(state.cursor + 1) else {
        return false;
    };
    let negated = is_negative_aux(after);
    let head = input.content.last();
    let cues = &input.ctx.before;
    let blamed = cues.blame_object() && head.is_some_and(|verb| verb.lemma.as_ref() == "責める");
    let kakeru_meiwaku = cues.meiwaku_before()
        && head.is_some_and(|verb| verb.is_lemma(pos::VERB, "掛ける"))
        && (negated || !(after.is_te_de() || after.is_ta_aux()));
    let movement_negated = negated && head.is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::MovementFromVerb));
    let object_negated = negated && cues.object() && !blamed && !cues.who();
    let recipient_negated = negated
        && head.is_some_and(|verb| {
            semantic_class::has_sym(verb.lemma.sym(), SemClass::RareruNegatedRecipientVerb)
        });
    movement_negated
        || object_negated
        || kakeru_meiwaku
        || recipient_negated
        || ability_denied(input, state)
}

fn prohibits_with_yo(particle: &Token, next: Option<&Token>) -> bool {
    particle.is_lemma(pos::FINAL_PARTICLE, "な")
        && next.is_some_and(|token| token.is_surface(pos::FINAL_PARTICLE, "よ"))
}

pub fn rareru_is_passive_by_clause(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let cues = &input.ctx.before;
    let Some(after) = input.tokens.get(state.cursor + 1) else {
        return cues.object() && object_undergoes_deed(input, state);
    };
    if prohibits_with_yo(after, input.tokens.get(state.cursor + 2)) {
        return true;
    }
    let voice = &input.tokens[state.cursor];
    if input.content.last().is_some_and(|main| is_v2_after_voice(main, voice, after)) {
        return !cues.object() || !rareru_object_within_ability(input);
    }
    let negated = is_negative_aux(after);
    let blamed = cues.blame_object() && input.content.last().is_some_and(|verb| verb.lemma.as_ref() == "責める");
    if negated || cues.achievement() {
        return false;
    }
    if cues.object() && !blamed {
        return object_undergoes_deed(input, state);
    }
    let wish = after.surface.as_ref() == "たら"
        && (input.tokens.get(state.cursor + 2).is_some_and(|tail| {
            tail.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(tail.surface.sym(), SemClass::NaVariantSurface)
        }) || next_is_good_wish(input));
    let head = input.content.last();
    let avoid_by_agent = cues.agent_near() && head.is_some_and(|verb| verb.lemma.as_ref() == "避ける");
    let keeps_potential = head.is_some_and(|verb| rareru_pins_potential(verb.lemma.as_ref()));
    if wish || (!avoid_by_agent && keeps_potential) {
        return false;
    }
    let is_miru = head.is_some_and(|verb| verb.lemma.as_ref() == "見る");
    if is_miru && (cues.thing_marked() || cues.person_de()) {
        return false;
    }
    let bare_object_seen_past = is_miru && cues.view_object() && after.surface.as_ref() == "た" && !cues.agent_near() && !cues.who();
    if bare_object_seen_past {
        return false;
    }
    if is_ta_or_tara_lemma(after)
        && (cues.after_ba()
            || (cues.thing_marked()
                && !cues.thing_ga_mo()
                && head.is_some_and(|verb| {
                    semantic_class::has_exact_lemma(verb, SemClass::VoiceTsukeruVerb)
                }))
            || (cues.hito_topic() && head.is_some_and(|verb| verb.is_lemma(pos::VERB, "助ける"))))
    {
        return false;
    }
    if head.is_some_and(|verb| semantic_class::has_exact_lemma(verb, SemClass::VoiceEatDrinkVerb))
        && cues.thing_ga_mo()
    {
        return false;
    }
    is_ta_or_tara_lemma(after)
        || semantic_class::has_sym(after.surface.sym(), SemClass::TatteSurface)
        || starts_concessive_te(input.tokens, state.cursor + 1)
}

fn governed_object_content<'a>(input: &ChainInput<'a>) -> Option<&'a [Token]> {
    governed_object(input.ctx).map(|(env, _, object)| env.segments[object].content(env.tokens))
}

fn object_noun_in(input: &ChainInput<'_>, class: SemClass) -> bool {
    governed_object_content(input)
        .and_then(<[Token]>::last)
        .is_some_and(|noun| semantic_class::has_exact_lemma(noun, class))
}

fn verb_gains_object(input: &ChainInput<'_>) -> bool {
    let Some(verb) = input.content.last() else {
        return false;
    };
    let lemma = verb.lemma.as_ref();
    let gains = (rareru_pins_potential(lemma) && !semantic_class::has(lemma, SemClass::RareruHarmedObjectVerb))
        || semantic_class::has_sym(verb.lemma.sym(), SemClass::RareruObjectPotentialVerb)
        || semantic_class::has(lemma, SemClass::RareruObjectGainVerb);
    gains
        || (verb.lemma_base() == "見る" && object_noun_in(input, SemClass::RareruSceneryNoun))
        || (verb.lemma_base() == "付ける" && object_noun_in(input, SemClass::RareruSettledMatterNoun))
        || (semantic_class::has(lemma, SemClass::RareruPersonTargetVerb)
            && governed_object_content(input).is_some_and(crate::transfer::context::is_person_object))
}

fn next_is_trouble(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| semantic_class::has_exact_lemma(next, SemClass::RareruTroubleEvaluation))
}

pub fn rareru_object_within_ability(input: &ChainInput<'_>) -> bool {
    if !input.ctx.before.object() || input.content.is_empty() || next_is_trouble(input) {
        return false;
    }
    verb_gains_object(input)
        || input.ctx.before.achievement()
        || next_is_good_wish(input)
        || next_is_glad(input)
}

fn told_as_done(rest: &[Token]) -> bool {
    match rest {
        [te, after @ ..] if te.is_te_de() => {
            !after.first().is_some_and(|token| token.is(pos::VERB_NON_INDEPENDENT))
        }
        [ta, ..] => ta.is_ta_aux() && !ta.form.is(JaForm::Conditional),
        [] => false,
    }
}

fn head_keeps_ability(head: &Token) -> bool {
    let surface = head.surface.sym();
    !head.is(pos::NOUN)
        || semantic_class::has_sym(surface, SemClass::RareruPotentialHeadNoun)
        || semantic_class::has_sym(surface, SemClass::RareruAbilityHeadNoun)
        || crate::transfer::context::is_person_object(std::slice::from_ref(head))
}

fn past_modifies_thing(input: &ChainInput<'_>, rest: &[Token]) -> bool {
    matches!(rest, [ta] if ta.is_ta_aux())
        && input.adnominal_head_first().is_some_and(|head| !head_keeps_ability(head))
}

pub fn quitting_open_to_anyone(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let quits = input.content.last().is_some_and(is_quit_verb);
    let unfinished = matches!(
        input.tokens.get(state.cursor..),
        Some([rareru] | [rareru, _, _]) if rareru.is_lemma(pos::AUX_VERB, "られる")
    ) && (state.cursor + 1 == input.tokens.len() || rareru_tail_is_resemblance(input, state));
    quits
        && unfinished
        && input.adnominal_head_first().is_some()
        && input.ctx.scope.agent_active_node.is_none()
        && !input.ctx.scope.passive_agent_before()
}

pub fn object_gain_reads_as_ability(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let rareru = input.tokens.get(state.cursor).is_some_and(|voice| voice.is_lemma(pos::AUX_VERB, "られる"));
    let handed_over = input.content.last().is_some_and(|verb| {
        semantic_class::has_sym(verb.lemma.sym(), SemClass::RareruObjectPotentialVerb)
    });
    let rest = input.tokens.get(state.cursor + 1..).unwrap_or_default();
    rareru
        && input.ctx.before.object()
        && !input.ctx.scope.passive_agent_before()
        && told_as_done(rest)
        && !past_modifies_thing(input, rest)
        && !handed_over
        && !next_is_trouble(input)
        && verb_gains_object(input)
        && receive_converse(&state.stem).is_none()
}

fn object_undergoes_deed(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let tail = &input.tokens[state.cursor + 1..];
    let after_masu = tail.iter().find(|token| !token.is_lemma(pos::AUX_VERB, "ます"));
    let links_clause = tail.is_empty() && input.tokens[state.cursor].form.is(JaForm::Continuative);
    let settled = links_clause || after_masu.is_some_and(|token| token.is_ta_aux() || token.is_te_de());
    fears_deed(tail) || ((settled || supposes_deed(input, tail)) && !rareru_object_within_ability(input))
}

fn fears_deed(tail: &[Token]) -> bool {
    let after_demo = match tail {
        [demo, rest @ ..] if demo.is_surface(pos::ADVERBIAL_PARTICLE, "でも") => rest,
        [de, mo, rest @ ..]
            if de.surface.as_ref() == "で" && mo.is_surface(pos::BINDING_PARTICLE, "も") => rest,
        _ => return false,
    };
    matches!(after_demo, [suru, tara, ..] if suru.is_suru_verb() && is_ta_or_tara_lemma(tara))
}

fn supposes_deed(input: &ChainInput<'_>, tail: &[Token]) -> bool {
    let after_masu = tail.iter().position(|token| !token.is_masu()).map(|at| &tail[at..]);
    let Some([tara, wish @ ..]) = after_masu else {
        return false;
    };
    tara.is_lemma(pos::AUX_VERB, "たら")
        && wish.iter().all(|token| token.pos.starts_with("補助記号"))
        && !next_is_wondering_degree(input)
        && !input.content.last().is_some_and(|verb| {
            semantic_class::has(verb.lemma.as_ref(), SemClass::RareruSupposedFeatVerb)
        })
        && input.next_first().is_some()
}

fn next_is_wondering_degree(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| semantic_class::has_exact_lemma(next, SemClass::RareruWonderingDegree))
}

fn next_is_glad(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| semantic_class::has_exact_lemma(next, SemClass::RareruGladEvaluation))
}

fn next_is_good_wish(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|next| {
        (next.is(pos::ADJECTIVE)
            && semantic_class::has_exact_lemma(next, SemClass::VoiceGoodAdjectiveLemma))
            || semantic_class::has_sym(next.lemma.sym(), SemClass::GoodWishLemma)
    })
}

fn rareru_tail_is_conditional(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let Some(after) = input.tokens.get(state.cursor + 1) else {
        return false;
    };
    let quote = &input.ctx.next.quote;
    let wish = next_is_good_wish(input);
    if wish {
        return false;
    }
    after.surface.as_ref() == "たら"
        || (after.surface.as_ref() == "と"
            && after.is(pos::PARTICLE)
            && !(input.ctx.next.say_verb_ahead() || quote.wonder_follow() || quote.bakari_thinking()))
}

fn rareru_new_tail_passive(input: &ChainInput<'_>, state: &ChainState, lemma: &str) -> bool {
    let head = input.content.last();
    let previous = input.prev_last();
    if lemma == "入れる" {
        let idiomatic_potential = previous
            .is_some_and(|noun| {
                semantic_class::has_sym(noun.surface.sym(), SemClass::VoiceIreruNounSurface)
            })
            || head.is_some_and(|verb| verb.surface.starts_with('淹'));
        if idiomatic_potential {
            return false;
        }
    }
    let after = input.tokens.get(state.cursor + 1);
    let n_copula_potential = after.is_some_and(|token| token.surface.as_ref() == "ん")
        && !input.tokens.get(state.cursor + 2).is_some_and(|token| token.surface.as_ref() == "の");
    if n_copula_potential {
        return false;
    }
    let scope = if lemma == "抱き締める" { NominalTailScope::Narrow } else { NominalTailScope::Full };
    rareru_tail_is_conditional_or_nominal(input, state, scope)
        || (semantic_class::has(lemma, SemClass::RareruConditionalTailVerb)
            && rareru_tail_is_conditional(input, state))
}

#[derive(Clone, Copy)]
enum NominalTailScope {
    Full,
    Narrow,
}

fn rareru_tail_is_conditional_or_nominal(input: &ChainInput<'_>, state: &ChainState, scope: NominalTailScope) -> bool {
    let narrow = matches!(scope, NominalTailScope::Narrow);
    let Some(after) = input.tokens.get(state.cursor + 1) else {
        return false;
    };
    if after.is(pos::NOMINALIZING_PARTICLE) {
        return !narrow
            || (after.surface.as_ref() == "の"
                && !input.tokens.get(state.cursor + 2).is_some_and(|next| next.surface.as_ref() == "か"));
    }
    if !narrow && after.is_surface(pos::FINAL_PARTICLE, "の") && input.topic_no_before_predicate(state.cursor + 1) {
        return true;
    }
    if !narrow && tensed_noun_head_tail(after).is_some() {
        return true;
    }
    if after.surface.as_ref() == "なんて" {
        return !narrow;
    }
    let quote = &input.ctx.next.quote;
    let wish = next_is_good_wish(input);
    after.surface.as_ref() == "と"
        && after.is(pos::PARTICLE)
        && !(input.ctx.next.say_verb_ahead() || quote.wonder_follow() || quote.bakari_thinking())
        && !(narrow && wish)
}

fn rareru_passive_regardless_of_polarity(input: &ChainInput<'_>, state: &ChainState, head: &Token) -> bool {
    use crate::semantic_class::{SemClass, has};
    let lemma = head.lemma.as_ref();
    let sahen_mizen_se = head.conjugation_type.is(ctype::SA_IRREGULAR) && head.form == CForm::IRREALIS_SE;
    sahen_mizen_se
        || (has(lemma, SemClass::RareruPassiveVerb) && !ability_denied(input, state))
        || (has(lemma, SemClass::PassiveResemblanceVerb) && rareru_tail_is_resemblance(input, state))
}

fn rareru_passive_by_clause_object(input: &ChainInput<'_>, head: &Token) -> bool {
    use crate::semantic_class::{SemClass, has};
    let cues = &input.ctx.before;
    let lemma = head.lemma.as_ref();
    (cues.directed_object() && has(lemma, SemClass::DirectedTransferVerb))
        || (cues.thing_ga() && !cues.object() && has(lemma, SemClass::GaSubjectPassiveVerb))
}

fn rareru_tail_is_resemblance(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let rest = input.tokens.get(state.cursor + 1..).unwrap_or_default();
    let after_nai = usize::from(rest.first().is_some_and(is_negative_aux));
    let adnominal_or_adverbial = |token: &Token| {
        token.lemma.as_ref() == "だ"
            && (token.form.is(JaForm::Adnominal) || token.form.is(JaForm::Continuative))
    };
    rest.get(after_nai).is_some_and(|token| token.is(pos::ADJECTIVAL_NOUN_AUX_STEM) && token.lemma.as_ref() == "様")
        && rest.get(after_nai + 1).is_some_and(adnominal_or_adverbial)
}

fn rareru_passive_verdict_of_verb_class(
    input: &ChainInput<'_>,
    state: &ChainState,
    lemma: &str,
) -> Option<bool> {
    if rareru_passive_with_any_tail(input, state, lemma) {
        return Some(true);
    }
    if semantic_class::has(lemma, SemClass::RareruPassiveConditionalOrNominalTailVerb) {
        return Some(rareru_tail_is_conditional_or_nominal(input, state, NominalTailScope::Full));
    }
    if semantic_class::has(lemma, SemClass::RareruPassiveTailFallthroughVerb)
        && rareru_new_tail_passive(input, state, lemma)
    {
        return Some(true);
    }
    match lemma {
        "見せる" => Some(rareru_tail_is_conditional(input, state)),
        "見せ付ける" => Some(
            rareru_tail_is_conditional(input, state)
                || rareru_tail_is_conditional_or_nominal(input, state, NominalTailScope::Full),
        ),
        _ => None,
    }
}

fn rareru_passive_with_any_tail(input: &ChainInput<'_>, state: &ChainState, lemma: &str) -> bool {
    let after = input.tokens.get(state.cursor + 1);
    let blame_potential = lemma == "責める"
        && after.or(input.after_token).is_some_and(|token| {
            token.surface.as_ref() == "や"
                || (token.lemma.as_ref() == "ます" && token.form.is(JaForm::Volitional))
        });
    (semantic_class::has(lemma, SemClass::RareruPassiveAnyTailVerb) && !blame_potential)
        || semantic_class::has(lemma, SemClass::RareruPassiveAnyTailCompoundVerb)
}

fn rareru_passive_by_agent_then_object(
    input: &ChainInput<'_>,
    state: &ChainState,
    lemma: &str,
) -> bool {
    let hypothetical = input
        .tokens
        .get(state.cursor)
        .is_some_and(|rareru| rareru.form.is(JaForm::Conditional));
    input.ctx.before.agent_then_object()
        && !hypothetical
        && !has_causative_spelling(lemma)
        && !semantic_class::has(lemma, SemClass::RareruAgentObjectExcludedVerb)
        && !semantic_class::has(lemma, SemClass::RareruObjectPotentialVerb)
        && !rareru_pins_potential(lemma)
}

pub fn seen_thing_is_subject(input: &ChainInput<'_>) -> bool {
    let cues = &input.ctx.before;
    cues.thing_ga()
        && !cues.object()
        && input.content.last().is_some_and(|verb| verb.lemma_base() == "見る")
}

fn rareru_passive_of_miru(input: &ChainInput<'_>, state: &ChainState, lemma: &str) -> bool {
    let cues = &input.ctx.before;
    lemma == "見る"
        && !seen_thing_is_subject(input)
        && (input.ctx.next.feeling_ahead()
            || (!cues.object()
                && !cues.thing_marked()
                && !cues.person_de()
                && rareru_tail_is_conditional_or_nominal(input, state, NominalTailScope::Narrow)))
}

pub fn rareru_is_passive_by_verb(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let cues = &input.ctx.before;
    let after = input.tokens.get(state.cursor + 1);
    let Some(head) = input.content.last() else {
        return false;
    };
    let lemma = head.lemma.as_ref();
    let negated =
        after.is_some_and(is_negative_aux) && !semantic_class::has(lemma, SemClass::BullyVerb);
    if rareru_passive_regardless_of_polarity(input, state, head) {
        return true;
    }
    if negated || cues.achievement() {
        return false;
    }
    if rareru_passive_by_clause_object(input, head) {
        return true;
    }
    match rareru_passive_verdict_of_verb_class(input, state, lemma) {
        Some(verdict) => verdict,
        None => {
            rareru_passive_by_agent_then_object(input, state, lemma)
                || rareru_passive_of_miru(input, state, lemma)
        }
    }
}

fn follows_bare_said_thing(input: &ChainInput<'_>) -> bool {
    input.prev_last().is_some_and(|noun| {
        noun.is(pos::NOUN) && semantic_class::has_sym(noun.surface.sym(), SemClass::VoiceFormalNounSurface)
    })
}

pub fn say_passive_stem(input: &ChainInput<'_>, state: &ChainState) -> Option<(&'static str, &'static str)> {
    if !input.head_single_token.is_some_and(|head| head.lemma.as_ref() == "言う") {
        return None;
    }
    if input.ctx.prev.previous_you_ni {
        return Some(("말을 듣", "PassiveSayInstruction"));
    }
    let rest = input.tokens.get(state.cursor + 1..)?;
    let after_nai = usize::from(rest.first().is_some_and(|token| token.is_lemma(pos::AUX_VERB, "ない")));
    let closing = rest.get(after_nai..).unwrap_or_default();
    let concessive = concessive_tail(closing);
    if concessive && governs_speaker_ni(input) {
        return Some(("말하", "PassiveSayConditional"));
    }
    if actor_before(input) {
        return None;
    }
    let conditional = concessive
        || closing.first().is_some_and(|token| {
            semantic_class::has_sym(token.surface.sym(), SemClass::VoiceConditionalTailSurface)
                || token.is_surface(pos::PARTICLE, "と")
        });
    let quote_before = input.prev_last().is_some_and(|token| {
        token.is(pos::PARTICLE)
            && semantic_class::has_sym(token.surface.sym(), SemClass::ToTteSurface)
    });
    if !quote_before && (governs_object_argument(input) || follows_bare_said_thing(input)) {
        return None;
    }
    if conditional {
        let manner_host = input
            .ctx
            .prev
            .quote_say
            .is_some_and(|say| say.host == crate::transfer::grammar::QuoteHost::MannerAdverb);
        let say = if quote_before && !manner_host { "하" } else { "말하" };
        return Some((say, "PassiveSayConditional"));
    }
    let non_past = !rest
        .iter()
        .any(|token| {
            token.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(token, SemClass::VoiceHearsayBreakAuxLemma)
        });
    let tail = progressive_prefix_len(input.tokens, state.cursor + 1).unwrap_or(0);
    let te_connective = rest.get(tail).is_some_and(Token::is_te_de);
    if quote_before && non_past && tail > 0 && !te_connective {
        return Some(("하", "PassiveHearsay"));
    }
    let formal_noun = input.adnominal_head_first().is_none_or(|noun| {
        semantic_class::has_sym(noun.surface.sym(), SemClass::VoiceFormalNounSurface)
    });
    if !(quote_before && non_past && rest.is_empty() && input.ctx.next.head_is_nominal && !formal_noun) {
        return None;
    }
    if input.ctx.pair.quote_predicative() {
        Some(("하", "PassiveSayAdnominal"))
    } else {
        Some(("불리", "PassiveCalled"))
    }
}

pub fn passive_stem(
    stem: &Stem,
    is_suru_bunsetsu: bool,
    lexical: Option<&LexicalPassive>,
    sino_fallback: Option<&Stem>,
) -> Stem {
    formed_passive_stem(stem, is_suru_bunsetsu, lexical, sino_fallback).0
}

fn formed_passive_stem(
    stem: &Stem,
    is_suru_bunsetsu: bool,
    lexical: Option<&LexicalPassive>,
    sino_fallback: Option<&Stem>,
) -> (Stem, PassiveFormation) {
    let lexical_form = |formed: Stem| (formed, PassiveFormation::Lexical);
    if is_suru_bunsetsu && lexical.is_none() && let Some(noun) = sahen_root(stem) {
        return lexical_form(Stem::layered_text_over(
            stem,
            noun,
            PredKind::Action,
            Layer::passive(PassiveForm::Doe, Join::Text, "되"),
        ));
    }
    if let Some(lexical) = lexical {
        return lexical_form(lexical_passive(lexical));
    }
    if let Some(sino_fallback) = sino_fallback {
        return lexical_form(sino_fallback.clone());
    }
    if stem.text == "주" {
        return lexical_form(
            Stem::regular("주어지".to_string(), PredKind::Action)
                .derived_from(stem)
                .marked(PredOp::Passive { form: PassiveForm::Eojida, lexical: false }),
        );
    }
    let ends_with_doe_text = stem.text.len() > "되".len() && stem.text.ends_with('되');
    if ends_with_doe_text {
        return lexical_form(
            Stem::regular(stem.text.clone(), PredKind::Action)
                .derived_from(stem)
                .marked(PredOp::Passive { form: PassiveForm::Doe, lexical: true }),
        );
    }
    if stem.outer_is_causative()
        && let Some(head) = stem.text.strip_suffix("게 하")
    {
        let formed = Stem::layered_text_regular_over(
            stem,
            head,
            PredKind::Action,
            Layer::passive(PassiveForm::GeDoe, Join::Text, "게 되"),
        );
        return (formed, PassiveFormation::Productive);
    }
    affix_passive_stem(stem).map(lexical_form).or_else(|| kept_as_passive(stem)).unwrap_or_else(|| {
        let formed = Stem::layered_regular(stem, Layer::passive(PassiveForm::Eojida, Join::A, "지"));
        (formed, PassiveFormation::Productive)
    })
}

fn kept_as_passive(stem: &Stem) -> Option<(Stem, PassiveFormation)> {
    if stem.outer_is_causative() {
        return None;
    }
    let formation = if is_compound_passive(&stem.text) {
        PassiveFormation::Lexical
    } else if crate::verb_government::korean_stem_has_no_object_slot(&stem.text)
        && (reads_as_passive(&stem.text) || stem.korean_kind() == PredKind::Action)
    {
        PassiveFormation::Productive
    } else {
        return None;
    };
    let op = PredOp::Passive { form: PassiveForm::Eojida, lexical: true };
    Some((stem.clone().marked(op), formation))
}

fn affix_passive_stem(stem: &Stem) -> Option<Stem> {
    if stem.outer_is_causative() {
        return None;
    }
    let passive = lexical_passive_of(&stem.text)?;
    let op = PredOp::Passive { form: PassiveForm::Eojida, lexical: true };
    Some(Stem::new(passive, PredKind::Action).derived_from(stem).marked(op))
}

fn is_affix_passive(active: &Stem, passive: &Stem) -> bool {
    affix_passive_stem(active).is_some_and(|affix| affix.text == passive.text)
}

fn lexical_passive(lexical: &LexicalPassive) -> Stem {
    let form = if lexical.shape == LexicalPassiveShape::DoeEnding { PassiveForm::Doe } else { PassiveForm::Eojida };
    lexical.stem.clone().marked(PredOp::Passive { form, lexical: true })
}

pub fn passive_lexical_stem_from_dictionary(
    dictionary: &Dictionary,
    host_tokens: &[Token],
    content_tokens: &[Token],
    function_tokens: &[Token],
) -> Option<Stem> {
    let aux = function_tokens.first()?;
    if !aux.is_passive_aux() {
        return None;
    }
    let surface = if host_tokens.is_empty() {
        joined_surface(content_tokens)
    } else {
        std::borrow::Cow::Owned(format!(
            "{}{}",
            joined_surface(host_tokens),
            joined_surface(content_tokens)
        ))
    };
    let tagged_lemma = match content_tokens {
        [only] if host_tokens.is_empty() && only.lemma.as_str().contains('_') => {
            Some(only.lemma.as_ref())
        }
        _ => None,
    };
    let spoken = format!("{surface}{}", aux.lemma.as_ref());
    let accepted = |head: &str| {
        let key = format!("{head}{}", aux.lemma.as_ref());
        passive_entry_from_key(dictionary, &key, &spoken)
    };
    let by_spelling_then_lemma = || {
        let (verb, prefix) = content_tokens.split_last()?;
        let head = format!("{}{}", joined_surface(host_tokens), joined_surface(prefix));
        passive_entry_of_verb(dictionary, &head, verb, Some(&spoken))
    };
    let entry = tagged_lemma
        .and_then(accepted)
        .or_else(|| accepted(&surface))
        .or_else(by_spelling_then_lemma)?;
    passive_stem_from_entry(entry)
}

fn passive_entry_from_key<'dict>(
    dictionary: &'dict Dictionary,
    key: &str,
    spoken: &str,
) -> Option<EntryRef<'dict>> {
    let entry = dictionary.lookup(key, "動詞")?;
    accept_content_entry(entry, spoken)
}

fn passive_stem_from_entry(entry: EntryRef<'_>) -> Option<Stem> {
    if is_unusable_predicate_entry(entry, PredKind::Action) {
        return None;
    }
    Stem::from_entry(entry, PredKind::Action)
}

fn godan_a_row(kana: char) -> Option<char> {
    let a_row = match kana {
        'う' => 'わ',
        'く' => 'か',
        'ぐ' => 'が',
        'す' => 'さ',
        'つ' => 'た',
        'ぬ' => 'な',
        'ぶ' => 'ば',
        'む' => 'ま',
        'る' => 'ら',
        _ => return None,
    };
    Some(a_row)
}

fn kanji_of(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().filter(|&character| is_kanji_char(character))
}

fn written_in_other_kanji(verb: &Token) -> bool {
    let written: &str = &verb.orth_base;
    kanji_of(written).next().is_some() && !kanji_of(written).eq(kanji_of(verb.lemma.as_str()))
}

fn lemma_stands_for_written(dictionary: &Dictionary, head: &str, verb: &Token) -> bool {
    if !written_in_other_kanji(verb) {
        return true;
    }
    let active_gloss = |spelling: &str| {
        dictionary.lookup(&format!("{head}{spelling}"), "動詞").map(|entry| entry.korean)
    };
    match active_gloss(&verb.orth_base) {
        None => true,
        written => written == active_gloss(verb.lemma.as_str()),
    }
}

fn passive_form_of(verb: &Token, dictionary_form: &str) -> Option<String> {
    if !verb.is(pos::VERB) {
        return None;
    }
    if verb.conjugation_type.is(ctype::GODAN) {
        let mut chars = dictionary_form.chars();
        let last = chars.next_back()?;
        return Some(format!("{}{}れる", chars.as_str(), godan_a_row(last)?));
    }
    if verb.conjugation_type.is(ctype::MODERN_ICHIDAN) {
        return Some(format!("{}られる", dictionary_form.strip_suffix('る')?));
    }
    None
}

fn passive_entry_of_verb<'dict>(
    dictionary: &'dict Dictionary,
    head: &str,
    verb: &Token,
    spoken: Option<&str>,
) -> Option<EntryRef<'dict>> {
    if verb.lemma.tail_kind() != TailKind::None {
        return None;
    }
    let lookup = |passive: Option<String>| {
        let key = format!("{head}{}", passive?);
        passive_entry_from_key(dictionary, &key, spoken.unwrap_or(&key))
    };
    lookup(passive_form_of(verb, &verb.orth_base)).or_else(|| {
        let lemma_passive = lemma_stands_for_written(dictionary, head, verb)
            .then(|| passive_form_of(verb, verb.lemma.as_str()))
            .flatten();
        lookup(lemma_passive)
    })
}

pub fn passive_stem_from_content(
    dictionary: &Dictionary,
    content_tokens: &[Token],
) -> Option<Stem> {
    let (verb, prefix) = content_tokens.split_last()?;
    let entry = passive_entry_of_verb(dictionary, &joined_surface(prefix), verb, None)?;
    passive_stem_from_entry(entry).filter(is_morphological_passive)
}

fn is_morphological_passive(stem: &Stem) -> bool {
    stem.text.ends_with(['이', '히', '리', '기', '지', '되'])
}

fn sahen_root(stem: &Stem) -> Option<&str> {
    stem.text.strip_suffix('하').or_else(|| stem.text.strip_suffix('되'))
}

pub fn strip_sahen_suffix(stem: &Stem) -> &str {
    sahen_root(stem).unwrap_or(&stem.text)
}

#[derive(Clone, Copy, Default)]
pub struct KotoCues {
    pub frequent: bool,
    pub habitual: bool,
    pub advice: bool,
    pub neg_adverb: bool,
    pub question: bool,
    pub object: bool,
    pub sometimes: bool,
    pub host_negated: bool,
    pub involuntary: bool,
    pub thing_gap: bool,
    pub matter: bool,
}

struct KotoSpan<'a> {
    tokens: &'a [Token],
    past: bool,
    particle: &'a str,
    existence: &'a Token,
    len: usize,
    is_aru: bool,
}

impl<'a> KotoSpan<'a> {
    fn parse(tokens: &'a [Token]) -> Option<Self> {
        let past = tokens.first().is_some_and(Token::is_ta_aux);
        let offset = usize::from(past);
        let koto = tokens.get(offset)?;
        if !koto.is_koto_noun() {
            return None;
        }
        let (particle, existence, len) = match tokens.get(offset + 1)? {
            p if p.is(pos::PARTICLE) => (p.surface.as_ref(), tokens.get(offset + 2)?, offset + 3),
            e if past
                || e.is_lemma_untagged(pos::ADJECTIVE, "無い")
                || e.is_lemma(pos::VERB, "有る") =>
            {
                ("", e, offset + 2)
            }
            _ => return None,
        };
        let is_aru = existence.lemma.as_ref() == "有る";
        let is_nai = existence.is_lemma_untagged(pos::ADJECTIVE, "無い");
        if !is_aru && !is_nai {
            return None;
        }
        Some(Self { tokens, past, particle, existence, len, is_aru })
    }

    fn rest(&self) -> &'a [Token] {
        &self.tokens[self.len..]
    }
}

struct KotoOccasionFacts {
    polite: bool,
    negated: bool,
    frequent: bool,
}

impl KotoOccasionFacts {
    fn of(span: &KotoSpan, cues: &KotoCues) -> Self {
        let rest = span.rest();
        let polite = rest.iter().any(|t| t.is_masu());
        let negated =
            rest.iter().any(|t| is_negation_morpheme(t) || t.is_lemma(pos::AUX_VERB, "ず"));
        let frequent = cues.frequent
            || (koto_occasion_cue(span.particle, cues)
                && (!polite || cues.host_negated)
                && !koto_hypothetical_tail(span.existence, rest));
        Self { polite, negated, frequent }
    }
}

pub fn koto_existence_from(
    tokens: &[Token],
    stem: &Stem,
    cues: KotoCues,
) -> Option<AuxMatch> {
    let span = KotoSpan::parse(tokens)?;
    if span.past {
        return koto_experience(&span, stem);
    }
    if span.is_aru {
        return koto_occasion(&span, stem, &cues);
    }
    koto_no_occasion(&span, stem, &cues)
}

fn koto_experience(span: &KotoSpan, stem: &Stem) -> Option<AuxMatch> {
    let josa = match span.particle {
        "" => "",
        particle => idiom_value(Idiom::KotoJosa, KeyKind::Surface, particle)?.korean,
    };
    let tail = if span.is_aru { "있" } else { "없" };
    let (join, head) = if stem.kind == PredKind::Existence && stem.outer_is_progressive() {
        (Join::Go, "던")
    } else if stem.kind == PredKind::Existence {
        (Join::Go, "었던")
    } else {
        (Join::Eu, "ㄴ")
    };
    let layer = Layer::owned(
        LayerOp::KotoExistence,
        join,
        format!("{head} 적{josa} {tail}"),
        PredKind::Existence,
    );
    Some(AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "Experience"))
}

fn koto_occasion_cue(particle: &str, cues: &KotoCues) -> bool {
    if cues.host_negated {
        (cues.object || cues.sometimes)
            && semantic_class::has(particle, SemClass::VoiceKotoNegatedHostParticle)
    } else {
        (cues.habitual || cues.object) && particle == "が"
    }
}

fn announcement_possibility(
    span: &KotoSpan,
    stem: &Stem,
    cues: &KotoCues,
    facts: &KotoOccasionFacts,
) -> bool {
    let rest = span.rest();
    span.particle == "が"
        && !facts.frequent
        && !cues.host_negated
        && !cues.thing_gap
        && !cues.question
        && !rest.iter().any(|t| t.is_surface(pos::FINAL_PARTICLE, "か"))
        && !stem.outer_is_potential()
        && (rest.iter().any(|t| {
            t.is(pos::PARTICLE)
                && semantic_class::has_sym(t.surface.sym(), SemClass::VoiceAnnouncementParticle)
        })
            || rest.windows(2).any(|pair| {
                pair[0].is_surface(pos::NOMINALIZING_PARTICLE, "の")
                    && pair[1].surface.as_ref() == "で"
            })
            || (!facts.negated && !rest.iter().any(is_ta_or_tara_lemma) && facts.polite)
            || (rest.is_empty()
                && span
                    .len
                    .checked_sub(1)
                    .and_then(|last| span.tokens.get(last))
                    .is_some_and(|t| t.form.is(JaForm::Continuative))))
}

fn koto_matter(span: &KotoSpan, stem: &Stem) -> Option<AuxMatch> {
    let phrase = match span.particle {
        "が" => " 게 있",
        "は" => " 건 있",
        "も" => " 것도 있",
        "" => " 거 있",
        _ => return None,
    };
    let layer = Layer::phrase(Join::Adnominal { past: false }, phrase, PredKind::Existence);
    Some(AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "Matter"))
}

fn koto_occasion(span: &KotoSpan, stem: &Stem, cues: &KotoCues) -> Option<AuxMatch> {
    let facts = KotoOccasionFacts::of(span, cues);
    if cues.matter && !facts.frequent && !cues.host_negated {
        return koto_matter(span, stem);
    }
    if announcement_possibility(span, stem, cues, &facts) {
        return Some(AuxMatch::new(potential_stem(stem), span.len, "Possibility"));
    }
    if cues.host_negated && !facts.frequent {
        let josa = idiom_value(Idiom::KotoJosa, KeyKind::Surface, span.particle)?.korean;
        let text = format!("는 것{josa} 있");
        let layer = Layer::owned(LayerOp::KotoExistence, Join::Text, text, PredKind::Existence);
        return Some(AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "Occasion"));
    }
    let possible_stem = stem.outer_is_potential() && !cues.host_negated;
    let (noun, josa) = match (span.particle, facts.frequent) {
        ("が", true) => ("때", "가"),
        ("が", false) => ("일", "이"),
        ("は", true) => ("때", "는"),
        ("は", false) if facts.negated && koto_need_reading(span, cues) => ("필요", "는"),
        ("は", false) => ("일", "은"),
        ("も", true) => ("때", "도"),
        ("も", false) if cues.thing_gap => ("일", "도"),
        ("も", false) => ("수", "도"),
        ("", true) => ("때", ""),
        ("", false) => ("일", ""),
        _ => return None,
    };
    let (join, text) = if possible_stem && noun == "일" {
        (Join::Text, format!("는 {noun}{josa} 있"))
    } else {
        (Join::Eu, format!("ㄹ {noun}{josa} 있"))
    };
    let layer = Layer::owned(LayerOp::KotoExistence, join, text, PredKind::Existence);
    Some(AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "Occasion"))
}

fn connects_without_naru(span: &KotoSpan) -> bool {
    span.existence.form == CForm::CONTINUATIVE_GENERAL
        && !span.rest().first().is_some_and(|token| token.lemma.as_ref() == "成る")
}

fn koto_connective_absence(span: &KotoSpan, stem: &Stem) -> AuxMatch {
    let phrase = if span.particle == "も" { " 일도 없" } else { " 일 없" };
    let layer = Layer::phrase(Join::Adnominal { past: false }, phrase, PredKind::Existence);
    AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "NoOccasion")
}

fn koto_connective_negation(span: &KotoSpan, stem: &Stem) -> AuxMatch {
    let unknown = super::te_aux::UnknownStem::Moreu;
    let negated = super::te_aux::lexical_negation_stem(stem, unknown)
        .unwrap_or_else(|| negate_stem_layered(stem));
    AuxMatch::new(negated, span.len, "NoOccasion")
}

fn koto_no_occasion(span: &KotoSpan, stem: &Stem, cues: &KotoCues) -> Option<AuxMatch> {
    if cues.host_negated && matches!(span.particle, "は" | "も") {
        return Some(koto_double_negation(span, stem));
    }
    if connects_without_naru(span) && matches!(span.particle, "も" | "") {
        return Some(koto_connective_absence(span, stem));
    }
    if connects_without_naru(span) && span.particle == "は" && !cues.advice {
        return Some(koto_connective_negation(span, stem));
    }
    let seeming = span.existence.form.is(JaForm::Stem)
        && span
            .tokens
            .get(span.len)
            .is_some_and(|t| t.is_appearance_sou());
    let noun = match span.particle {
        "は" if seeming => "일은",
        "も" if seeming => "일도",
        "" if cues.thing_gap => "일",
        "" if cues.involuntary && !cues.advice => "일이",
        "" => "필요",
        "が" => "일이",
        "は" if koto_need_reading(span, cues) => "필요는",
        "は" => "일은",
        "も" if koto_need_reading(span, cues) => "필요도",
        "も" => "일도",
        _ => return None,
    };
    let (join, text) = if stem.outer_is_potential() && noun.starts_with("일") {
        (Join::Text, format!("는 {noun} 없"))
    } else {
        (Join::Eu, format!("ㄹ {noun} 없"))
    };
    let layer = Layer::phrase_owned(join, text, PredKind::Existence);
    Some(AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "NoOccasion"))
}

fn koto_double_negation(span: &KotoSpan, stem: &Stem) -> AuxMatch {
    let tail = if span.particle == "は" { " 것은 아니" } else { " 것도 아니" };
    let layer = Layer::new(
        LayerOp::Negate(NegKind::Copula),
        Join::Adnominal { past: false },
        tail,
        PredKind::Descriptive,
    );
    AuxMatch::new(Stem::layered_regular(stem, layer), span.len, "DoubleNegation")
}

fn koto_hypothetical_tail(existence: &Token, rest: &[Token]) -> bool {
    existence.form.is(JaForm::Conditional)
        || rest.iter().any(|t| {
            t.form.is(JaForm::Conditional)
                || t.is_lemma(pos::AUX_VERB, "まい")
                || t.is_say_verb()
                || t.is(pos::PARTICLE)
                    && semantic_class::has_sym(t.surface.sym(), SemClass::VoiceConditionalParticle)
        })
}

fn koto_need_reading(span: &KotoSpan, cues: &KotoCues) -> bool {
    if koto_past_or_question(span.tokens, span.len) {
        return false;
    }
    let tail_signal = span.rest().iter().any(|t| {
        (t.is_da_or_desu_aux()
            && t.form.is(JaForm::Volitional)
            && !cues.question)
            || t.is(pos::AUX_VERB)
                && semantic_class::has_sense_free(&t.lemma, SemClass::VoiceKotoNeedTailAuxLemma)
            || t.is_surface(pos::CASE_PARTICLE, "と")
            || semantic_class::has_sym(t.surface.sym(), SemClass::VoiceKotoNeedTailSurface)
    });
    cues.advice || (!tail_signal && !cues.neg_adverb && !cues.involuntary)
}

fn koto_advice_verb(content: &[Token], stem: &Stem) -> bool {
    use crate::semantic_class::{SemClass, has};
    is_kini_suru_stem(stem)
        || has(chai_head_lemma(content), SemClass::KotoAdviceVerb)
        || content.iter().any(|t| has(t.lemma.as_ref(), SemClass::KotoAdviceVerb))
}

pub(super) fn koto_involuntary(content: &[Token], stem: &Stem) -> bool {
    use crate::semantic_class::{SemClass, has};
    let head = chai_head_lemma(content);
    stem.outer_is_potential()
        || stem.outer_passive_form().is_some()
        || stem.outer_is_progressive()
        || has(head, SemClass::Nonvolitional)
        || has(head, SemClass::KotoOutcomeVerb)
}

fn koto_past_or_question(tokens: &[Token], len: usize) -> bool {
    tokens[len..]
        .iter()
        .any(|t| t.is_ta_aux() || t.surface.as_ref() == "でし" || t.is_surface(pos::FINAL_PARTICLE, "か"))
        || tokens.get(len.wrapping_sub(1)).is_some_and(|t| t.surface.ends_with("かっ"))
}

pub fn chai_head_lemma(content: &[Token]) -> &str {
    match content {
        [.., kino, ni, suru]
            if suru.lemma.as_ref() == "為る"
                && ni.is_surface(pos::CASE_PARTICLE, "に")
                && kino.surface.as_ref() == "気" =>
        {
            "気にする"
        }
        [.., noun, suru] if suru.lemma.as_ref() == "為る" && noun.is(pos::NOUN) => noun.lemma.as_ref(),
        [.., last] => last.lemma.as_ref(),
        [] => "",
    }
}

pub fn chai_nai_stem(stem: &Stem, head_lemma: &str, ongoing_lemma: &str) -> Stem {
    let head_lemma = if head_lemma == "為る" && is_kini_suru_stem(stem) {
        "気にする"
    } else {
        head_lemma
    };
    if semantic_class::has(head_lemma, SemClass::VoiceWakaruLemma) {
        return Stem::new("모르", PredKind::Action).lexical_negated(KNOW_LEMMA);
    }
    if let Some(row) = idiom_value(Idiom::ChaiNaiStem, KeyKind::Lemma, head_lemma) {
        return Stem::new(row.korean, PredKind::Action);
    }
    match head_lemma {
        lemma if semantic_class::has(lemma, SemClass::VoiceChaiNaiAttitudeVerb) => {
            Stem::layered_regular(stem, Layer::phrase(Join::Go, "지는 않", PredKind::Action))
        }
        _ if semantic_class::has(ongoing_lemma, SemClass::VoiceChaiNaiOngoingVerb) => {
            Stem::layered_regular(stem, Layer::phrase(Join::Go, "고 있지는 않", PredKind::Action))
        }
        _ => Stem::layered_regular(stem, Layer::phrase(Join::Go, "지는 않았", PredKind::Existence)),
    }
}

const YAMU_WO_ERU_LEN: usize = 2;

pub struct NecessityMatch {
    pub form: NecessityForm,
    pub polite: bool,
}

pub struct Construction {
    pub stem: Stem,
    pub consumed: usize,
    pub op: &'static str,
    pub necessity: Option<NecessityMatch>,
}

impl Construction {
    fn plain(AuxMatch { stem, consumed, op, .. }: AuxMatch) -> Self {
        Self { stem, consumed, op, necessity: None }
    }

    fn necessity(
        necessity: Necessity,
        span: ModalSpan,
        stem: &Stem,
        ops: [&'static str; 2],
        tokens: &[Token],
    ) -> Option<Self> {
        let ModalSpan { len, polite, form } = span;
        let [plain_op, polite_op] = ops;
        require_tail_pair!(necessity_tail: Necessity::Must, NecessityForm::Nakereba);
        require_tail_pair!(necessity_tail: Necessity::Must, NecessityForm::Nakute);
        require_tail_pair!(necessity_tail: Necessity::Must, NecessityForm::Naito);
        require_tail_pair!(necessity_tail: Necessity::Must, NecessityForm::Nakya);
        require_tail_pair!(necessity_tail: Necessity::MustNot, NecessityForm::Tewa);
        let necessary = Stem::layered(stem, necessity_layer_by_pair(necessity, form)?);
        let stem = if ends_with_negative_conjecture(&tokens[..len]) {
            Stem::layered_regular(&necessary, Layer::guess(Join::Text, PredKind::Descriptive))
        } else {
            necessary
        };
        Some(Self {
            stem,
            consumed: len,
            op: if polite { polite_op } else { plain_op },
            necessity: Some(NecessityMatch { form, polite }),
        })
    }
}

pub fn construction_from(
    function: StageFn,
    input: &ChainInput<'_>,
    tokens: &[Token],
    cursor: usize,
    stem: &Stem,
    move_verb_stem: Option<&Stem>,
    head_lemma: &str,
) -> Option<Construction> {
    let host = input.content.last();
    match function {
        StageFn::ConstructionObligation => match_obligation(tokens, host).and_then(|span| {
            let ops = ["Obligation", "ObligationPolite"];
            Construction::necessity(Necessity::Must, span, stem, ops, tokens)
        }),
        StageFn::ConstructionObligation2 => match_obligation2(tokens, host).and_then(|span| {
            let ops = ["Obligation2", "Obligation2Polite"];
            Construction::necessity(Necessity::Must, span, stem, ops, tokens)
        }),
        StageFn::ConstructionProhibition => match_prohibition(tokens).and_then(|span| {
            let ops = ["Prohibition", "ProhibitionPolite"];
            Construction::necessity(Necessity::MustNot, span, stem, ops, tokens)
        }),
        _ => construction_plain_stage(function, input, tokens, cursor, stem, move_verb_stem, head_lemma)
            .map(Construction::plain),
    }
}

pub fn appearance_ni_naru(tokens: &[Token], stem: &Stem) -> Option<(Stem, usize)> {
    let [sou, ni, naru, rest @ ..] = tokens else {
        return None;
    };
    if !(sou.is_appearance_sou()
        && ni.is_da_aux()
        && ni.form == CForm::CONTINUATIVE_NI
        && naru.lemma.as_ref() == "成る")
    {
        return None;
    }
    let ends_or_modifies = |ta: &Token| ta.form.is_plain(JaForm::Terminal) || ta.form.is_plain(JaForm::Adnominal);
    let becomes_past = match rest {
        [ta, ..] if ta.is_ta_aux() => ends_or_modifies(ta),
        [masu, ta, ..] => masu.is_masu() && ta.is_ta_aux() && ends_or_modifies(ta),
        _ => false,
    };
    let changes_over_time = match rest {
        [first, ..] if first.lemma.as_ref() == "ちゃう" => true,
        [te, next, ..] => te.is_te_de() && matches!(next.lemma.as_ref(), "来る" | "行く" | "仕舞う"),
        _ => false,
    };
    let layer = if stem.kind == PredKind::Descriptive {
        Layer::phrase(Join::A, " 보이게 되", PredKind::Action)
    } else if becomes_past {
        Layer::phrase(Join::Eu, "ㄹ 뻔하", PredKind::Descriptive)
    } else if changes_over_time {
        Layer::phrase(Join::Eu, "ㄹ 것 같아지", PredKind::Action)
    } else {
        Layer::phrase(Join::Eu, "ㄹ 것 같", PredKind::Descriptive)
    };
    let new_stem = Stem::layered(stem, layer);
    Some((new_stem, 3))
}

fn is_third_token_kamau_plain_irrealis(tokens: &[Token]) -> bool {
    tokens.get(2).is_some_and(|t| t.lemma.as_ref() == "構う" && t.form.is_plain(JaForm::Irrealis))
}

fn is_kini_suru_stem(stem: &Stem) -> bool {
    matches!(stem.text.as_str(), "쓰" | "신경 쓰")
}
