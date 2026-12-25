use std::borrow::Cow;
use jk_trans_lexicon::korean_predicate_pos;
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use crate::sense_keys::{HIRAKU_EYE_TAG, HIRAKU_OBJECT_TAG};
use crate::teiru_aspect::{self, Aspect, AspectSource};
use crate::token::{ctype, e_row_to_u_row, joined_surface, pos};
use crate::ja_form::{CForm, FormVariant, JaForm};
use super::*;
use crate::sahen_passive::{
    host_subject_reading, SahenPassive, SahenPassiveForm, SahenSubjectReading, BADA_PASSIVE_STEM,
    DANG_PASSIVE_STEM,
};
use crate::transfer::bunsetsu::{
    ends_in_suru_verb_noun, sahen_host_transitivity, sahen_host_passive_form,
};
use crate::transfer::grammar::nominal_chain::role::argument_is_person;
use super::tail_prep::is_kudasai_request_form;
use crate::transfer::rewrite_table::CommonList;
use crate::transfer::decision::{self, DecisionPoint};

pub mod aux_verb;
pub mod compound_prefix;
pub mod humble_offer;
pub mod nominalized_verb;
pub mod paths;
pub mod sahen_active_site;
mod sahen_host;
pub mod sugi_nominal;
pub mod suru_passive_value;

pub use aux_verb::aux_verb_stem;
pub use aux_verb::compound_layer::check as check_compound_layers;
pub use compound_prefix::check as check_compound_prefixes;
pub use humble_offer::check as check_humble_offer;
pub use suru_passive_value::check as check_suru_passive;
pub use compound_prefix::compound_prefix_stem;
use humble_offer::humble_offer_stem;
use nominalized_verb::{
    clause_gloss_stem, is_hada_adjective_gloss, is_native_noun, lacks_hada_verb, nominalized_verb_stem,
    with_hada_suffix,
};
use paths::predicate_stem_paths;
use sahen_active_site::{PredicateClause, listed_active_stem};
use sahen_host::SahenHostTokens;
use suru_passive_value::PassiveFrame;
use sugi_nominal::sugi_nominal_stem;

fn head_has_class(head: &Token, class: SemClass) -> bool {
    semantic_class::has_base(&head.lemma, class)
        || crate::transfer::bunsetsu::continuative_noun_verb(head)
            .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), class))
}

#[derive(Clone, Copy)]
enum HumbleHost {
    Verb,
    Noun,
}

fn humble_level_of(aux: &Token) -> Option<Humble> {
    let formal_surface = aux.surface.starts_with("いたし")
        || aux.surface.starts_with("いたす")
        || aux.surface.starts_with('致');
    match aux.lemma.as_ref() {
        _ if formal_surface && semantic_class::has_exact_lemma(aux, SemClass::SuruAuxLemma) => {
            Some(Humble::Formal)
        }
        "為る" => Some(Humble::Offer),
        "致す" => Some(Humble::Formal),
        _ => None,
    }
}

fn bare_noun_humble_stem(stem: &Stem, noun: &Token, humble: Humble) -> Option<Stem> {
    if humble != Humble::Formal || !noun.is(pos::NOUN) {
        return None;
    }
    let drop_ha = if semantic_class::has_base(&noun.lemma, SemClass::StemRenrakuNounLemma) {
        stem.text.strip_suffix('하')
    } else {
        None
    };
    Some(match drop_ha {
        Some(noun) => {
            let offer = benefactive_layer(benefactive::named::HUMBLE_GO_SURU_NOUN);
            Stem::layered_text_over(stem, noun, PredKind::Action, offer).with_humble(humble)
        }
        None => stem.clone().with_humble(humble),
    })
}

fn humble_host(middle: &[Token]) -> Option<HumbleHost> {
    match middle {
        [head] if head.is(pos::VERB) && head.form.is_stem_continuative() => Some(HumbleHost::Verb),
        [.., head] if head.is(pos::NOUN) => Some(HumbleHost::Noun),
        _ => None,
    }
}

fn humble_stem_after_spaced_benefactive(stem: &Stem) -> Option<Stem> {
    let Some(AuxLayer::Benefactive { base_end }) = stem.aux() else {
        return None;
    };
    Some(Stem::layered_text_over(
        stem,
        &stem.text[..base_end],
        PredKind::Action,
        benefactive_layer(benefactive::named::HUMBLE_GO_SURU_AFTER_JU),
    ))
}

fn go_suru_stem(stem: &Stem) -> Stem {
    Stem::layered(stem, benefactive_layer(benefactive::named::HUMBLE_GO_SURU))
}

fn humble_offering_stem(stem: &Stem, lemma: &str, host: HumbleHost) -> Option<Stem> {
    if stem.outer_is_spaced_benefactive() {
        return humble_stem_after_spaced_benefactive(stem);
    }
    match host {
        HumbleHost::Verb if stem.text.chars().count() > 1 && stem.text.ends_with('주') => {
            let giver = stem.text.strip_suffix('주')?.trim_end();
            Some(Stem::new(format!("{giver} 드리"), PredKind::Action).derived_from(stem))
        }
        HumbleHost::Verb => Some(humble_offer_stem(lemma).unwrap_or_else(|| go_suru_stem(stem))),
        HumbleHost::Noun if semantic_class::has(lemma, SemClass::StemRenrakuNounLemma) => {
            let noun = stem.text.strip_suffix('하')?;
            let offer = benefactive_layer(benefactive::named::HUMBLE_GO_SURU_NOUN);
            Some(Stem::layered_text_over(stem, noun, PredKind::Action, offer))
        }
        HumbleHost::Noun => Some(go_suru_stem(stem)),
    }
}

pub fn humble_give_stem(stem: &Stem) -> Option<Stem> {
    let offered = humble_offering_stem(stem, "", HumbleHost::Verb)?;
    Some(offered.with_humble(Humble::Offer))
}

fn go_prefixed_humble_stem(stem: &Stem, middle: &[Token], humble: Humble) -> Option<Stem> {
    let head = middle.last()?;
    let host = humble_host(middle)?;
    if head_has_class(head, SemClass::HumbleResolveVerb) {
        return Some(stem.clone().with_humble(humble));
    }
    if head_has_class(head, SemClass::SelfDirectedHumble) {
        return None;
    }
    let offered = humble_offering_stem(stem, head.lemma_base(), host)?;
    Some(offered.with_humble(humble))
}

pub fn humble_stem(stem: &Stem, content_tokens: &[Token], function_tokens: &[Token]) -> Option<Stem> {
    let (aux, before) = content_tokens.split_last()?;
    let polite_masu_follows = function_tokens.first().is_some_and(|token| token.is_masu());
    if !polite_masu_follows {
        return None;
    }
    let has_go_prefix = before.first().is_some_and(|token| token.is_go_prefix());
    let middle = if has_go_prefix { &before[1..] } else { before };
    if middle.is_empty() || !aux.is(pos::VERB_NON_INDEPENDENT) || stem.kind != PredKind::Action {
        return None;
    }
    let humble = humble_level_of(aux)?;
    if has_go_prefix {
        go_prefixed_humble_stem(stem, middle, humble)
    } else {
        bare_noun_humble_stem(stem, middle.last()?, humble)
    }
}

fn is_sahen_host(token: &Token) -> bool {
    token.is(pos::NOUN) || is_merged_sahen_suffix(token)
}

fn ends_in_sahen_host(before_verb: &[Token]) -> bool {
    before_verb.last().is_some_and(is_sahen_host) || ends_in_suru_verb_noun(before_verb)
}

fn is_sahen_light_verb(content_tokens: &[Token], light_verb: &str) -> bool {
    content_tokens.split_last().is_some_and(|(last, before_verb)| {
        last.is_lemma(pos::VERB_NON_INDEPENDENT, light_verb) && ends_in_sahen_host(before_verb)
    })
}

