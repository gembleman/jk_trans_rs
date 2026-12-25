use super::*;
use crate::native_passive::{NativePassiveForm, native_passive_form};
use crate::sahen_passive::{
    BADA_PASSIVE_STEM, DANG_PASSIVE_STEM, DOE_PASSIVE_STEM, SahenPassive, SahenPassiveForm,
};
use crate::noun_class::{NounClass, token_noun_classes};
use crate::transfer::grammar::ResultComplement;
use crate::transfer::grammar::nominal_chain::role::argument_is_person;
use crate::verb_transitivity::transitivity_of_verb;

pub struct PassiveSite<'a> {
    pub dictionary: &'a Dictionary,
    pub ctx: &'a crate::transfer::grammar::NeighborContext<'a>,
    pub content_tokens: &'a [Token],
    pub function_tokens: &'a [Token],
    pub host_tokens: &'a [Token],
    pub stem: &'a Stem,
    pub is_suru_bunsetsu: bool,
    pub has_honorific_prefix: bool,
}

enum PassiveStep {
    Pass,
    Resolve(Option<Stem>),
}

type PassiveStage = fn(&PassiveSite<'_>) -> PassiveStep;

const RESULT_COMPLEMENT_PASSIVE: &str = "만들어지다";

const PASSIVE_STAGES: &[PassiveStage] = &[
    suru_passive_role,
    sahen_collocation,
    collocation_passive,
    onegai_suru,
    expectation_received,
    sahen_table_passive,
    suru_lexical,
    sahen_dictionary_passive,
    result_complement_passive,
    suru_without_passive,
    kiku_overheard,
    miseru_no_passive,
    object_before_no_passive,
    deceived_thing_no_passive,
    sakeru_no_passive,
    nameru_belittled,
    semeru_blamed,
    native_verb_passive,
];

pub fn lexical_passive_stem(site: &PassiveSite<'_>) -> Option<Stem> {
    for stage in PASSIVE_STAGES {
        if let PassiveStep::Resolve(found) = stage(site) {
            return found;
        }
    }
    passive_lexical_stem_from_dictionary(
        site.dictionary,
        &[],
        site.content_tokens,
        site.function_tokens,
    )
}

pub fn attached_host_tokens<'t>(head: &PredicateHead<'t>) -> &'t [Token] {
    if !head.ctx.suru_passive.is_some_and(|role| role.attach) {
        return &[];
    }
    head.ctx.host_before(head.bunsetsu).map_or(&[], |host| host.content(head.tokens))
}

fn native_verb_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let without_object = !site.ctx.before.object() && !site.ctx.scope.object_before;
    if site.is_suru_bunsetsu || site.ctx.suru_passive.is_some() || !without_object {
        return PassiveStep::Pass;
    }
    let Some(form) = site
        .content_tokens
        .last()
        .filter(|verb| verb.is(pos::VERB))
        .and_then(|verb| native_passive_form(verb.lemma_untagged()))
    else {
        return PassiveStep::Pass;
    };
    let Some(noun) = verbal_noun(&site.stem.text) else {
        return PassiveStep::Pass;
    };
    let dictionary_passive = passive_lexical_stem_from_dictionary(
        site.dictionary,
        &[],
        site.content_tokens,
        site.function_tokens,
    );
    let takes_passive_aux = site.function_tokens.first().is_some_and(Token::is_passive_aux);
    if dictionary_passive.is_some() || !takes_passive_aux {
        return PassiveStep::Pass;
    }
    PassiveStep::Resolve(Some(match form {
        NativePassiveForm::Bada => bada_passive(site.stem, noun),
        NativePassiveForm::Dang => dang_passive(site.stem, noun),
    }))
}

fn verbal_noun(stem_text: &str) -> Option<&str> {
    let from_adjective = crate::gloss_shape::is_a_hada(&format!("{stem_text}다"));
    stem_text.strip_suffix('하').filter(|noun| !noun.is_empty() && !from_adjective)
}