pub fn is_suru_content(content_tokens: &[Token]) -> bool {
    is_sahen_light_verb(content_tokens, "為る")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SuruPassive {
    pub stem: &'static str,
    pub attach: bool,
    pub previous_text: Option<&'static str>,
    pub quoted: bool,
    pub drop_previous: bool,
    pub honorific: bool,
    pub host_form: Option<SahenPassive>,
    pub sahen_host: Option<SahenSubjectReading>,
}

impl SuruPassive {
    const fn new(stem: &'static str) -> Self {
        Self {
            stem,
            attach: false,
            previous_text: None,
            quoted: false,
            drop_previous: false,
            honorific: false,
            host_form: None,
            sahen_host: None,
        }
    }
}

pub fn suru_passive_role(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    agent_particle: Option<usize>,
) -> Option<SuruPassive> {
    let segment = segments.get(index)?;
    if segment.kind != BunsetsuKind::Predicate {
        return None;
    }
    let [suru] = segment.content(tokens) else {
        return None;
    };
    if !suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        || !segment
            .function(tokens)
            .first()
            .is_some_and(|aux| aux.is_lemma(pos::AUX_VERB, "れる"))
    {
        return None;
    }
    let previous = segments.get(index.checked_sub(1)?)?;
    if previous.span.end != segment.span.start {
        return None;
    }
    if let Some(symbol) = symbol_before_orphan_to(tokens, segments, index, previous) {
        return suru_passive_value::lookup(PassiveFrame::SymbolTo, symbol)
            .map(|passive| SuruPassive { quoted: true, ..passive });
    }
    if let [only] = previous.content(tokens)
        && previous.function(tokens).is_empty()
        && only.is(pos::ADVERB)
    {
        return suru_passive_value::lookup(PassiveFrame::Adverb, only);
    }
    if previous.kind != BunsetsuKind::Nominal || previous.content.is_empty() {
        return None;
    }
    let content = previous.content(tokens);
    let last = content.last()?;
    match previous.function(tokens) {
        [] => {
            if !is_passive_host_noun(content) {
                return None;
            }
            let host_form = sahen_host_passive_form(content);
            Some(SuruPassive {
                attach: true,
                host_form,
                sahen_host: ends_in_suru_verb_noun(content)
                    .then(|| host_subject_reading(host_form, sahen_host_transitivity(content))),
                ..SuruPassive::new(host_passive_form(last).suffix_stem()?)
            })
        }
        particles
            if !particles.is_empty()
                && particles.iter().all(is_subject_or_focus_particle)
                && is_passive_host_noun(content)
                && (ends_in_suru_verb_noun(content)
                    || semantic_class::has_sym(last.surface.sym(), SemClass::ActionNounWithoutVs)) =>
        {
            focus_particle_passive(content, last, particles)
        }
        [wo] if wo.is_surface(pos::CASE_PARTICLE, "を") && (last.is(pos::NOUN) || last.is(pos::PRONOUN)) => {
            let suffered = object_act_is_suffered(tokens, segments, index, content, agent_particle);
            Some(if suffered { suffered_object_act(content, last) } else { SuruPassive::new("하") })
        }
        [ni] if ni.surface.as_ref() == "に" && (ni.is(pos::CASE_PARTICLE) || ni.is(pos::AUX_VERB)) => {
            match content {
                [only] => match suru_passive_value::lookup(PassiveFrame::Ni, only) {
                    Some(passive) => Some(passive),
                    None if only.is(pos::ADJECTIVAL_NOUN) => Some(SuruPassive::new("되")),
                    None => None,
                },
                _ => None,
            }
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") => {
            suru_passive_value::lookup(PassiveFrame::To, last)
        }
        _ => None,
    }
}

const SUBJECT_LOOKBACK_SEGMENTS: usize = 6;

fn suffered_object_act(content: &[Token], host: &Token) -> SuruPassive {
    if let Some(passive) = suru_passive_value::lookup(PassiveFrame::Wo, host) {
        return passive;
    }
    let row = sahen_host_passive_form(content);
    let form = row.map(|row| row.suffix_form.unwrap_or(row.form));
    let stem = match form {
        Some(SahenPassiveForm::Bada) => BADA_PASSIVE_STEM,
        _ => DANG_PASSIVE_STEM,
    };
    SuruPassive::new(stem)
}

fn object_act_is_suffered(
    tokens: &[Token],
    segments: &[Bunsetsu],
    index: usize,
    object: &[Token],
    agent_particle: Option<usize>,
) -> bool {
    if names_own_body_or_state(object) || is_respectful_act(object) {
        return false;
    }
    let mut speaker_or_agent = agent_particle
        .and_then(|particle| particle.checked_sub(1))
        .is_some_and(|agent| !is_first_person_pronoun(&tokens[agent]));
    let mut thing_subject = false;
    let object_segment = index.saturating_sub(1);
    let earlier = segments[..object_segment].iter().rev().take(SUBJECT_LOOKBACK_SEGMENTS);
    for segment in earlier.take_while(|segment| segment.kind == BunsetsuKind::Nominal) {
        let content = segment.content(tokens);
        let function = segment.function(tokens);
        if function.iter().any(|particle| {
            particle.is(pos::BINDING_PARTICLE) || particle.is_ga_case_particle()
        }) {
            if content.iter().any(is_respectfully_addressed) {
                return false;
            }
            speaker_or_agent |= content.first().is_some_and(is_first_person_pronoun);
            thing_subject |= function.iter().any(Token::is_ga_case_particle)
                && !argument_is_person(content);
        }
        speaker_or_agent |= function.iter().any(|particle| particle.surface.as_ref() == "から")
            && crate::transfer::context::is_agent_noun(content);
    }
    let wished = segments[index].function(tokens).iter().any(|aux| aux.is_lemma(pos::AUX_VERB, "たい"));
    speaker_or_agent
        || wished
        || (!thing_subject
            && is_act_upon_a_person(object)
            && !asks_politely(&tokens[segments[index].span.start..])
            && !remarks_on_someone(&segments[index], tokens)
            && !has_honorific_person_head(tokens, segments, index))
}

fn remarks_on_someone(predicate: &Bunsetsu, tokens: &[Token]) -> bool {
    matches!(
        predicate.function(tokens),
        [voice, particle, ..]
            if voice.form.function.ends_clause() && particle.is(pos::FINAL_PARTICLE)
    )
}

const HARMFUL_TREATMENT_CODES: [&str; 2] = ["1.3680.07", "1.3683"];

fn is_act_upon_a_person(object: &[Token]) -> bool {
    let Some(host) = object.last() else {
        return false;
    };
    suru_passive_value::lookup(PassiveFrame::Wo, host).is_some()
        || sahen_host_passive_form(object).is_some_and(SahenPassive::is_received)
        || semantic_class::has_sym(host.surface.sym(), SemClass::VictimPassive)
        || crate::noun_facet::token_wlsp_codes(object, object.len() - 1)
            .any(|code| HARMFUL_TREATMENT_CODES.iter().any(|group| code.starts_with(group)))
}

pub(super) fn asks_politely(rest: &[Token]) -> bool {
    let sentence = rest.split_inclusive(|token| token.is(pos::PERIOD)).next().unwrap_or_default();
    let polite =
        sentence.iter().any(|token| token.is_lemma(pos::AUX_VERB, "ます") || token.is_desu_aux());
    polite
        && sentence
            .iter()
            .any(|token| token.is_question_mark() || token.is_lemma(pos::FINAL_PARTICLE, "か"))
}

fn has_honorific_person_head(tokens: &[Token], segments: &[Bunsetsu], index: usize) -> bool {
    segments
        .get(index + 1)
        .and_then(|head| head.content(tokens).first())
        .is_some_and(|noun| noun.surface.starts_with('方'))
}

fn is_first_person_pronoun(token: &Token) -> bool {
    token.is(pos::PRONOUN)
        && semantic_class::has_sym(token.surface.sym(), SemClass::PlanFirstPersonSurface)
}

pub(super) fn is_respectfully_addressed(token: &Token) -> bool {
    semantic_class::is_honored_title(token)
        || semantic_class::has_sym(token.surface.sym(), SemClass::RespectfulListener)
}

pub(super) fn names_own_body_or_state(object: &[Token]) -> bool {
    object.last().is_some_and(|noun| {
        semantic_class::has_sym(noun.surface.sym(), SemClass::OwnStateNoun)
            || crate::noun_class::token_noun_classes(noun)
                .contains(&crate::noun_class::NounClass::Body)
    })
}

fn is_respectful_act(object: &[Token]) -> bool {
    object.first().is_some_and(|first| first.is(pos::PREFIX))
        || (sahen_host_transitivity(object) == Some(crate::verb_transitivity::Transitivity::Intransitive)
            && sahen_host_passive_form(object).is_none())
}

fn is_passive_host_noun(content: &[Token]) -> bool {
    let Some(last) = content.last() else {
        return false;
    };
    let noun = (last.is(pos::NOUN)
        && !last.is(pos::NOUN_PROPER)
        && !last.is(pos::NOUN_NUMERAL)
        && !last.is(pos::ADVERBIAL_CAPABLE)
        && !last.is(pos::COUNTER)
        && !last.is_koto_noun())
        || (last.is(pos::SUFFIX_NOMINAL) && last.surface.as_ref() == "化");
    noun && !content.first().is_some_and(|first| first.is(pos::PREFIX))
}

fn focus_particle_passive(content: &[Token], host: &Token, particles: &[Token]) -> Option<SuruPassive> {
    let row = sahen_host_passive_form(content);
    let sahen_host = Some(host_subject_reading(row, sahen_host_transitivity(content)));
    let subject_marked = particles.iter().any(Token::is_ga_case_particle);
    let Some(row) = row else {
        let form = host_passive_form(host).for_host_particle(subject_marked);
        return Some(SuruPassive { sahen_host, ..SuruPassive::new(form.suffix_stem()?) });
    };
    let suffix_form = row.suffix_form?.for_host_particle(subject_marked);
    let host_form = (Some(row.form) == Some(suffix_form)).then_some(row);
    Some(SuruPassive { host_form, sahen_host, ..SuruPassive::new(suffix_form.suffix_stem()?) })
}

fn host_passive_form(host: &Token) -> SahenPassiveForm {
    if semantic_class::has_sym(host.surface.sym(), SemClass::VictimPassive) {
        SahenPassiveForm::Dang
    } else {
        SahenPassiveForm::Doe
    }
}

fn is_subject_or_focus_particle(particle: &Token) -> bool {
    particle.is(pos::BINDING_PARTICLE)
        || particle.is(pos::ADVERBIAL_PARTICLE)
        || particle.is_ga_case_particle()
}

fn symbol_before_orphan_to<'a>(
    tokens: &'a [Token],
    segments: &[Bunsetsu],
    index: usize,
    orphan_to: &Bunsetsu,
) -> Option<&'a Token> {
    let quote = segments.get(index.checked_sub(2)?)?;
    let is_orphan_to = orphan_to.rule_id == SegRule::OrphanFunction
        && matches!(orphan_to.content(tokens), [to] if to.is_surface(pos::CASE_PARTICLE, "と"));
    if !is_orphan_to || quote.kind != BunsetsuKind::Symbol {
        return None;
    }
    tokens.get(quote.span.end.checked_sub(1)?)
}

pub fn sahen_collocation_passive_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function_tokens: &[Token],
) -> Option<Stem> {
    let [noun, suru] = content_tokens else {
        return None;
    };
    if !noun.is(pos::NOUN) || !suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") {
        return None;
    }
    let aux = function_tokens.first()?;
    if !aux.is_passive_aux() {
        return None;
    }
    let hit =
        dictionary.collocation(
            &[noun.surface.as_ref(), noun.lemma_base()],
            "-",
            &["為る"],
            CollocCondSet::NONE,
        )?;
    let phrase = hit.voice_phrases.get(crate::dictionary::CollocationVoice::Passive)?;
    Stem::from_dictionary_form(phrase, PredKind::Action)
}

pub fn is_hear_past(tokens: &[Token], bunsetsu: &Bunsetsu, content: &[Token]) -> bool {
    let [only] = content else {
        return false;
    };
    if !only.is_lemma(pos::VERB, "聞く") || !only.surface.starts_with('聞') {
        return false;
    }
    let before = &tokens[..bunsetsu.content.start];
    let function = bunsetsu.function(tokens);
    let Some(prefix) = progressive_prefix_len(function, 0) else {
        return false;
    };
    if starts_with_negation(&function[prefix..]) {
        return false;
    }
    let from_before = before
        .iter()
        .rev()
        .take_while(|token| !token.is(pos::PERIOD))
        .collect::<Vec<_>>()
        .windows(2)
        .any(|pair| {
            let (later, earlier) = (pair[0], pair[1]);
            later.is_surface(pos::CASE_PARTICLE, "から")
                && (earlier.is(pos::NOUN) || earlier.is(pos::SUFFIX) || earlier.is(pos::PRONOUN))
        });
    let after_nanika = matches!(before, [.., nani, ka]
        if nani.is_lemma(pos::PRONOUN, "何") && ka.is_surface(pos::PARTICLE, "か"));
    from_before || after_nanika
}

pub fn hear_past_function_of(function: &[Token]) -> Option<Vec<Token>> {
    let prefix = progressive_prefix_len(function, 0)?;
    let last = &function[prefix - 1];
    let rest = &function[prefix..];
    if rest.first().is_some_and(Token::is_ta_aux) {
        return Some(rest.to_vec());
    }
    if !last.form.function.ends_clause() {
        return None;
    }
    let ta = Token {
        surface: "た".into(),
        lemma: "た".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-タ"),
        form: last.form,
        kana: "タ".into(),
        ..Token::default()
    };
    let mut replaced = vec![ta];
    replaced.extend_from_slice(rest);
    Some(replaced)
}

pub fn hiraku_stem(content: &[Token], span: (usize, usize)) -> Option<Stem> {
    let [only] = content else {
        return None;
    };
    let is_hiraku = only.is(pos::VERB) && only.lemma_untagged() == "開く";
    if !only.is(pos::VERB)
        || !semantic_class::has_untagged(&only.lemma, SemClass::StemHirakuLemma)
    {
        return None;
    }
    let eye_object = only.lemma.as_str().ends_with(HIRAKU_EYE_TAG);
    let object_active = is_hiraku && only.lemma.as_str().ends_with(HIRAKU_OBJECT_TAG);
    let dictionary_choice = if is_hiraku {
        decision::HIRAKU_YEOLLIDA
    } else {
        decision::HIRAKU_YEOLDA
    };
    let (rule_choice, rule) = if eye_object {
        (decision::HIRAKU_TTEUDA, "eye_object")
    } else if object_active {
        (decision::HIRAKU_YEOLDA, "object_active")
    } else {
        (dictionary_choice, "dictionary")
    };
    let chosen = decision::settle(DecisionPoint::Hiraku, span.0, span.1, rule_choice, rule);
    match chosen {
        _ if chosen == dictionary_choice && !eye_object && !object_active => None,
        decision::HIRAKU_TTEUDA => Stem::from_rule_form("뜨다", PredKind::Action),
        decision::HIRAKU_YEOLDA => Some(Stem::new("열", PredKind::Action)),
        _ => Stem::from_rule_form("열리다", PredKind::Action),
    }
}

pub fn ki_tsuku_stem(
    content: &[Token],
    ki_idiom: Option<KiIdiom>,
    stem: Stem,
    span: (usize, usize),
) -> Stem {
    let (rule_choice, rule) = match (ki_idiom, content) {
        (Some(KiIdiom::Wake), _) => (decision::KI_CHARIDA, "idiom_condition"),
        (Some(KiIdiom::Notice), _) => (decision::KI_ALACHAERIDA, "idiom_default"),
        (None, [only]) if only.is(pos::VERB) && only.lemma.as_ref() == "気付く" => {
            let choice = if stem.text.starts_with("눈치채") {
                decision::KI_NUNCHICHAEDA
            } else {
                decision::KI_KKAEDATDA
            };
            (choice, "dictionary")
        }
        _ => return stem,
    };
    let chosen = decision::settle(DecisionPoint::KiTsuku, span.0, span.1, rule_choice, rule);
    if chosen == rule_choice {
        return stem;
    }
    DecisionPoint::KiTsuku
        .candidate(chosen)
        .and_then(|candidate| Stem::from_dictionary_form(candidate.korean, PredKind::Action))
        .unwrap_or(stem)
}

pub fn omoidasu_transitive(content: &[Token], function: &[Token], object_before: bool) -> bool {
    let [only] = content else {
        return false;
    };
    let governs_object = only.conjugation_type.is(ctype::GODAN) || only.mark.object_potential;
    if !only.is_lemma(pos::VERB, "思い出す") || !governs_object {
        return false;
    }
    let first = function.first();
    if first.is_some_and(|aux| aux.is_lemma(pos::AUX_VERB, "れる")) {
        return false;
    }
    let causative = first.is_some_and(|aux| aux.has_causative_lemma());
    let volitional_quote = only.form.is(JaForm::Volitional)
        && first.is_some_and(|aux| aux.is_surface(pos::CASE_PARTICLE, "と"));
    let benefactive_te = first.is_some_and(Token::is_te_de)
        && function.iter().skip(1).any(|token| {
            semantic_class::has_sym(token.lemma.sym(), SemClass::PcOmoidasuTransitive)
        });
    causative || object_before || volitional_quote || benefactive_te
}