fn suru_passive_role(site: &PassiveSite<'_>) -> PassiveStep {
    let Some(role) = site.ctx.suru_passive else {
        return PassiveStep::Pass;
    };
    if sahen_host_row(site).is_some() {
        return PassiveStep::Pass;
    }
    PassiveStep::Resolve(role_passive_stem(role))
}

fn role_passive_stem(role: SuruPassive) -> Option<Stem> {
    if role.honorific {
        Some(Stem::regular(role.stem, PredKind::Action).as_honorific_si())
    } else {
        attached_stem(role.stem)
    }
}

fn attached_stem(text: &str) -> Option<Stem> {
    Stem::from_rule_form(&format!("{text}다"), PredKind::Action)
}

fn sahen_collocation(site: &PassiveSite<'_>) -> PassiveStep {
    match stem::sahen_collocation_passive_stem(site.dictionary, site.content_tokens, site.function_tokens) {
        Some(collocation) => PassiveStep::Resolve(Some(collocation)),
        None => PassiveStep::Pass,
    }
}

fn collocation_passive(site: &PassiveSite<'_>) -> PassiveStep {
    match site
        .ctx
        .collocation_voice
        .filter(|found| found.voice == crate::dictionary::CollocationVoice::Passive)
        .and_then(|found| found.stem())
    {
        Some(collocation) => PassiveStep::Resolve(Some(collocation)),
        None => PassiveStep::Pass,
    }
}

fn onegai_suru(site: &PassiveSite<'_>) -> PassiveStep {
    if let [prefix, noun, suru] = site.content_tokens
        && prefix.surface.as_ref() == "お"
        && noun.surface.as_ref() == "願い"
        && suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && let Some(lexical) = passive_lexical_stem_from_dictionary(
            site.dictionary,
            &[],
            site.content_tokens,
            site.function_tokens,
        )
    {
        return PassiveStep::Resolve(Some(lexical));
    }
    PassiveStep::Pass
}

fn expectation_received(site: &PassiveSite<'_>) -> PassiveStep {
    if site.is_suru_bunsetsu
        && !site.has_honorific_prefix
        && site.ctx.before.object()
        && let Some(received) = site.content_tokens.iter().rev().nth(1).and_then(|noun| match noun.surface.as_ref() {
            "期待" => Some("기대받"),
            "心配" => Some("걱정받"),
            _ => None,
        })
    {
        return PassiveStep::Resolve(Some(Stem::new(received, PredKind::Action)));
    }
    PassiveStep::Pass
}

fn suru_lexical(site: &PassiveSite<'_>) -> PassiveStep {
    let merged_host = site.is_suru_bunsetsu && !site.has_honorific_prefix;
    if (merged_host || !site.host_tokens.is_empty())
        && let Some(lexical) = passive_lexical_stem_from_dictionary(
            site.dictionary,
            site.host_tokens,
            site.content_tokens,
            site.function_tokens,
        )
    {
        return PassiveStep::Resolve(Some(lexical));
    }
    PassiveStep::Pass
}

fn sahen_host_row(site: &PassiveSite<'_>) -> Option<SahenPassive> {
    let row = sahen_passive_form(site.ctx, site.content_tokens, site.is_suru_bunsetsu)?;
    let host = if site.is_suru_bunsetsu {
        site.content_tokens.iter().rev().nth(1)
    } else {
        site.host_tokens.last()
    };
    let transitivity = host.and_then(|noun| transitivity_of_verb(noun.lemma_base()));
    let scope = &site.ctx.scope;
    let doer_written = scope.passive_agent_before() || scope.agent_active_node.is_some();
    Some(row.counted_for_doer(doer_written, transitivity))
}

fn sahen_table_passive(site: &PassiveSite<'_>) -> PassiveStep {
    match sahen_host_row(site) {
        Some(row) if row.yields_plain_passive() && !person_undergoes(site) => {
            sahen_form_step(site, SahenPassiveForm::Doe)
        }
        Some(row) if row.form == SahenPassiveForm::Dang && thing_undergoes(site) => {
            sahen_form_step(site, SahenPassiveForm::Doe)
        }
        Some(row) if row.source.precedes_dictionary() => sahen_form_step(site, row.form),
        _ => PassiveStep::Pass,
    }
}