pub fn is_sahen_resultative_content(content_tokens: &[Token]) -> bool {
    teiru_aspect::is_light_verb_compound_of_class(content_tokens, SemClass::SahenResultative)
}

fn lexical_source(content_tokens: &[Token], wanted: Aspect) -> Option<AspectSource> {
    teiru_aspect::resolve(content_tokens)
        .filter(|&(aspect, _)| aspect == wanted)
        .map(|(_, source)| source)
}

pub fn progressive_past_source(content_tokens: &[Token]) -> Option<AspectSource> {
    lexical_source(content_tokens, Aspect::Completed)
}

pub fn is_progressive_past_content(content_tokens: &[Token]) -> bool {
    progressive_past_source(content_tokens).is_some()
}

pub fn progressive_result_state_source(content_tokens: &[Token]) -> Option<AspectSource> {
    lexical_source(content_tokens, Aspect::Resultative)
}

pub fn is_progressive_result_state_content(content_tokens: &[Token]) -> bool {
    progressive_result_state_source(content_tokens).is_some()
}

pub fn is_curated_aspect_content(content_tokens: &[Token]) -> bool {
    teiru_aspect::resolve(content_tokens).is_some_and(|(_, source)| source.is_curated())
}

pub fn is_passive_result_state_content(content_tokens: &[Token]) -> bool {
    content_tokens.last().is_some_and(|token| {
        token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::PassiveResultState)
    })
}

pub fn is_passive_result_compound_content(content_tokens: &[Token]) -> bool {
    content_tokens.last().is_some_and(|token| {
        let key = teiru_aspect::lexical_key(token);
        token.is(pos::VERB)
            && semantic_class::ends_with_class(key, SemClass::PassiveResultCompoundTail)
    })
}

pub fn is_progressive_present_content(content_tokens: &[Token]) -> bool {
    content_tokens.last().is_some_and(|token| {
        token.is(pos::VERB)
            && semantic_class::has_sym(token.lemma.sym(), SemClass::ProgressivePresentState)
    })
}

pub fn is_progressive_stative_content(content_tokens: &[Token]) -> bool {
    let Some(last) = content_tokens.last() else {
        return false;
    };
    if last.is(pos::VERB) && semantic_class::has_sym(last.lemma.sym(), SemClass::ProgressiveStative) {
        return true;
    }
    teiru_aspect::is_light_verb_compound_of_class(content_tokens, SemClass::ProgressiveStative)
}

pub fn is_korean_adjective_stative(content_tokens: &[Token], stem: &Stem) -> bool {
    stem.korean_kind() == PredKind::Descriptive && !is_progressive_present_content(content_tokens)
}

pub fn is_naru_content(content_tokens: &[Token]) -> bool {
    content_tokens
        .last()
        .is_some_and(|token| token.is(pos::VERB) && token.lemma.as_ref() == "成る")
}

pub const DOU_NARU_STEM: &str = "된 거";

pub fn is_dou_naru(content_tokens: &[Token], previous_content_last: Option<&Token>) -> bool {
    matches!(content_tokens, [only] if only.is(pos::VERB) && only.lemma.as_ref() == "成る")
        && previous_content_last.is_some_and(|token| token.is_lemma(pos::ADVERB, "どう"))
}

pub fn is_dekiru_content(content_tokens: &[Token]) -> bool {
    is_sahen_light_verb(content_tokens, "出来る")
}

pub const ACTIVE_SURU_SUFFIX: &str = "하";
pub const BECOMING_SURU_SUFFIX: &str = "되";
const SAHEN_VERB_POS: &str = "動詞-サ変";
const PLAIN_VERB_POS: &str = "動詞";
const HADA_ENDING: &str = "하다";

fn sahen_dictionary_verb_pos(
    dictionary: &Dictionary,
    surface: &str,
    last: &Token,
    noun_text: &str,
) -> Option<&'static str> {
    if dictionary.has_exact_pos_entry(surface, SAHEN_VERB_POS) {
        return Some(SAHEN_VERB_POS);
    }
    let replaces_hada_gloss = dictionary.has_exact_pos_entry(surface, PLAIN_VERB_POS)
        && lacks_hada_verb(last, noun_text)
        && (is_native_noun(last) || recovered_gloss_stem(last, noun_text).is_none());
    replaces_hada_gloss.then_some(PLAIN_VERB_POS)
}

fn is_hada_form_of(verb_gloss: &str, noun_text: &str) -> bool {
    verb_gloss.strip_suffix(HADA_ENDING) == Some(noun_text)
}

fn sahen_dictionary_verb_stem(
    dictionary: &Dictionary,
    host: &SahenHostTokens<'_>,
    noun_text: &str,
    voice: VoiceTail,
) -> Option<Stem> {
    let last = host.bare().last()?;
    host.row_keys(voice).find_map(|surface| {
        let pos = sahen_dictionary_verb_pos(dictionary, &surface, last, noun_text)?;
        let entry = dictionary
            .lookup(&surface, pos)
            .and_then(|entry| accept_content_entry(entry, &surface))
            .filter(|entry| !is_unusable_predicate_entry(*entry, PredKind::Action))
            .filter(|entry| pos == SAHEN_VERB_POS || !is_hada_form_of(entry.korean, noun_text))?;
        let stem = Stem::from_entry(entry, PredKind::Action)?;
        Some(stem.with_source(surface, LexVia::Dictionary))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VoiceTail {
    Absent,
    Follows,
}

impl VoiceTail {
    pub fn of(function_tokens: &[Token]) -> Self {
        let follows = function_tokens
            .iter()
            .any(|token| token.is_passive_aux() || token.is_causative_aux());
        if follows { Self::Follows } else { Self::Absent }
    }
}

#[derive(Clone, Copy)]
pub enum StemRole<'a> {
    Predicate(PredicateClause<'a>),
    Base,
}

fn reads_as_korean_adjective(
    role: StemRole<'_>,
    voice: VoiceTail,
    kind: PredKind,
    korean_is_adjective: impl FnOnce() -> bool,
) -> bool {
    matches!(role, StemRole::Predicate(_))
        && voice == VoiceTail::Absent
        && kind == PredKind::Action
        && korean_is_adjective()
}

pub fn dictionary_reads_as_korean_adjective(
    role: StemRole<'_>,
    voice: VoiceTail,
    kind: PredKind,
    entry: EntryRef<'_>,
) -> bool {
    !entry.conj.is_finished()
        && reads_as_korean_adjective(role, voice, kind, || {
            korean_predicate_pos::reads_as_adjective(entry.korean)
        })
}

fn sahen_lexical_verb_stem(
    dictionary: &Dictionary,
    host: &SahenHostTokens<'_>,
    noun_text: &str,
    voice: VoiceTail,
) -> Option<Stem> {
    sahen_dictionary_verb_stem(dictionary, host, noun_text, voice).or_else(|| {
        let noun = host.bare().last().filter(|_| voice == VoiceTail::Absent)?;
        nominalized_verb_stem(dictionary, noun, noun_text)
            .or_else(|| recovered_gloss_stem(noun, noun_text))
    })
}

pub fn noun_does_as_own_verb(dictionary: &Dictionary, noun: &Token) -> bool {
    let noun = std::slice::from_ref(noun);
    let Some(noun_text) = join_nominal_words(&translate_content_words(dictionary, noun)) else {
        return false;
    };
    let host = SahenHostTokens::unsplit(noun);
    sahen_lexical_verb_stem(dictionary, &host, &noun_text, VoiceTail::Absent)
        .is_some_and(|stem| !stem.text.ends_with(ACTIVE_SURU_SUFFIX))
}

fn recovered_gloss_stem(noun: &Token, noun_text: &str) -> Option<Stem> {
    if !noun.is(pos::NOUN) {
        return None;
    }
    let predicate = crate::gloss_predicate::recovered(noun_text)
        .filter(|predicate| !crate::gloss_shape::is_noun_copula(&predicate.dictionary_form))?;
    let stem = Stem::from_dictionary_form(&predicate.dictionary_form, predicate.kind)?;
    Some(stem.with_source(noun.lemma.clone(), LexVia::Dictionary))
}

fn adverb_led_verb_stem(
    dictionary: &Dictionary,
    noun_tokens: &[Token],
    voice: VoiceTail,
) -> Option<Stem> {
    let (head, adverbs) = noun_tokens.split_last()?;
    let is_adverbial = |token: &Token| token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE);
    if adverbs.is_empty() || !adverbs.iter().all(is_adverbial) {
        return None;
    }
    let head = std::slice::from_ref(head);
    let head_text = join_nominal_words(&translate_content_words(dictionary, head))?;
    let host = SahenHostTokens::unsplit(head);
    let verb = sahen_dictionary_verb_stem(dictionary, &host, &head_text, voice)?;
    let led = join_nominal_words(&translate_content_words(dictionary, adverbs))?;
    Some(verb.with_prefix(&format!("{led} ")))
}

fn adjective_nominalized_by_sa_stem(dictionary: &Dictionary, content_tokens: &[Token]) -> Option<Stem> {
    let [adjective, sa] = content_tokens else {
        return None;
    };
    if !adjective.is(pos::ADJECTIVE) || !sa.is_surface(pos::SUFFIX_NOMINAL, "さ") {
        return None;
    }
    predicate_stem(dictionary, std::slice::from_ref(adjective), &mut Vec::new())
}

pub fn predicative_host_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    noun_text: &str,
) -> Option<Stem> {
    if let Some(stem) = adjective_nominalized_by_sa_stem(dictionary, content_tokens) {
        return Some(stem);
    }
    let head = content_tokens.last()?;
    let host = SahenHostTokens::unsplit(content_tokens);
    head.is(pos::NOUN).then(|| {
        let row = sahen_dictionary_verb_stem(dictionary, &host, noun_text, VoiceTail::Absent);
        row.unwrap_or_else(|| {
            let kind = if is_hada_adjective_gloss(head, noun_text) {
                PredKind::Descriptive
            } else {
                PredKind::Action
            };
            sahen_constructed_stem(head, noun_text, ACTIVE_SURU_SUFFIX, kind)
        })
    })
}

fn sahen_constructed_stem(
    host: &Token,
    noun_text: &str,
    verb_suffix: &str,
    kind: PredKind,
) -> Stem {
    Stem::regular(with_hada_suffix(host, noun_text, verb_suffix), kind)
}

pub fn sahen_verb_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    unknown_words: &mut Vec<String>,
    verb_suffix: &str,
    kind: PredKind,
    voice: VoiceTail,
    role: StemRole<'_>,
) -> Option<Stem> {
    let before_verb = &content_tokens[..content_tokens.len() - 1];
    let host = SahenHostTokens::split(before_verb);
    let noun_tokens = host.bare();
    let last_raw_token = noun_tokens.last()?;
    if !ends_in_sahen_host(noun_tokens) {
        return None;
    }
    let named_tokens = host.listed_phrase(dictionary).unwrap_or(noun_tokens);
    let words = translate_content_words(dictionary, named_tokens);
    let (last, leading) = words.split_last()?;
    if last.unknown {
        return None;
    }
    let unknown = leading.iter().filter(|word| word.unknown).map(|word| word.korean.clone());
    unknown_words.extend(unknown);
    let noun_text = join_nominal_words(&words).unwrap_or_default();
    if kind == PredKind::Action
        && verb_suffix == ACTIVE_SURU_SUFFIX
        && let Some(verb) = sahen_lexical_verb_stem(dictionary, &host, &noun_text, voice)
            .or_else(|| adverb_led_verb_stem(dictionary, noun_tokens, voice))
    {
        return Some(verb);
    }
    if kind == PredKind::Existence {
        let host_text = join_nominal_words(&translate_content_words(dictionary, before_verb))
            .unwrap_or_else(|| noun_text.clone());
        if let Some(verb) = sahen_lexical_verb_stem(dictionary, &host, &host_text, voice) {
            return Some(sahen_potential_stem(&verb));
        }
    }
    if kind == PredKind::Action
        && verb_suffix == ACTIVE_SURU_SUFFIX
        && voice == VoiceTail::Absent
        && let StemRole::Predicate(site) = role
        && let Some(verb) =
            listed_active_stem(site, noun_tokens, content_tokens.last()?, &noun_text)
    {
        return Some(verb);
    }
    let object_in_sentence =
        matches!(role, StemRole::Predicate(site) if site.ctx.scope.object_before);
    if voice == VoiceTail::Absent
        && (kind == PredKind::Existence || verb_suffix == ACTIVE_SURU_SUFFIX)
        && let Some(verb) = clause_gloss_stem(&noun_text, object_in_sentence)
    {
        let potential = kind == PredKind::Existence;
        return Some(if potential { sahen_potential_stem(&verb) } else { verb });
    }
    let is_dekiru = kind == PredKind::Existence;
    let kind = if verb_suffix == ACTIVE_SURU_SUFFIX
        && reads_as_korean_adjective(role, voice, kind, || {
            is_hada_adjective_gloss(last_raw_token, &noun_text)
        })
    {
        PredKind::Descriptive
    } else {
        kind
    };
    let stem = sahen_constructed_stem(last_raw_token, &noun_text, verb_suffix, kind);
    Some(if is_dekiru {
        stem.marked(PredOp::Potential { sahen: true })
    } else {
        stem
    })
}

pub fn joined_verb_lead(content: &[Token]) -> Option<&Token> {
    let [.., lead, verb] = content else {
        return None;
    };
    (lead.is(pos::VERB) && lead.form.is_stem_continuative() && verb.is(pos::VERB)).then_some(lead)
}

pub fn is_compound_aux_lemma(lemma: &str) -> bool {
    is_compound_verb_aux_lemma(lemma) || semantic_class::has(lemma, SemClass::HonorificAuxVerb)
}

fn potential_stem_marked(base: &Stem, op: PredOp) -> Stem {
    let layer = ability_layer(ability::named::CAN_PLAIN).with_pred(op);
    Stem::layered_regular(base, layer).inherit_source(base)
}

pub fn potential_stem(base: &Stem) -> Stem {
    potential_stem_marked(base, PredOp::Potential { sahen: false })
}

pub fn sahen_potential_stem(base: &Stem) -> Stem {
    potential_stem_marked(base, PredOp::Potential { sahen: true })
}

pub fn prohibit_stem(base: &Stem) -> Stem {
    Stem::layered_regular(base, Layer::mal())
}

const TERMINAL_ENDINGS: [char; 1] = ['る'];
const CONTRACTED_TERMINAL_ENDINGS: [char; 2] = ['る', 'ん'];
const TERMINAL_KANA_ENDINGS: [char; 2] = ['ル', 'ン'];

fn terminal_endings(form: CForm) -> &'static [char] {
    if form.variant == FormVariant::Hatsuonbin {
        &TERMINAL_ENDINGS
    } else {
        &CONTRACTED_TERMINAL_ENDINGS
    }
}

pub fn is_ra_dropped_potential(token: &Token) -> bool {
    let lemma = token.lemma_untagged();
    token.conjugation_type.is(ctype::SHIMO_ICHIDAN_RA)
        && !lemma.ends_with("れる")
        && lemma.ends_with('る')
        && crate::transfer::lexicon::is_e_row_ichidan_lemma(lemma)
}

pub const ABILITY_KOREAN: &str = "수 있";

fn shared_bytes(left: impl Iterator<Item = char>, right: impl Iterator<Item = char>) -> usize {
    left.zip(right).take_while(|(l, r)| l == r).map(|(l, _)| l.len_utf8()).sum()
}

fn differs_in_kana_only(surface: &str, lemma: &str) -> bool {
    let head = shared_bytes(surface.chars(), lemma.chars());
    let (surface, lemma) = (&surface[head..], &lemma[head..]);
    let tail = shared_bytes(surface.chars().rev(), lemma.chars().rev());
    [&surface[..surface.len() - tail], &lemma[..lemma.len() - tail]].iter().all(|part| {
        !part.is_empty() && part.chars().all(|c| ('\u{3040}'..='\u{30ff}').contains(&c))
    })
}

fn sense_tells_ability(token: &Token) -> bool {
    token.lemma.tail_kind() == crate::lemma::TailKind::Sense
        && token.chosen_sense().is_none()
        && token.lemma.sense_tail().contains(ABILITY_KOREAN)
}