fn names_person_nearby(site: &PassiveSite<'_>) -> bool {
    let scope = &site.ctx.scope;
    scope.third_person_ni_person_before || scope.second_person_ni_before || site.ctx.before.agent_near()
}

fn person_undergoes(site: &PassiveSite<'_>) -> bool {
    let scope = &site.ctx.scope;
    let subject = subject_of(site);
    scope.passive_agent_before()
        || scope.agent_active_node.is_some()
        || (subject != PassiveSubject::Thing && names_person_nearby(site))
        || scope.object_before
        || site.function_tokens.iter().any(|token| token.is_lemma(pos::AUX_VERB, "たい"))
        || site
            .ctx
            .adnominal_head_content_first_token
            .is_some_and(|head| argument_is_person(std::slice::from_ref(head)))
        || subject == PassiveSubject::Person
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PassiveSubject {
    Person,
    Thing,
    Unmarked,
}

#[derive(Clone, Copy)]
enum SubjectMark {
    Nominative,
    Topic,
}

fn subject_mark(function: &[Token]) -> Option<SubjectMark> {
    let (particle, before) = function.split_last()?;
    if particle.is_ga_case_particle() {
        return Some(SubjectMark::Nominative);
    }
    let bare_topic =
        particle.is(pos::BINDING_PARTICLE) && !before.iter().any(|token| token.is(pos::CASE_PARTICLE));
    bare_topic.then_some(SubjectMark::Topic)
}

fn subject_of(site: &PassiveSite<'_>) -> PassiveSubject {
    let Some((env, predicate)) = site.ctx.prev.lazy.env_and_index() else {
        return PassiveSubject::Unmarked;
    };
    let mut subject = PassiveSubject::Unmarked;
    let mut person_topic = false;
    for segment in env.kakari.dependents(predicate).chain(predicate.checked_sub(1)) {
        let bunsetsu = &env.segments[segment];
        let Some(mark) = subject_mark(bunsetsu.function(env.tokens)) else { continue };
        let is_person = || argument_is_person(bunsetsu.content(env.tokens));
        match mark {
            SubjectMark::Nominative if is_person() => return PassiveSubject::Person,
            SubjectMark::Nominative => subject = PassiveSubject::Thing,
            SubjectMark::Topic => person_topic |= is_person(),
        }
    }
    if subject == PassiveSubject::Unmarked && person_topic { PassiveSubject::Person } else { subject }
}

fn thing_undergoes(site: &PassiveSite<'_>) -> bool {
    !site.ctx.before.agent_near() && !site.ctx.scope.object_before && has_subject(site, names_a_thing)
}

fn names_a_thing(content: &[Token]) -> bool {
    let feels_or_acts = |class: &NounClass| {
        class.is_animate() || matches!(class, NounClass::Group | NounClass::Org | NounClass::Body)
    };
    content.last().is_some_and(|noun| {
        let classes = token_noun_classes(noun);
        noun.is(pos::NOUN_COMMON)
            && classes.iter().any(|class| *class != NounClass::Time)
            && !classes.iter().any(feels_or_acts)
    }) && !argument_is_person(content)
}

fn has_subject(site: &PassiveSite<'_>, wanted: fn(&[Token]) -> bool) -> bool {
    site.ctx.prev.lazy.env_and_index().is_some_and(|(env, predicate)| {
        env.kakari.dependents(predicate).chain(predicate.checked_sub(1)).any(|segment| {
            let bunsetsu = &env.segments[segment];
            subject_mark(bunsetsu.function(env.tokens)).is_some() && wanted(bunsetsu.content(env.tokens))
        })
    })
}

fn sahen_dictionary_passive(site: &PassiveSite<'_>) -> PassiveStep {
    match sahen_host_row(site) {
        Some(row) => sahen_form_step(site, row.form),
        None if site.is_suru_bunsetsu && !site.has_honorific_prefix => {
            victim_passive(site, site.stem.text.strip_suffix('하'))
        }
        None => PassiveStep::Pass,
    }
}

fn sahen_form_step(site: &PassiveSite<'_>, form: SahenPassiveForm) -> PassiveStep {
    match form {
        SahenPassiveForm::Lexical(verb) => Stem::from_rule_form(verb, PredKind::Action)
            .map_or(PassiveStep::Pass, |stem| PassiveStep::Resolve(Some(stem))),
        SahenPassiveForm::Dang => suffix_passive_step(site, DANG_PASSIVE_STEM, dang_passive),
        SahenPassiveForm::Bada => suffix_passive_step(site, BADA_PASSIVE_STEM, bada_passive),
        SahenPassiveForm::Doe | SahenPassiveForm::Active if site.is_suru_bunsetsu => {
            PassiveStep::Resolve(None)
        }
        SahenPassiveForm::Doe => PassiveStep::Resolve(attached_stem(DOE_PASSIVE_STEM)),
        SahenPassiveForm::Active => {
            PassiveStep::Resolve(site.ctx.suru_passive.and_then(role_passive_stem))
        }
    }
}

fn suffix_passive_step(
    site: &PassiveSite<'_>,
    standalone: &str,
    over_noun: fn(&Stem, &str) -> Stem,
) -> PassiveStep {
    if !site.is_suru_bunsetsu {
        return PassiveStep::Resolve(attached_stem(standalone));
    }
    match site.stem.text.strip_suffix('하') {
        Some(noun) => PassiveStep::Resolve(Some(over_noun(site.stem, noun))),
        None => PassiveStep::Pass,
    }
}

fn dang_passive(stem: &Stem, noun: &str) -> Stem {
    Stem::layered_text_over(stem, noun, PredKind::Action, Layer::passive_dang())
}

fn bada_passive(stem: &Stem, noun: &str) -> Stem {
    Stem::regular(format!("{noun}{BADA_PASSIVE_STEM}"), PredKind::Action).derived_from(stem)
}

fn victim_passive(site: &PassiveSite<'_>, root: Option<&str>) -> PassiveStep {
    let victim = site
        .content_tokens
        .iter()
        .rev()
        .nth(1)
        .is_some_and(|noun| semantic_class::has_sym(noun.surface.sym(), SemClass::VictimPassive));
    if victim {
        return PassiveStep::Resolve(root.map(|noun| dang_passive(site.stem, noun)));
    }
    PassiveStep::Pass
}

fn result_complement_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let bare_suru = !site.is_suru_bunsetsu
        && !site.has_honorific_prefix
        && site.content_tokens.last().is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"));
    let instrumental_result = site.ctx.scope.result_before == ResultComplement::Instrumental;
    let keeps_object = site
        .ctx
        .prev
        .lazy
        .env_and_index()
        .is_some_and(|(env, predicate)| object_precedes_result(&env, predicate));
    if bare_suru && instrumental_result && !keeps_object && !site.ctx.phrase_stem {
        return PassiveStep::Resolve(Stem::from_rule_form(RESULT_COMPLEMENT_PASSIVE, PredKind::Action));
    }
    PassiveStep::Pass
}