pub fn godan_potential_core(token: &Token) -> Option<&str> {
    if (!token.is(pos::VERB) && !token.is_lemma(pos::SUFFIX_VERBAL, "がる"))
        || (token.lemma_untagged() == "行く"
            && token.surface.starts_with('い')
            && !token.mark.repeated_potential)
        || !token.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        || sense_tells_ability(token)
        || token.form.is(JaForm::Imperative)
    {
        return None;
    }
    let form = token.form;
    let surface = token.surface.as_ref();
    let surface_core = if form.is(JaForm::Terminal) || form.is(JaForm::Adnominal) {
        match surface.strip_suffix(terminal_endings(form)) {
            Some(stripped) if !stripped.is_empty() => stripped,
            _ => return None,
        }
    } else if form.is(JaForm::Conditional) {
        match surface.strip_suffix('れ') {
            Some(stripped) if !stripped.is_empty() => stripped,
            _ => return None,
        }
    } else {
        surface
    };
    let lemma = token.lemma.untagged_without_gloss();
    let (Some(surface_last), Some(lemma_last)) =
        (surface_core.chars().next_back(), lemma.chars().next_back())
    else {
        return None;
    };
    if e_row_to_u_row(surface_last) != Some(lemma_last) {
        return None;
    }
    let surface_init = &surface_core[..surface_core.len() - surface_last.len_utf8()];
    let lemma_init = &lemma[..lemma.len() - lemma_last.len_utf8()];
    if surface_init != lemma_init {
        let surface_stripped = surface_core.len() != surface.len();
        let kana_core = if surface_stripped {
            token.kana.strip_suffix(TERMINAL_KANA_ENDINGS).unwrap_or("")
        } else {
            token.kana.as_ref()
        };
        const HIRAGANA_TO_KATAKANA: u32 = 0x60;
        let kana_of_surface_last = char::from_u32(surface_last as u32 + HIRAGANA_TO_KATAKANA);
        let lemma_is_ichidan_itself = lemma_last == 'る' && lemma_init.ends_with('れ');
        if lemma_is_ichidan_itself
            || differs_in_kana_only(surface_init, lemma_init)
            || kana_core.chars().last().is_none()
            || kana_core.chars().last() != kana_of_surface_last
        {
            return None;
        }
    }
    Some(surface_core)
}

pub fn is_godan_potential(token: &Token) -> bool {
    godan_potential_core(token).is_some()
}

pub fn phrase_takes_potential(phrase: &Stem, content_tokens: &[Token]) -> bool {
    phrase.text != "엿보이"
        && !NON_VOLITIONAL_NARU_STEMS.contains(&phrase.text.as_str())
        && content_tokens.last().is_some_and(is_godan_potential)
}

pub const NON_VOLITIONAL_NARU_STEMS: [&str; 2] = ["생각나", "기억나"];

pub fn is_unusable_predicate_entry(entry: EntryRef<'_>, kind: PredKind) -> bool {
    let shape = entry.shape;
    if entry.conj.is_finished() {
        return shape.has(GlossShape::EMPTY) || shape.has(GlossShape::PUNCT);
    }
    shape.has(GlossShape::EMPTY)
        || !shape.has(GlossShape::PREDICATE)
        || shape.has(GlossShape::PUNCT)
        || (shape.has(GlossShape::HAS_SPACE)
            && !gloss_shape::is_inflectable_phrase(entry.korean, kind))
}

pub fn has_godan_potential_base(dictionary: &Dictionary, token: &Token) -> bool {
    if !is_godan_potential(token) || godan_potential_dictionary_override(dictionary, token).is_some()
    {
        return false;
    }
    let Some(entry) = peek_content_word(dictionary, token) else {
        return false;
    };
    if is_unusable_predicate_entry(entry, PredKind::Action) {
        return false;
    }
    Stem::from_entry(entry, PredKind::Action)
        .is_some_and(|stem| !NON_VOLITIONAL_NARU_STEMS.contains(&stem.text.as_str()))
}

pub fn godan_potential_dictionary_override<'d>(
    dictionary: &'d Dictionary,
    token: &Token,
) -> Option<crate::dictionary::EntryRef<'d>> {
    if token.lemma.gloss().is_some()
        || token.mark.repeated_potential
        || token.mark.object_potential
        || semantic_class::has_sym(token.lemma.sym(), SemClass::PlainPotentialVerb)
    {
        return None;
    }
    let core = godan_potential_core(token)?;
    let respelled_in_kana = core.chars().count() != token.lemma.sense_free().chars().count();
    if respelled_in_kana {
        return None;
    }
    let candidate = format!("{core}る");
    dictionary
        .lookup(&candidate, &token.pos)
        .and_then(|entry| accept_content_entry(entry, &token.surface))
}

pub fn itadaku_stem(aux: &Token, base_stem: &Stem) -> Stem {
    let is_potential = aux.conjugation_type.is(ctype::SHIMO_ICHIDAN) && !aux.form.is_plain(JaForm::Conditional);
    if is_potential {
        let with_si = Stem::layered_regular(base_stem, Layer::honorific(Join::Eu, "으시"));
        potential_stem(&with_si)
    } else {
        honorific_give_stem(base_stem)
    }
}

pub fn honorific_give_stem(base: &Stem) -> Stem {
    if base.outer_is_benefactive() {
        return honorific_si_stem(base).inherit_source(base);
    }
    let given = benefactive_layer(benefactive::named::HONORIFIC_TE_KUDASARU);
    Stem::layered(base, given).inherit_source(base)
}

pub fn honorific_si_stem(base: &Stem) -> Stem {
    Stem::layered_regular(base, Layer::honorific(Join::Eu, "으시")).as_honorific_si()
}

pub fn dasu_potential_compound_stem(dictionary: &Dictionary, content_tokens: &[Token]) -> Option<Stem> {
    let (aux, base_tokens) = content_tokens.split_last()?;
    let base = base_tokens.last()?;
    if !aux.is(pos::VERB_NON_INDEPENDENT)
        || aux.lemma.as_ref() != "出す"
        || aux.conjugation_type.is(ctype::GODAN)
        || !base.is(pos::VERB)
        || !base.form.is_stem_continuative()
    {
        return None;
    }
    let base_surface = joined_surface(base_tokens);
    let compound_surface = format!("{base_surface}出す");
    let compound_entry = dictionary
        .lookup(&compound_surface, &base.pos)
        .and_then(|entry| accept_content_entry(entry, &compound_surface))
        .filter(|entry| entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT));
    if let Some(entry) = compound_entry {
        return Stem::from_entry(entry, PredKind::Action);
    }
    let v1_entry = realize_content_word(dictionary, base)?;
    if is_unusable_predicate_entry(v1_entry, PredKind::Action) {
        return None;
    }
    let v1 = Stem::from_entry(v1_entry, PredKind::Action)?;
    if v1.text.ends_with('내') {
        return Some(v1);
    }
    Some(Stem::layered_regular(&v1, Layer::phrase(Join::A, " 내", PredKind::Action)))
}

pub(super) fn mark_lexical_negation(stem: Stem) -> Stem {
    let base = stem.clone();
    stem.marked_on(&base, PredOp::Negate(NegKind::Existence))
}

pub fn honorific_noun_stem(
    dictionary: &Dictionary,
    base: &Token,
    aux: &Token,
    aux_lemma: &str,
    is_goran: bool,
    function: &[Token],
) -> Option<Stem> {
    let is_enryo_kudasai = aux_lemma == "下さる" && base.is_lemma(pos::NOUN, "遠慮");
    let base_stem = if is_goran {
        Stem::new("보", PredKind::Action)
    } else if is_enryo_kudasai {
        Stem::new("삼가", PredKind::Action)
    } else {
        let entry = realize_content_word(dictionary, base)?;
        if entry.shape.has(GlossShape::EMPTY)
            || entry.shape.has(GlossShape::PREDICATE)
            || !entry.shape.has(GlossShape::HANGUL)
            || entry.shape.has(GlossShape::PUNCT)
        {
            return None;
        }
        Stem::new(format!("{}하", entry.korean), PredKind::Action)
    };
    Some(match aux_lemma {
        "下さる" if is_goran && is_kudasai_request_form(aux, function) => base_stem,
        "下さる" => honorific_give_stem(&base_stem),
        _ if is_goran && semantic_class::has(aux_lemma, SemClass::StemKudasaruNaruLemma) => {
            honorific_si_stem(&base_stem)
        }
        "頂く" => itadaku_stem(aux, &base_stem),
        _ => return None,
    })
}