fn suru_without_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let last = site.content_tokens.last();
    if site.is_suru_bunsetsu
        || site.has_honorific_prefix
        || last.is_some_and(|token| {
            token.is(pos::VERB_NON_INDEPENDENT) && semantic_class::has_sym(token.lemma.sym(), SemClass::PcSuruWithoutPassive)
        })
        || (last.is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"))
            && phrase_or_result_suru(site))
    {
        return PassiveStep::Resolve(None);
    }
    PassiveStep::Pass
}

fn phrase_or_result_suru(site: &PassiveSite<'_>) -> bool {
    site.ctx.phrase_stem
        || site.ctx.prev.previous_nominal_to()
        || (site.ctx.prev.previous_ends_ni() && !site.ctx.scope.agent_ni_before)
}

fn kiku_overheard(site: &PassiveSite<'_>) -> PassiveStep {
    let (ctx, function_tokens) = (site.ctx, site.function_tokens);
    if let [verb] = site.content_tokens
        && verb.is(pos::VERB)
        && verb.lemma_untagged() == "聞く"
        && function_tokens.first().is_some_and(|aux| {
            aux.is_passive_aux()
        })
        && (matches!(ctx.pair.kikareru, KikareruReading::Ask | KikareruReading::Overheard)
            || ctx.adnominal_head_content_first_token.is_some_and(|head| {
                semantic_class::has_sym(head.surface.sym(), SemClass::PcKikuOverheard)
                    || (semantic_class::has_sym(head.surface.sym(), SemClass::KotoJiSurface)
                        && function_tokens.get(1).is_some_and(Token::is_ta_aux))
            }))
    {
        return PassiveStep::Resolve(if ctx.pair.kikareru == KikareruReading::Overheard {
            Stem::from_rule_form("들키다", PredKind::Action)
        } else {
            Stem::from_rule_form("질문받다", PredKind::Action)
        });
    }
    PassiveStep::Pass
}