pub fn honorific_si_base_stem(dictionary: &Dictionary, verb: &Token) -> Option<Stem> {
    let entry = realize_content_word(dictionary, verb)?;
    let already_honorific_si = entry.korean == crate::gloss_choice::HONORIFIC_DYING
        || semantic_class::has(verb.lemma.as_ref(), SemClass::HonorificLexemeVerb)
            && entry.shape.has(GlossShape::HONORIFIC_SI);
    honorific_si_entry_stem(entry, verb, already_honorific_si)
}

fn honorific_si_entry_stem(entry: EntryRef<'_>, verb: &Token, already_honorific_si: bool) -> Option<Stem> {
    if is_unusable_predicate_entry(entry, PredKind::Action) {
        return None;
    }
    let base_stem = Stem::from_entry(entry, PredKind::Action)?;
    let source = verb.lemma.clone();
    if already_honorific_si {
        return Some(
            Stem::regular(base_stem.text.clone(), PredKind::Action)
                .as_honorific_si()
                .with_source(source, LexVia::Dictionary),
        );
    }
    Some(
        Stem::layered_regular(&base_stem, Layer::honorific(Join::Eu, "으시"))
            .as_honorific_si()
            .with_source(source, LexVia::Dictionary),
    )
}

fn honorific_ni_naru_tokens(content_tokens: &[Token]) -> Option<[&Token; 4]> {
    let parts @ [prefix, _, ni, naru] = crate::transfer::bunsetsu::without_ni_focus(content_tokens)?;
    let honors = prefix.is_go_prefix()
        && ni.is_ni_case_or_copula()
        && naru.is_lemma(pos::VERB_NON_INDEPENDENT, "成る");
    honors.then_some(parts)
}

pub fn honored_verb_of_ni_naru(content_tokens: &[Token]) -> Option<Cow<'_, Token>> {
    let [_, verb, _, naru] = honorific_ni_naru_tokens(content_tokens)?;
    if naru.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
        return None;
    }
    if verb.is(pos::VERB) {
        return Some(Cow::Borrowed(verb));
    }
    Some(crate::transfer::bunsetsu::honorific_noun_verb(verb).map_or(Cow::Borrowed(verb), Cow::Owned))
}

pub fn honorific_ni_naru_stem(dictionary: &Dictionary, content_tokens: &[Token]) -> Option<Stem> {
    let [prefix, verb, _, naru] = honorific_ni_naru_tokens(content_tokens)?;
    let honorific = honorific_ni_naru_base(dictionary, prefix, verb)?;
    Some(if naru.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
        potential_stem(&honorific)
    } else {
        honorific
    })
}

fn honorific_ni_naru_base(dictionary: &Dictionary, prefix: &Token, verb: &Token) -> Option<Stem> {
    if crate::transfer::bunsetsu::is_go_honorific_sahen_noun(prefix, verb) {
        return honorific_sahen_noun_stem(dictionary, verb);
    }
    let synthetic_verb;
    let verb = if verb.is(pos::VERB) && verb.form.is_stem_continuative() {
        verb
    } else {
        synthetic_verb = crate::transfer::bunsetsu::honorific_noun_verb(verb)?;
        &synthetic_verb
    };
    honorific_renyou_stem(dictionary, prefix, verb)
}

pub fn honorific_renyou_stem(dictionary: &Dictionary, prefix: &Token, verb: &Token) -> Option<Stem> {
    honorific_compound_stem(dictionary, prefix, verb).or_else(|| honorific_si_base_stem(dictionary, verb))
}

fn honorific_compound_stem(dictionary: &Dictionary, prefix: &Token, verb: &Token) -> Option<Stem> {
    let compound = format!("{}{}になる", prefix.surface, verb.surface);
    let compound_verb = Token {
        surface: compound.as_str().into(),
        lemma: compound.as_str().into(),
        kana: "".into(),
        orth_base: "".into(),
        ..verb.clone()
    };
    let entry = realize_content_word(dictionary, &compound_verb)?;
    let already_honorific_si = entry.shape.has(GlossShape::HONORIFIC_SI);
    honorific_si_entry_stem(entry, verb, already_honorific_si)
}

fn honorific_sahen_noun_stem(dictionary: &Dictionary, noun: &Token) -> Option<Stem> {
    let entry = realize_content_word(dictionary, noun)?;
    if entry.shape.has(GlossShape::EMPTY)
        || entry.shape.has(GlossShape::PREDICATE)
        || !entry.shape.has(GlossShape::HANGUL)
        || entry.shape.has(GlossShape::PUNCT)
    {
        return None;
    }
    let base_stem = Stem::new(format!("{}하", entry.korean), PredKind::Action);
    Some(
        Stem::layered_regular(&base_stem, Layer::honorific(Join::Eu, "으시"))
            .as_honorific_si()
            .with_source(noun.lemma.clone(), LexVia::Dictionary),
    )
}

pub fn is_sumimasen_function(function: &[Token]) -> bool {
    matches!(
        function,
        [masu, n, ..] if masu.is_masu()
            && masu.form.is(JaForm::Irrealis)
            && n.is_zu_n()
    )
}

pub fn sumimasen_stem(content_tokens: &[Token], function: &[Token]) -> Option<Stem> {
    let head = content_tokens.last()?;
    if head.is(pos::VERB)
        && head.lemma.as_ref() == "済む"
        && head.surface.as_ref() == "すみ"
        && is_sumimasen_function(function)
    {
        Some(Stem::new("죄송하", PredKind::Descriptive))
    } else {
        None
    }
}

pub fn sumi_finish_tokens(content_tokens: &[Token], function: &[Token]) -> Option<Vec<Token>> {
    let head = content_tokens.last()?;
    if !(head.is(pos::VERB) && head.lemma.as_ref() == "済む" && head.surface.as_ref() == "すみ") {
        return None;
    }
    let first = function.first()?;
    let reads_as_finish = (first.is_masu() && first.surface.as_ref() != "ませ")
        || first.surface.as_ref() == "そう";
    if !reads_as_finish {
        return None;
    }
    let mut tokens = content_tokens.to_vec();
    if let Some(last) = tokens.last_mut() {
        last.surface = "済み".into();
    }
    Some(tokens)
}

pub fn moushiwake_nai_stem(content_tokens: &[Token]) -> Option<Stem> {
    let [noun, nai] = content_tokens else {
        return None;
    };
    if !nai.is_lemma_untagged(pos::ADJECTIVE, "無い") {
        return None;
    }
    if is_moushiwake_noun(noun) {
        Stem::from_rule_form("죄송하다", PredKind::Descriptive)
    } else if noun.is_lemma(pos::NOUN, "勿体") {
        Stem::from_rule_form("아깝다", PredKind::Descriptive)
    } else if noun.is_lemma(pos::ADVERB, "とんでも") {
        Stem::from_rule_form("말도 안 되다", PredKind::Action)
    } else {
        None
    }
}

fn legacy_sugi_nominal_stem(dictionary: &Dictionary, base: &Token) -> Option<Stem> {
    if base.is(pos::VERB) {
        return sugi_action_stem(dictionary, std::slice::from_ref(base), &mut Vec::new());
    }
    let entry = realize_content_word(dictionary, base)?;
    if entry.shape.has(GlossShape::EMPTY) || entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    let base_stem = if let Some(root) = gloss_shape::copula_root(entry.korean) {
        Stem::regular(format!("{root}이"), PredKind::Copula)
    } else if entry.shape.has(GlossShape::PREDICATE) {
        Stem::from_entry(entry, PredKind::Descriptive)?
    } else if base.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) {
        nominal_adjective_stem(entry.korean)?
    } else {
        return None;
    };
    Some(base_stem.with_prefix("너무 "))
}

pub fn nominal_prefix_korean(dictionary: &Dictionary, prefix_tokens: &[Token]) -> Option<String> {
    if prefix_tokens.is_empty() || prefix_tokens.len() > 3 {
        return None;
    }
    let mut joined = String::new();
    for token in prefix_tokens {
        if !token.is(pos::NOUN_COMMON) {
            return None;
        }
        let part = realize_content_word(dictionary, token)?;
        if part.shape.has(GlossShape::EMPTY)
            || part.shape.has(GlossShape::PUNCT)
            || !part.shape.has(GlossShape::HANGUL)
        {
            return None;
        }
        joined.push_str(part.korean);
    }
    Some(joined)
}

pub fn nominal_adjective_stem(korean: &str) -> Option<Stem> {
    if !gloss_shape::has_hangul_syllable(korean) {
        return None;
    }
    if let Some(head) = gloss_shape::jeok_head(korean) {
        return Some(Stem::regular(format!("{head}적이"), PredKind::Descriptive));
    }
    if let Some(head) = gloss_shape::ham_head(korean) {
        return Some(Stem::regular(format!("{head}하"), PredKind::Descriptive));
    }
    if gloss_shape::ends_adnominal(korean) {
        return None;
    }
    Some(Stem::regular(format!("{korean}하"), PredKind::Descriptive))
}

pub fn bake_past(action: Stem) -> Stem {
    let mut baked = Stem::regular(action.past().text, PredKind::Descriptive)
        .with_layer(&action, Layer::past_korean_only(PredKind::Descriptive));
    if action.is_excess() {
        baked.mark_excess();
    }
    baked
}

pub fn sugi_action_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    unknown_words: &mut Vec<String>,
) -> Option<Stem> {
    match content_tokens {
        [base] if base.is(pos::VERB) => {
            if base.lemma.as_ref() == "遣る" {
                return Some(Stem::regular("너무하", PredKind::Action));
            }
            let entry = realize_content_word(dictionary, base)?;
            if entry.shape.has(GlossShape::EMPTY)
                || !entry.shape.has(GlossShape::PREDICATE)
                || entry.shape.has(GlossShape::PUNCT)
            {
                return None;
            }
            let base_stem =
                Stem::from_entry(entry, PredKind::Action)?;
            Some(base_stem.with_prefix("너무 "))
        }
        [verbal @ .., shi]
            if !verbal.is_empty()
                && shi.is(pos::VERB)
                && shi.lemma.as_ref() == "為る"
                && shi.form.is_plain(JaForm::Continuative) =>
        {
            let sahen = sahen_verb_stem(
                dictionary,
                content_tokens,
                unknown_words,
                "하",
                PredKind::Action,
                VoiceTail::Absent,
                StemRole::Base,
            )?;
            Some(sahen.with_prefix("너무 "))
        }
        _ => None,
    }
}

pub fn predicate_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    unknown_words: &mut Vec<String>,
) -> Option<Stem> {
    predicate_stem_with_sugi_extension(
        dictionary,
        content_tokens,
        &[],
        unknown_words,
        false,
        VoiceTail::Absent,
        StemRole::Base,
    )
}

pub fn predicate_stem_with_sugi_extension(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &[Token],
    unknown_words: &mut Vec<String>,
    allow_sugi_nominal_extension: bool,
    voice: VoiceTail,
    role: StemRole<'_>,
) -> Option<Stem> {
    let mut stem = predicate_stem_paths(
        dictionary,
        content_tokens,
        function,
        unknown_words,
        allow_sugi_nominal_extension,
        voice,
        role,
    )?;
    if stem.source.is_none()
        && let Some(head) = content_tokens.last()
    {
        stem = stem.with_source(head.lemma.clone(), head_lex_via(head));
        if let [.., prefix, _head] = content_tokens
            && prefix.is(pos::PREFIX)
        {
            stem = stem.with_absorbed_prefix(prefix.lemma.clone());
        }
    }
    Some(stem)
}

const PLAIN_COLLOCATION: LexVia = LexVia::Collocation { resultative: false, past_state: false };

fn head_lex_via(head: &Token) -> LexVia {
    if head.mark.collocation { PLAIN_COLLOCATION } else { LexVia::Dictionary }
}

pub fn compound_v1_candidates(renyou: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut chars: Vec<char> = renyou.chars().collect();
    let Some(last) = chars.pop() else {
        return candidates;
    };
    if chars.is_empty() && !last.is_ascii() && ('ぁ'..='ん').contains(&last) {
        return candidates;
    }
    let godan = match last {
        'り' => Some('る'),
        'き' => Some('く'),
        'し' => Some('す'),
        'ち' => Some('つ'),
        'み' => Some('む'),
        'び' => Some('ぶ'),
        'ぎ' => Some('ぐ'),
        'い' => Some('う'),
        'に' => Some('ぬ'),
        _ => None,
    };
    if let Some(end) = godan {
        chars.push(end);
        candidates.push(chars.iter().collect());
        chars.pop();
    }
    if last == 'い' {
        chars.push('く');
        candidates.push(chars.iter().collect());
        chars.pop();
    }
    candidates.push(format!("{renyou}る"));
    candidates
}

pub fn compound_verb_stem(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    let stem = compound_verb_stem_paths(dictionary, head)?;
    Some(stem.with_source(head.lemma.clone(), LexVia::Compound))
}

pub fn noun_row_compound_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &[Token],
) -> Option<Stem> {
    let [head] = content_tokens else {
        return None;
    };
    if !head.is(pos::VERB) {
        return None;
    }
    let has_verbal_function = function.iter().any(|token| {
        (token.is(pos::AUX_VERB) && !token.has_da_or_desu_lemma())
            || (token.is(pos::CONJUNCTIVE_PARTICLE) && token.surface.as_ref() != "と")
    });
    if !has_verbal_function {
        return None;
    }
    let entry = peek_content_word(dictionary, head)?;
    if !is_unusable_predicate_entry(entry, entry.kind.unwrap_or(PredKind::Action)) {
        return None;
    }
    let stem = compound_verb_stem(dictionary, head)?;
    Some(if is_godan_potential(head) { potential_stem(&stem) } else { stem })
}

fn compound_v1_split(dictionary: &Dictionary, renyou: &str) -> Option<(String, Stem)> {
    compound_v1_candidates(renyou).into_iter().find_map(|candidate| {
        let entry = dictionary
            .lookup(&candidate, "動詞-一般")
            .and_then(|entry| accept_content_entry(entry, &candidate))?;
        if is_unusable_predicate_entry(entry, PredKind::Action) {
            return None;
        }
        let stem = Stem::from_entry(entry, PredKind::Action)?;
        Some((candidate, stem))
    })
}

pub fn kakeru_past_stem(dictionary: &Dictionary, content_tokens: &[Token], function: &[Token]) -> Option<Stem> {
    let past = function
        .iter()
        .find(|token| !token.is_masu())
        .is_some_and(|ta| ta.is_ta_aux() && ta.surface.as_ref() == "た");
    if !past {
        return None;
    }
    let ((v1, base), v1_lemma) = match content_tokens {
        [v1_token, aux]
            if aux.is_lemma(pos::VERB_NON_INDEPENDENT, "掛ける")
                && v1_token.is(pos::VERB)
                && v1_token.form.is_stem_continuative() =>
        {
            (compound_v1_split(dictionary, v1_token.surface.as_ref())?, v1_token.lemma_base())
        }
        [head] if head.is(pos::VERB) && head.form.is_stem_continuative() => {
            let lemma = head.lemma.sense_free();
            let renyou = lemma
                .strip_suffix("掛ける")
                .or_else(|| lemma.strip_suffix("かける"))
                .filter(|renyou| !renyou.is_empty())?;
            (compound_v1_split(dictionary, renyou)?, "")
        }
        _ => return None,
    };
    let in_class = |lemma: &str| semantic_class::has(lemma, SemClass::CompoundV1KakeruPast);
    if !in_class(&v1) && !in_class(v1_lemma) {
        return None;
    }
    Some(Stem::layered_regular(&base, Layer::phrase(Join::Eu, "ㄹ 뻔하", PredKind::Descriptive)))
}

fn compound_verb_stem_paths(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    let lemma = head.lemma.sense_free();
    let (v2, renyou) = CommonList::CompoundV2Suffixes.words().iter().find_map(|&v2| {
        lemma.strip_suffix(v2).filter(|renyou| !renyou.is_empty()).map(|renyou| (v2, renyou))
    })?;
    let (v1, base) = compound_v1_split(dictionary, renyou)?;
    const CONTRACTABLE_RENYOU_LAST: &str = "しえけげせぜてでねべめれ";
    let is_toru_contraction = head.surface.ends_with("とっ")
        && renyou.chars().next_back().is_some_and(|last| CONTRACTABLE_RENYOU_LAST.contains(last));
    match v2 {
        "合う" if gloss_shape::starts_mutual(&base.text) => Some(base),
        "与える" if base.text.ends_with('주') => Some(base),
        "取る" if is_toru_contraction => {
            Some(Stem::layered_regular(&base, Layer::phrase(Join::Go, "고 있", PredKind::Existence)))
        }
        _ => compound_prefix_stem(v2, &v1, &base),
    }
}