fn miseru_no_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let function_tokens = site.function_tokens;
    if site.content_tokens.last().is_some_and(|token| token.lemma.as_ref() == "見せる")
        && (function_tokens.first().is_some_and(|aux| aux.surface.as_ref() == "られる")
            || function_tokens.get(1).is_some_and(|next| next.is_lemma(pos::AUX_VERB, "ない")))
    {
        return PassiveStep::Resolve(None);
    }
    PassiveStep::Pass
}

fn object_before_no_passive(site: &PassiveSite<'_>) -> PassiveStep {
    if site.ctx.scope.object_before
        && site.content_tokens.last().is_some_and(|token| {
            semantic_class::has_exact_lemma(token, SemClass::DasuMiseruLemma)
                || semantic_class::has(token.lemma_untagged(), SemClass::ObjectSensePassiveVerb)
        })
    {
        return PassiveStep::Resolve(None);
    }
    PassiveStep::Pass
}

fn deceived_thing_no_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let thing_is_patient = site.ctx.scope.object_before || site.ctx.before.thing_ga();
    let deceives = site
        .content_tokens
        .last()
        .is_some_and(|token| semantic_class::has(token.lemma_untagged(), SemClass::PersonDeceivedVerb));
    if thing_is_patient && deceives { PassiveStep::Resolve(None) } else { PassiveStep::Pass }
}

fn sakeru_no_passive(site: &PassiveSite<'_>) -> PassiveStep {
    let ctx = site.ctx;
    if !ctx.scope.passive_agent_before()
        && !ctx.before.agent_near()
        && site.content_tokens.last().is_some_and(|token| token.lemma.as_ref() == "避ける")
    {
        return PassiveStep::Resolve(None);
    }
    PassiveStep::Pass
}

fn nameru_belittled(site: &PassiveSite<'_>) -> PassiveStep {
    let ctx = site.ctx;
    if site.content_tokens.last().is_some_and(|token| semantic_class::has_exact_lemma(token, SemClass::NameruLemma))
        && ((site.function_tokens.get(1).is_some_and(Token::is_ta_aux)
            && ctx
                .adnominal_head_content_first_token
                .is_some_and(|head| semantic_class::has_sym(head.surface.sym(), SemClass::PcNameruBelittled)))
            || ctx.before.belittle_agent())
    {
        return PassiveStep::Resolve(Stem::from_rule_form("얕보이다", PredKind::Action));
    }
    PassiveStep::Pass
}

fn semeru_blamed(site: &PassiveSite<'_>) -> PassiveStep {
    if site.content_tokens.last().is_some_and(|token| token.lemma.as_ref() == "責める")
        && site.ctx.before.blame_object()
    {
        return PassiveStep::Resolve(Stem::from_rule_form("추궁당하다", PredKind::Action));
    }
    PassiveStep::Pass
}
