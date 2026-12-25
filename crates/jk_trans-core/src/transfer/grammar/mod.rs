pub mod adverbial_frame;
pub(crate) mod koto_knower;
pub mod nominal_chain;
pub mod predicate_chain;
pub mod site;
pub mod tail;

use crate::sense_keys;
use std::borrow::Cow;

use crate::token::{ctype, joined_surface, pos, te_wa_at};
use jk_trans_text::kana_char::KanaScript;
pub use site::ClauseSite;
pub use tail::darou::{DarouQuoteSite, darou_quote_widened, darou_to_connective, is_short_deshou};

use crate::ja_form::{CForm, JaForm};
use super::bunsetsu::{Bunsetsu, BunsetsuKind, is_da_auxiliary_de_ja};
use super::construction::KamoShireru;
use super::context::facts::FactEnv;
use super::kakari::Link;
use super::ir::FrameEnding;
use super::ir::{self, Rel};
use super::is_punctuation;
use super::rewrite_table::matcher::surface_has_class;
use super::table_eval::{self, columns::EnumIn, handle::{Chosen, ShapeLookup}};
use crate::transfer::table_eval::static_tables::{FINAL_PARTICLE_REF, FinalParticleRowIn};
use crate::Token;
use crate::semantic_class::{self, ClassSet, SemClass};
use crate::verb_government::{self, GovernmentKey, SlotSet};
use crate::verb_transitivity;
use jk_trans_rules_ir::generate_schema::{ParticleMood, ParticleSite, SentenceCue};

pub enum MoodSite {
    Copula {
        bare: bool,
        interrogative_head: bool,
    },
    Predicate { after_verb_terminal: bool },
}

const MAX_FINAL_PARTICLE_RUN: usize = 3;

fn orthographic_verb_key(verb: &Token) -> Option<&str> {
    let differs = verb.orth_base != verb.lemma;
    (verb.is(pos::VERB) && differs && super::lexicon::has_kanji_orth_base_form(verb))
        .then_some(verb.orth_base.as_ref())
}

fn ni_verb_of<'t>(first: Option<&'t Token>, second: Option<&'t Token>) -> Option<&'t Token> {
    match first {
        Some(token) if token.is_go_prefix() => second,
        other => other,
    }
}

pub fn token_after_ni_verb(content: &[Token]) -> Option<&Token> {
    let prefixed = content.first().is_some_and(Token::is_go_prefix);
    content.get(1 + usize::from(prefixed))
}

fn is_sahen_noun_head(verb: &Token, following: Option<&Token>) -> bool {
    verb.is(pos::NOUN_COMMON_SURU_CAPABLE)
        && following.is_some_and(|token| {
            token.is(pos::VERB)
                && semantic_class::has_base(&token.lemma, SemClass::StemHostVerb)
        })
}

fn governing_verb_classes(verb: &Token) -> ClassSet {
    let lemma_classes = semantic_class::classes(verb.lemma.as_ref());
    orthographic_verb_key(verb).map_or(lemma_classes, |key| {
        lemma_classes.union(semantic_class::classes(key))
    })
}

fn is_active_intransitive(verb: &Token, sahen_noun: bool, voiced: bool) -> bool {
    (verb.is(pos::VERB) || sahen_noun)
        && !voiced
        && verb_transitivity::is_intransitive_without_path_object(verb.lemma_base())
}

fn sense_government_key_of(verb: &Token, sahen_noun: bool) -> GovernmentKey {
    if verb.lemma.tail_kind() == crate::lemma::TailKind::Sense {
        return GovernmentKey::of_lemma(verb.lemma.as_str(), sahen_noun);
    }
    let probed = orthographic_verb_key(verb).and_then(|key| {
        let resolved = GovernmentKey::resolve(key);
        verb_government::slots_of_key(resolved).is_some().then_some((key, resolved))
    });
    match probed {
        Some((_, resolved)) if !sahen_noun => resolved,
        Some((key, _)) => GovernmentKey::of_lemma(key, sahen_noun),
        None => GovernmentKey::of_lemma(verb.lemma.as_ref(), sahen_noun),
    }
}

struct HeadwordGovernment<'t> {
    text: Cow<'t, str>,
    probed_key: Option<GovernmentKey>,
}

impl HeadwordGovernment<'_> {
    fn key(&self) -> GovernmentKey {
        self.probed_key.unwrap_or_else(|| GovernmentKey::resolve(&self.text))
    }
}

fn headword_government_of(verb: &Token, sahen_noun: bool) -> HeadwordGovernment<'_> {
    let probed = orthographic_verb_key(verb).map(crate::lemma::headword_of).and_then(|headword| {
        let key = GovernmentKey::resolve(headword);
        verb_government::knows_headword(key).then_some((headword, key))
    });
    let headword = match probed {
        Some((headword, _)) => headword,
        None => crate::lemma::headword_of(verb.lemma.as_ref()),
    };
    HeadwordGovernment {
        text: verb_government::government_key_text(headword, sahen_noun),
        probed_key: probed.filter(|_| !sahen_noun).map(|(_, key)| key),
    }
}

pub fn headword_government_key_of(verb: &Token, sahen_noun: bool) -> GovernmentKey {
    headword_government_of(verb, sahen_noun).key()
}

pub fn token_may_govern_ni(token: &Token) -> bool {
    let sahen_noun = token.is(pos::NOUN_COMMON_SURU_CAPABLE);
    (sahen_noun || token.is(pos::VERB))
        && verb_government::chosen_slots_may_govern_ni(
            headword_government_key_of(token, sahen_noun),
        )
}

struct RemoteGovernor {
    sense_key: GovernmentKey,
    headword_key: Option<GovernmentKey>,
    takes_object: bool,
    intransitive: bool,
    classes: ClassSet,
}

fn compound_governor_key(
    env: &FactEnv,
    governor: usize,
    headword_key: &str,
) -> Option<GovernmentKey> {
    let argument = governor.checked_sub(1)?;
    let segment = env.segments.get(argument)?;
    if segment.kind != BunsetsuKind::Nominal || env.kakari.head(argument) != Some(governor) {
        return None;
    }
    let ([noun], [particle]) = (segment.content(env.tokens), segment.function(env.tokens)) else {
        return None;
    };
    if !particle.is(pos::CASE_PARTICLE) {
        return None;
    }
    let key = GovernmentKey::resolve(&format!(
        "{}{}{headword_key}",
        noun.lemma_base_untagged(),
        particle.surface
    ));
    verb_government::any_row_judges_ni(key).then_some(key)
}

fn segment_last_token<'t>(env: &FactEnv<'t>, at: usize) -> Option<&'t Token> {
    let span = &env.segments.get(at)?.span;
    (!span.is_empty()).then(|| &env.tokens[span.end - 1])
}

fn is_nearer_argument(env: &FactEnv, at: usize) -> bool {
    env.segments[at].kind == BunsetsuKind::Nominal
        && segment_last_token(env, at).is_some_and(|last| {
            (last.is(pos::CASE_PARTICLE)
                && semantic_class::has_sym(last.surface.sym(), SemClass::NearerArgumentCaseSurface))
                || last.is(pos::BINDING_PARTICLE)
                || last.is(pos::ADVERBIAL_PARTICLE)
        })
}

fn takes_only_an_object(key: GovernmentKey) -> bool {
    verb_government::any_frame_has(key, SlotSet::DAT) == Some(false)
        && verb_government::any_frame_has(key, SlotSet::ACC) == Some(true)
        && !verb_government::any_row_judges_ni(key)
}

fn unlisted_deed_takes_only_an_object(dictionary: Option<&crate::dictionary::Dictionary>, noun: &Token) -> bool {
    dictionary
        .and_then(|dictionary| crate::transfer::lexicon::noun_row_korean(dictionary, noun))
        .is_some_and(|korean| verb_government::korean_verb_needs_only_a_bare_object(&[korean, "하다"].concat()))
}

fn names_ability(content: &[Token], topical: bool, dictionary: Option<&crate::dictionary::Dictionary>) -> bool {
    let Some(verb) = ni_verb_of(content.first(), content.get(1)) else {
        return false;
    };
    if semantic_class::has_exact_lemma(verb, SemClass::NiExperiencerVerb) {
        return true;
    }
    let sahen_noun = verb.is(pos::NOUN_COMMON_SURU_CAPABLE);
    let potential = if sahen_noun {
        content.last().is_some_and(crate::transfer::bunsetsu::is_dekiru_verb)
    } else {
        verb.is_godan_potential_verb()
    };
    let key = headword_government_key_of(verb, sahen_noun);
    let unlisted = verb_government::any_frame_has(key, SlotSet::DAT).is_none();
    potential
        && (takes_only_an_object(key)
            || topical && sahen_noun && unlisted && unlisted_deed_takes_only_an_object(dictionary, verb))
}

fn has_rareru_ability(env: &FactEnv, experiencer: usize, governor: usize) -> bool {
    let (Some(head), Some(verb)) = (
        env.segments[experiencer].content(env.tokens).last(),
        env.segments[governor].content(env.tokens).last(),
    ) else {
        return false;
    };
    nominal_chain::is_rareru_potential(env.tokens, env.segments, governor, verb)
        && verb_government::chosen_sense_takes_only_an_object(headword_government_key_of(verb, false))
        && (head.is_first_person_pronoun()
            || semantic_class::has(verb.lemma.as_ref(), SemClass::RareruPotentialVerb))
}

fn is_marked_by(env: &FactEnv, at: usize, particle: &str) -> bool {
    segment_last_token(env, at).is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, particle))
}

fn names_recipient_deed(content: &[Token]) -> bool {
    content.last().is_some_and(|noun| {
        noun.is(pos::NOUN_COMMON_SURU_CAPABLE)
            && verb_government::any_frame_has(headword_government_key_of(noun, true), SlotSet::DAT)
                == Some(true)
    })
}

fn asks_for_the_deed(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::AskedDeedWord)
        || token.form.is(JaForm::Imperative)
            && semantic_class::has_sym(token.lemma.sym(), SemClass::GivenDeedWord)
}

fn knows_the_following_koto(env: &FactEnv, at: usize) -> bool {
    let span = &env.segments[at];
    (span.span.end..env.tokens.len())
        .take_while(|&token| !env.tokens[token].is_sentence_break_mark())
        .filter_map(|koto| koto_knower::knower_of_koto(|token| env.tokens.get(token), koto))
        .any(|knower| knower + 1 == span.content.end)
}

fn allows_dative_subject(env: &FactEnv, at: usize, governor: usize) -> bool {
    let Some(head) = env.segments[at].content(env.tokens).last() else {
        return false;
    };
    let pronoun = nominal_chain::is_personal_pronoun(head);
    let bare = is_marked_by(env, at, "に");
    if head.is_first_person_pronoun() && !bare {
        return true;
    }
    let content = env.segments[governor].content(env.tokens);
    let dekiru = content.first().is_some_and(|verb| verb.is_lemma(pos::VERB, "出来る"));
    let arguments = || env.kakari.dependents(governor).filter(|&other| other != at);
    if dekiru && arguments().any(|other| names_recipient_deed(env.segments[other].content(env.tokens))) {
        return false;
    }
    if !bare {
        return true;
    }
    let measures_the_deed = env
        .tokens
        .get(env.segments[governor].span.end)
        .is_some_and(|next| semantic_class::has_sym(next.lemma.sym(), SemClass::FullestExtentWord));
    let asked_of_the_person = || {
        env.tokens[env.segments[governor].span.end..]
            .windows(2)
            .take_while(|pair| !pair[0].is(pos::PERIOD))
            .any(|pair| pair[0].is_te_de_conjunctive_particle() && asks_for_the_deed(&pair[1]))
    };
    let speaker = env.segments[at].content(env.tokens).iter().any(|token| {
        token.is_first_person_pronoun()
            || token.is_first_person_plural_lemma()
            || semantic_class::has_sym(token.lemma.sym(), SemClass::JudgingGroupLemma)
    });
    if dekiru && measures_the_deed && !speaker && !asked_of_the_person() {
        return false;
    }
    let object = arguments().any(|other| is_marked_by(env, other, "を"));
    if pronoun {
        return !(dekiru && object);
    }
    let names_deed = || {
        env.segments
            .get(governor + 1)
            .and_then(|next| next.content(env.tokens).first())
            .is_some_and(|noun| noun.lemma.as_ref() == "事")
    };
    let asks_deed = || {
        arguments().any(|other| {
            is_marked_by(env, other, "が")
                && env.segments[other].content(env.tokens).last().is_some_and(|noun| noun.lemma.as_ref() == "何")
        })
    };
    !object
        && !(at + 1..governor).any(|between| env.segments[between].kind == BunsetsuKind::Predicate)
        && (!dekiru || names_deed() || asks_deed())
}

fn is_person_subject(env: &FactEnv, at: usize) -> bool {
    let segment = &env.segments[at];
    is_marked_by(env, at, "が") && segment.content(env.tokens).last().is_some_and(nominal_chain::is_dative_personal)
}

fn is_judged_person(env: &FactEnv, at: usize, governor: usize) -> bool {
    env.segments[governor]
        .content(env.tokens)
        .last()
        .is_some_and(|verb| nominal_chain::names_judged_person(env.segments[at].content(env.tokens), verb))
}

fn is_voice_aux(token: &Token) -> bool {
    token.is_passive_aux() || token.is_causative_aux()
}

fn content_slot_particle(governor_function: &[Token]) -> &'static str {
    if governor_function.first().is_some_and(Token::is_passive_aux) { "が" } else { "を" }
}

fn is_speech_act_object(env: &FactEnv, dependent: usize) -> bool {
    env.segments[dependent]
        .content(env.tokens)
        .last()
        .is_some_and(|head| semantic_class::has_exact_lemma(head, SemClass::SpeechActObjectNoun))
}

fn dependent_between_any(
    env: &FactEnv,
    index: usize,
    governor: usize,
    test: impl Fn(usize) -> bool,
) -> bool {
    env.kakari.dependents(governor).any(|dependent| dependent > index && test(dependent))
}

fn content_slot_filled_between(env: &FactEnv, index: usize, governor: usize) -> bool {
    let slot = content_slot_particle(env.segments[governor].function(env.tokens));
    dependent_between_any(env, index, governor, |dependent| {
        segment_last_token(env, dependent)
            .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, slot))
            && !is_speech_act_object(env, dependent)
    })
}

fn quote_slot_filled_between(env: &FactEnv, index: usize, governor: usize) -> bool {
    dependent_between_any(env, index, governor, |dependent| {
        env.segments[dependent]
            .function(env.tokens)
            .first()
            .is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "と"))
    })
}

fn predicate_dependent_between(env: &FactEnv, index: usize, governor: usize) -> bool {
    dependent_between_any(env, index, governor, |dependent| {
        env.segments[dependent].kind == BunsetsuKind::Predicate
    })
}

fn is_relative_clause(env: &FactEnv, governor: usize) -> bool {
    env.kakari.link(governor) == Some(Link::Adnominal)
}

pub(crate) fn is_question_quote(function: &[Token]) -> bool {
    matches!(function, [.., ka, to]
        if ka.is_surface(pos::PARTICLE, "か") && to.is_surface(pos::PARTICLE, "と"))
}

fn clause_has_own_subject(env: &FactEnv, index: usize) -> bool {
    env.kakari
        .dependents(index)
        .filter_map(|dependent| env.segments.get(dependent))
        .any(|dependent| {
            dependent.span.end.checked_sub(1).is_some_and(|last| subject_marked_cue(env.tokens, last))
        })
}

fn is_speaker_benefactive_aux(token: &Token) -> bool {
    token.is_receive_benefactive_aux()
        || (token.is(pos::VERB_NON_INDEPENDENT)
            && semantic_class::has_exact_lemma(token, SemClass::KudasaruKureruLemma))
}

fn content_headword_key(content: &[Token]) -> Option<GovernmentKey> {
    let verb = ni_verb_of(content.first(), content.get(1))?;
    Some(headword_government_key_of(verb, is_sahen_noun_head(verb, token_after_ni_verb(content))))
}

pub fn content_may_govern_ni(content: &[Token]) -> bool {
    content_headword_key(content)
        .is_none_or(verb_government::any_row_may_govern_ni)
}

pub fn content_governs_source(content: &[Token]) -> bool {
    content_headword_key(content)
        .is_some_and(verb_government::any_row_governs_source)
}

pub fn content_has_source_slot(content: &[Token]) -> bool {
    let Some(verb) = ni_verb_of(content.first(), content.get(1)) else {
        return false;
    };
    let key = sense_government_key_of(verb, is_sahen_noun_head(verb, token_after_ni_verb(content)));
    verb_government::governs_source(key)
}

fn particle_site(site: &MoodSite) -> ParticleSite {
    match site {
        MoodSite::Copula { bare: false, .. } => ParticleSite::Copula,
        MoodSite::Copula { bare: true, .. } => ParticleSite::BareCopula,
        MoodSite::Predicate { after_verb_terminal: true } => ParticleSite::VerbTerminal,
        MoodSite::Predicate { after_verb_terminal: false } => ParticleSite::Predicate,
    }
}

fn particle_step(
    mood: ParticleMood,
    token: &Token,
    run_before: Option<&Token>,
    site: ParticleSite,
    bare: bool,
) -> Option<ParticleMood> {
    let input = FinalParticleRowIn {
        mood: EnumIn::Value(mood),
        token: Some(token),
        run_before,
        site: EnumIn::Value(site),
        bare: EnumIn::Value(table_eval::truth(bare)),
    };
    match table_eval::select(FINAL_PARTICLE_REF, &input) {
        ShapeLookup::Selected(Chosen { row, .. }) => Some(row.out()),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn particle_run(
    run_before: Option<&Token>,
    rest: &[Token],
    site: &MoodSite,
) -> Option<(ParticleMood, usize)> {
    let bare = matches!(site, MoodSite::Copula { bare: true, .. });
    let mut mood = ParticleMood::Start;
    let mut consumed = 0;
    for token in rest.iter().take(MAX_FINAL_PARTICLE_RUN) {
        let row_bare = bare && (consumed > 0 || rest.len() == 1);
        let next = particle_step(mood, token, run_before, particle_site(site), row_bare);
        let Some(next) = next.filter(|_| !token.has_wave_dash()) else { break };
        mood = next;
        consumed += 1;
    }
    (consumed > 1 || consumed == 1 && rest.len() == 1).then_some((mood, consumed))
}

fn particle_ending(mood: ParticleMood, site: &MoodSite) -> Option<FrameEnding> {
    Some(match mood {
        ParticleMood::Start | ParticleMood::KaAdverbial => return None,
        ParticleMood::Question | ParticleMood::Ka | ParticleMood::KaI => FrameEnding::QUESTION,
        ParticleMood::Wonder | ParticleMood::Kashira => FrameEnding::WONDER,
        ParticleMood::Reminder => FrameEnding::REMINDER,
        ParticleMood::Confirm => FrameEnding::CONFIRM,
        ParticleMood::Zo => FrameEnding::DECLARATIVE.with_final_shade(ir::FinalShade::KeepPlain),
        ParticleMood::Yo
        | ParticleMood::Wa
        | ParticleMood::Command
        | ParticleMood::Assertive => FrameEnding::ASSERTIVE,
        ParticleMood::Ne | ParticleMood::Exclamative => FrameEnding::EXCLAMATIVE,
        ParticleMood::Prohibitive => FrameEnding::PROHIBITIVE,
        ParticleMood::Recall => match site {
            MoodSite::Copula { interrogative_head: true, .. } => FrameEnding::RECALL_COPULA,
            _ => FrameEnding::RECALL,
        },
    })
}

fn is_tense_or_negation_aux(token: &Token) -> bool {
    token.is_ta_aux() || token.is_zu_n()
}

pub fn mood_token_before(tokens: &[Token], run_start: usize) -> Option<&Token> {
    tokens.get(..run_start)?.iter().rev().find(|token| !is_tense_or_negation_aux(token))
}

pub fn final_particle_mood(
    run_before: Option<&Token>,
    rest: &[Token],
    site: MoodSite,
) -> Option<(FrameEnding, usize)> {
    if rest.is_empty() {
        return match site {
            MoodSite::Copula { .. } => Some((FrameEnding::DECLARATIVE, 0)),
            MoodSite::Predicate { .. } => None,
        };
    }
    let (mood, consumed) = particle_run(run_before, rest, &site)?;
    Some((particle_ending(mood, &site)?, consumed))
}

pub fn final_particle_shade(run_before: Option<&Token>, rest: &[Token]) -> Option<ir::FinalShade> {
    let site = MoodSite::Predicate { after_verb_terminal: false };
    let (ending, consumed) = final_particle_mood(run_before, rest, site)?;
    (consumed == rest.len()).then_some(ending.typed.final_shade).flatten()
}

pub fn adverbial_ka_run_len(rest: &[Token]) -> Option<usize> {
    let [ka, ..] = rest else { return None };
    if !ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") {
        return None;
    }
    let site = MoodSite::Copula { bare: true, interrogative_head: false };
    final_particle_mood(None, rest, site).map(|(_, consumed)| consumed)
}

pub fn reminder_tail_complete(rest: &[Token]) -> bool {
    let site = particle_site(&MoodSite::Predicate { after_verb_terminal: false });
    let mut mood = ParticleMood::Reminder;
    for token in rest {
        let step = particle_step(mood, token, None, site, false)
            .filter(|_| !token.has_wave_dash());
        let Some(next) = step else { return false };
        mood = next;
    }
    !rest.is_empty() && rest.len() <= MAX_FINAL_PARTICLE_RUN
}

fn scans_true_before(
    tokens: &[Token],
    end: usize,
    is_boundary: impl Fn(&Token) -> bool,
    is_cue: impl Fn(&[Token], usize) -> bool,
) -> bool {
    for (index, token) in tokens[..end.min(tokens.len())].iter().enumerate().rev() {
        if is_boundary(token) {
            return false;
        }
        if is_cue(tokens, index) {
            return true;
        }
    }
    false
}

fn closes_indefinite_clause(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    let previous = index.checked_sub(1).map(|p| tokens[p].surface.as_ref());
    let te_mo = token.is_surface(pos::BINDING_PARTICLE, "も") && matches!(previous, Some("て" | "で"));
    let demo = token.is_surface(pos::PARTICLE, "でも");
    let ni_seyo = token.is_lemma(pos::VERB, "為る")
        && matches!(token.surface.as_ref(), "せよ" | "しろ")
        && previous == Some("に");
    let tomo = token.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも");
    let embedded_question = token.is_surface(pos::PARTICLE, "か")
        && index.checked_sub(1).is_some_and(|before| tokens[before].is_predicate_word())
        && tokens.get(index + 1).is_some_and(|next| !is_punctuation(next) && !next.is(pos::FINAL_PARTICLE));
    te_mo || demo || ni_seyo || tomo || embedded_question
}

pub(crate) fn is_sentence_stop(token: &Token) -> bool {
    token.is(pos::PERIOD)
}

fn is_definite_break(token: &Token) -> bool {
    token.is(pos::PERIOD) || token.is(pos::COMMA) || token.is_surface(pos::PARTICLE, "か")
}

pub fn interrogative_cue(tokens: &[Token], index: usize) -> bool {
    is_interrogative_word(&tokens[index])
        && !heads_split_adverb(tokens, index)
        && !heads_fixed_statement(tokens, index)
}

fn heads_fixed_statement(tokens: &[Token], index: usize) -> bool {
    let above_all = |next: &[Token]| {
        matches!(next, [yori, ..] if yori.is_surface(pos::CASE_PARTICLE, "より"))
    };
    let no_way_out = |next: &[Token]| {
        matches!(next, [way, mo, ..]
            if matches!(way.surface.as_ref(), "しよう" | "仕様") && mo.is_surface(pos::BINDING_PARTICLE, "も"))
    };
    let following = &tokens[index + 1..];
    (tokens[index].lemma_untagged() == "何" && above_all(following))
        || (tokens[index].surface.as_ref() == "どう" && no_way_out(following))
}

fn heads_split_adverb(tokens: &[Token], index: usize) -> bool {
    let is_to = |t: &Token| t.is_surface(pos::CASE_PARTICLE, "と");
    let links_ka = |t: &Token| is_to(t) || t.is_da_aux() || t.is_surface(pos::CASE_PARTICLE, "に");
    let is_ka = |t: &Token| t.is_surface(pos::ADVERBIAL_PARTICLE, "か");
    let is_naku = |t: &Token| {
        t.is(pos::ADJECTIVE) && t.lemma_untagged() == "無い" && t.surface.starts_with("なく")
    };
    match &tokens[index + 1..] {
        [to, bound, naku, ..] if is_to(to) && bound.is(pos::BINDING_PARTICLE) => is_naku(naku),
        [link, tail, ..] => (links_ka(link) && is_ka(tail)) || (is_to(link) && is_naku(tail)),
        _ => false,
    }
}

fn definite_tail(tokens: &[Token], end: usize) -> usize {
    let mut tail = end.min(tokens.len());
    while tail > 0 && tokens[tail - 1].is(pos::FINAL_PARTICLE) {
        tail -= 1;
    }
    tail
}

fn indefinite_particle_after_case(tokens: &[Token], index: usize) -> bool {
    let counts = tokens.get(index + 1).is_some_and(|counter| {
        (tokens[index].is(pos::NOUN_NUMERAL) && (counter.is(pos::NOUN) || counter.is(pos::SUFFIX)))
            || (counter.is(pos::SUFFIX) && counter.surface.as_ref() == "ら")
    });
    let after_counter = index + 1 + usize::from(counts);
    let takes_case = tokens.get(after_counter).is_some_and(|case| {
        case.is(pos::CASE_PARTICLE) && matches!(case.surface.as_ref(), "に" | "と" | "へ" | "から" | "より")
    });
    (counts || takes_case)
        && tokens
            .get(after_counter + usize::from(takes_case))
            .is_some_and(|next| semantic_class::has_sym(next.surface.sym(), SemClass::IndefiniteFollowParticle))
}

const SOMETHING_HAPPENED_LEMMA: &str = "何か_무슨 일";

fn is_something_happened(tokens: &[Token], index: usize) -> bool {
    tokens[index].lemma.as_ref() == SOMETHING_HAPPENED_LEMMA
        && !tokens.get(index + 1).is_some_and(|next| next.is(pos::CASE_PARTICLE))
}

fn follows_as_anyone(tokens: &[Token], index: usize) -> bool {
    matches!(&tokens[index + 1..], [da, tte, ..] if da.surface.as_ref() == "だ" && tte.surface.as_ref() == "って")
}

fn asks_which_noun(word: &Token) -> bool {
    matches!(word.surface.as_ref(), "どんな" | "どの" | "どういう")
}

fn asks_about_noun(tokens: &[Token], ka: usize) -> bool {
    tokens[ka - 1].is(pos::NOUN)
        && !(ka >= 2
            && is_interrogative_word(&tokens[ka - 2])
            && !tokens[ka - 2].is(pos::ADVERB)
            && !asks_which_noun(&tokens[ka - 2]))
        && tokens.get(ka + 1).is_some_and(|next| {
            next.is(pos::COMMA)
                || next.is(pos::VERB)
                || next.is(pos::ADJECTIVE)
                || next.is(pos::ADVERB)
                || next.is(pos::BINDING_PARTICLE)
        })
}

fn closes_embedded_question(tokens: &[Token], index: usize) -> bool {
    tokens[index].is_surface(pos::PARTICLE, "か")
        && index > 0
        && (asks_about_noun(tokens, index)
            || tokens[index - 1].is(pos::ADJECTIVAL_NOUN)
            || tokens[index - 1].is(pos::VERB)
            || tokens[index - 1].is(pos::ADJECTIVE)
            || tokens[index - 1].is(pos::AUX_VERB)
            || tokens[index - 1].is(pos::NOMINALIZING_PARTICLE))
        && tokens.get(index + 1).is_some_and(|next| !is_sentence_stop(next) && !next.is(pos::FINAL_PARTICLE))
}

fn closes_whatever_noun(tokens: &[Token], index: usize) -> bool {
    tokens[index].is_surface(pos::BINDING_PARTICLE, "も")
        && tokens[..index]
            .iter()
            .rposition(is_interrogative_word)
            .is_some_and(|word| {
                asks_which_noun(&tokens[word])
                    && tokens[word + 1..index].iter().all(|inner| {
                        inner.is(pos::NOUN)
                            || inner.is(pos::SUFFIX)
                            || inner.is(pos::PREFIX)
                            || inner.is(pos::ADNOMINAL)
                            || inner.is(pos::ADJECTIVE)
                            || inner.is(pos::CASE_PARTICLE)
                    })
            })
}

pub fn is_indefinite_interrogative(tokens: &[Token], index: usize) -> bool {
    tokens[index].surface.ends_with('か')
        || tokens[index].surface.ends_with("かの")
        || is_something_happened(tokens, index)
        || follows_as_anyone(tokens, index)
        || indefinite_particle_after_case(tokens, index)
        || tokens.get(index + 1).is_some_and(|next| {
            semantic_class::has_sym(next.surface.sym(), SemClass::IndefiniteFollowParticle)
                || (next.surface.as_ref() == "に"
                    && tokens.get(index + 2).is_some_and(|t| t.surface.starts_with("せよ")))
        })
        || heads_split_adverb(tokens, index)
}

fn is_degree_interrogative(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::DegreeInterrogativeWord)
        || semantic_class::has_sym(token.lemma_sym(), SemClass::DegreeInterrogativeWord)
}

fn definite_interrogative_cue(tokens: &[Token], index: usize, surface: ClassSet) -> bool {
    let token = &tokens[index];
    let core = (token.is(pos::PRONOUN) || token.is(pos::ADVERB) || token.is(pos::NOUN))
        && surface.contains(SemClass::DefiniteInterrogativeWord);
    core && !is_indefinite_interrogative(tokens, index)
}

fn why_cue(tokens: &[Token], index: usize) -> bool {
    semantic_class::has_sym(tokens[index].surface.sym(), SemClass::WhyInterrogativeWord)
}

pub fn has_interrogative_before(tokens: &[Token], end: usize) -> bool {
    scans_true_before(tokens, end, is_sentence_stop, interrogative_cue)
}

pub fn has_clause_interrogative_before(tokens: &[Token], end: usize) -> bool {
    scans_true_before(tokens, end, is_punctuation, |tokens, index| {
        clause_interrogative_cue(tokens, index, None)
    })
}

fn clause_interrogative_cue(
    tokens: &[Token],
    index: usize,
    extra_indefinite: Option<SemClass>,
) -> bool {
    let token = &tokens[index];
    let next = tokens.get(index + 1).map(|t| t.surface.as_ref());
    let nante_quote = semantic_class::has_sym(token.surface.sym(), SemClass::GmodNanteSurface)
        && tokens.get(index + 1).is_some_and(|verb| {
            verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::QuoteVerbNanteWh)
        });
    let is_wh = nante_quote
        || (token.is(pos::ADNOMINAL)
            && semantic_class::has_sym(token.surface.sym(), SemClass::GmodNanteSurface))
        || ((token.is(pos::PRONOUN) || token.is(pos::ADVERB) || token.is(pos::ADNOMINAL) || token.is(pos::NOUN))
            && semantic_class::has_sym(token.surface.sym(), SemClass::ClauseInterrogativeWord))
        || (token.is(pos::ADVERB) && token.surface.as_ref() == "ど" && token.lemma.as_ref() == "どう")
        || (token.is(pos::ADVERB) && token.surface.as_ref() == "どー" && token.lemma.as_ref() == "どう");
    if !is_wh {
        return false;
    }
    let degree = (matches!(token.surface.as_ref(), "どこ") && next == Some("まで"))
        || (semantic_class::has_sym(token.surface.sym(), SemClass::GmodDoreDonoSurface)
            && next.is_some_and(|n| semantic_class::has(n, SemClass::KuraiSurface)));
    let indefinite = next.is_some_and(|n| semantic_class::has(n, SemClass::GmodKaNikaTail))
        || extra_indefinite
            .is_some_and(|class| next.is_some_and(|n| semantic_class::has(n, class)))
        || heads_split_adverb(tokens, index);
    let split_nante = semantic_class::has_sym(token.surface.sym(), SemClass::NanNaniSurface)
        && next == Some("て")
        && !tokens.get(index + 2).is_some_and(|verb| {
            verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::QuoteVerbNanteWh)
        });
    !degree && !indefinite && !split_nante
}

pub fn is_interrogative_word(token: &Token) -> bool {
    let nominal = token.is(pos::PRONOUN) || token.is(pos::ADNOMINAL) || token.is(pos::NOUN);
    if !(nominal || token.is(pos::ADVERB)) {
        return false;
    }
    (nominal && token.surface.starts_with('何'))
        || semantic_class::has_sym(token.surface.sym(), SemClass::InterrogativeWord)
        || semantic_class::has_sym(token.lemma_sym(), SemClass::InterrogativeWord)
}

fn concessive_cue(tokens: &[Token], index: usize, asks: bool, surface: ClassSet) -> bool {
    if surface.contains(SemClass::ConcessiveCueWord) {
        return true;
    }
    if !asks {
        return false;
    }
    let token = &tokens[index];
    let indefinite = token.surface.ends_with('か')
        || tokens.get(index + 1).is_some_and(|next| next.surface.as_ref() == "か")
        || (token.surface.as_ref() == "どう"
            && tokens.get(index + 1).is_some_and(|next| {
                semantic_class::has_sym(next.surface.sym(), SemClass::ConcessiveFollowParticle)
                    || (next.surface.as_ref() == "し"
                        && tokens.get(index + 2).is_some_and(|te| te.surface.as_ref() == "て")
                        && tokens.get(index + 3).is_some_and(|mo| mo.surface.as_ref() == "も"))
            }));
    !indefinite
}

fn recollection_cue(tokens: &[Token], index: usize) -> bool {
    semantic_class::has_sym(tokens[index].surface.sym(), SemClass::RecollectionSetting)
        && tokens.get(index + 1).is_some_and(|next| {
            next.is(pos::COMMA)
                || (next.is(pos::BINDING_PARTICLE)
                    && semantic_class::has_sym(next.surface.sym(), SemClass::MoWaSurface))
        })
}

fn is_person_class(token: &Token) -> bool {
    [SemClass::Person, SemClass::PersonPronoun].into_iter().any(|class| {
        semantic_class::has_sym(token.surface.sym(), class) || semantic_class::has_sym(token.lemma.sym(), class)
    })
}

fn thing_topic_cue(tokens: &[Token], index: usize) -> bool {
    let particle = &tokens[index];
    let marks_topic = (particle.is(pos::BINDING_PARTICLE) || particle.is(pos::CASE_PARTICLE))
        && semantic_class::has_sym(particle.surface.sym(), SemClass::GaMoWaSurface);
    let Some(head) = index.checked_sub(1).map(|before| &tokens[before]) else {
        return false;
    };
    let thing_head = (head.is(pos::NOUN_COMMON) && !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE))
        || head.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        || (head.is(pos::PRONOUN)
            && semantic_class::has_sym(head.lemma.sym(), SemClass::NonPersonPronoun));
    marks_topic && thing_head && !is_person_class(head)
}

fn definition_topic_cue(tokens: &[Token], index: usize) -> bool {
    let particle = &tokens[index];
    let marks_topic = (particle.is(pos::BINDING_PARTICLE) || particle.is(pos::CASE_PARTICLE))
        && semantic_class::has_sym(particle.surface.sym(), SemClass::GmodWaGaSurface);
    let Some(head) = index.checked_sub(1).map(|before| &tokens[before]) else {
        return false;
    };
    marks_topic
        && (head.is_surface(pos::NOMINALIZING_PARTICLE, "の")
            || head.is_koto_noun()
            || head.is(pos::PRONOUN)
            || semantic_class::has_sym(head.lemma.sym(), SemClass::DefinitionNoun))
}

fn marks_nominal_topic(tokens: &[Token], index: usize, markers: SemClass) -> bool {
    let particle = &tokens[index];
    let marks = (particle.is(pos::BINDING_PARTICLE) || particle.is(pos::CASE_PARTICLE))
        && semantic_class::has_sym(particle.surface.sym(), markers);
    let nominal_head = index.checked_sub(1).map(|before| &tokens[before]).is_some_and(|head| {
        !(head.is(pos::PARTICLE) || head.is(pos::VERB) || head.is(pos::AUX_VERB) || head.is(pos::ADJECTIVE))
    });
    marks && nominal_head
}

const QUESTION_LOOKAHEAD_SYMBOLS: usize = 4;

fn question_follows(tokens: &[Token], end: usize) -> bool {
    tokens
        .iter()
        .skip(end)
        .take(QUESTION_LOOKAHEAD_SYMBOLS)
        .take_while(|token| is_punctuation(token))
        .any(|token| token.surface.as_ref() == "?")
}

pub fn sentence_asks_question(tokens: &[Token], end: usize) -> bool {
    let end = end.min(tokens.len());
    let stop = tokens[end..]
        .iter()
        .position(Token::is_sentence_end_mark)
        .map_or(tokens.len(), |offset| end + offset);
    tokens.get(stop).is_some_and(Token::is_question_mark)
        || (stop > end && tokens[stop - 1].is_surface(pos::PARTICLE, "か"))
}

fn condition_cue(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
        || (token.is(pos::AUX_VERB)
            && semantic_class::has_sym(token.surface.sym(), SemClass::GmodConditionalAuxSurface))
}

fn hearsay_source_cue(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    let by_yoru = token.is(pos::VERB)
        && token.lemma_untagged() == "因る"
        && index.checked_sub(1).is_some_and(|before| tokens[before].is_surface(pos::CASE_PARTICLE, "に"));
    let by_source_wa = token.is_lemma(pos::BINDING_PARTICLE, "は")
        && !tokens.get(index + 1).is_some_and(|after| after.is_nai())
        && index.checked_sub(1).is_some_and(|de| tokens[de].surface.as_ref() == "で")
        && index.checked_sub(2).is_some_and(|source| {
            semantic_class::has_sym(tokens[source].lemma.sym(), SemClass::HearsaySource)
        });
    by_yoru || by_source_wa
}

fn reported_speech_cue(tokens: &[Token], index: usize) -> bool {
    explained_tte(tokens, index)
        || third_person_marked(tokens, index)
        || hearsay_source_cue(tokens, index)
}

fn explained_tte(tokens: &[Token], index: usize) -> bool {
    matches!(
        tokens.get(index.saturating_sub(2)..=index),
        Some([no, da, tte])
            if no.is(pos::NOMINALIZING_PARTICLE)
                && da.is_da_aux()
                && tte.is_tte_surface_quote()
    )
}

fn third_person_marked(tokens: &[Token], index: usize) -> bool {
    let marker = &tokens[index];
    let marks = marker.is_surface(pos::BINDING_PARTICLE, "は")
        || marker.is_surface(pos::BINDING_PARTICLE, "も")
        || marker.is_surface(pos::CASE_PARTICLE, "が");
    marks && index.checked_sub(1).is_some_and(|before| {
        let pluralized = tokens[before].is(pos::SUFFIX)
            && before.checked_sub(1).is_some_and(|host| names_third_person(&tokens[host]));
        names_third_person(&tokens[before]) || pluralized
    })
}

fn names_third_person(token: &Token) -> bool {
    let sym = token.lemma.sym();
    token.is(pos::NOUN_PROPER_PERSON)
        || [
            SemClass::ThirdPersonReference,
            SemClass::DeicticYatsuPronoun,
            SemClass::Person,
            SemClass::PersonSuffixWord,
            SemClass::HonorificSuffix,
        ]
        .into_iter()
        .any(|class| semantic_class::has_sym(sym, class))
}

fn topic_marked_cue(tokens: &[Token], index: usize) -> bool {
    marks_nominal_topic(tokens, index, SemClass::TailHa)
}

fn subject_marked_cue(tokens: &[Token], index: usize) -> bool {
    let genitive_subject = tokens[index].is_surface(pos::CASE_PARTICLE, "の")
        && tokens.get(index + 1).is_some_and(|next| next.is(pos::VERB) || next.is(pos::ADJECTIVE));
    genitive_subject || marks_nominal_topic(tokens, index, SemClass::GmodWaGaSurface)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum PairLinker {
    Ga,
    To,
}

const PAIR_LINKERS: [PairLinker; 2] = [PairLinker::Ga, PairLinker::To];

#[derive(Clone, Copy)]
struct PairMember {
    index: usize,
    linker: PairLinker,
}

fn pair_linker_at(tokens: &[Token], index: usize) -> Option<PairLinker> {
    let host = tokens.get(index)?;
    let linker = tokens.get(index + 1)?;
    if !host.is_concessive_pair_host() {
        None
    } else if linker.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") {
        Some(PairLinker::Ga)
    } else if linker.is(pos::PARTICLE) && linker.surface.as_ref() == "と" {
        let attempts = tokens.get(index + 2).is_some_and(|verb| verb.lemma_untagged() == "為る");
        (!attempts).then_some(PairLinker::To)
    } else {
        None
    }
}

fn clear_pair_gap(tokens: &[Token], from: usize, to: usize) -> bool {
    tokens.get(from..to).is_some_and(|gap| {
        gap.iter().all(|token| token.is(pos::COMMA) || (!is_punctuation(token) && !token.ends_predicate_clause()))
    })
}

fn stands_in_pair(tokens: &[Token], members: &[PairMember], position: usize) -> bool {
    let member = members[position];
    if member.linker == PairLinker::Ga || tokens[member.index].is_copula_volitional() {
        return true;
    }
    let partner_before = position
        .checked_sub(1)
        .map(|before| members[before])
        .is_some_and(|other| other.linker == member.linker && clear_pair_gap(tokens, other.index + 2, member.index));
    let partner_after = members
        .get(position + 1)
        .is_some_and(|other| other.linker == member.linker && clear_pair_gap(tokens, member.index + 2, other.index));
    partner_before || partner_after
}

fn closes_open_question(tokens: &[Token], index: usize) -> bool {
    is_punctuation(&tokens[index])
        || tokens[index].is_surface(pos::PARTICLE, "か")
        || condition_cue(tokens, index)
        || closes_indefinite_clause(tokens, index)
}

pub fn open_question_before(tokens: &[Token], end: usize) -> bool {
    let mut open = false;
    let mut asks_why = false;
    for index in 0..end.min(tokens.len()) {
        if closes_open_question(tokens, index) {
            open = false;
            asks_why = false;
        } else if why_cue(tokens, index) {
            asks_why = true;
        } else if clause_interrogative_cue(tokens, index, None) {
            open = true;
        }
    }
    open && !asks_why
}

const GOOD_ADJECTIVE_LEMMA: &str = "良い";

pub fn verb_chain_closes_in_conditional_good(tokens: &[Token], at: usize) -> bool {
    (at..tokens.len())
        .find(|&index| condition_cue(tokens, index) || !tokens[index].continues_verb_chain())
        .is_some_and(|index| {
            condition_cue(tokens, index)
                && tokens
                    .get(index + 1)
                    .is_some_and(|good| good.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, GOOD_ADJECTIVE_LEMMA))
        })
}

pub fn sentence_cue_before(tokens: &[Token], end: usize, cue: SentenceCue) -> bool {
    match cue {
        SentenceCue::Recollection => scans_true_before(tokens, end, is_sentence_stop, recollection_cue),
        SentenceCue::ThingTopic => scans_true_before(tokens, end, is_sentence_stop, thing_topic_cue),
        SentenceCue::DefinitionTopic => scans_true_before(tokens, end, is_sentence_stop, definition_topic_cue),
        SentenceCue::SubjectMarked => scans_true_before(tokens, end, is_sentence_stop, subject_marked_cue),
        SentenceCue::TopicMarked => scans_true_before(tokens, end, is_sentence_stop, topic_marked_cue),
        SentenceCue::HearsaySource => scans_true_before(tokens, end, is_sentence_stop, hearsay_source_cue),
        SentenceCue::QuestionAhead => question_follows(tokens, end),
        SentenceCue::ConditionBefore => scans_true_before(tokens, end, is_sentence_stop, condition_cue),
        SentenceCue::OpenQuestion => open_question_before(tokens, end),
    }
}

const CUE_INTERROGATIVE: u16 = 1 << 0;
const CUE_DEFINITE: u16 = 1 << 1;
const CUE_WHY: u16 = 1 << 2;
const CUE_CLAUSE: u16 = 1 << 3;
const CUE_WONDER: u16 = 1 << 4;
const CUE_CONCESSIVE: u16 = 1 << 5;
const CUE_HYPOTHETICAL: u16 = 1 << 6;
const CUE_EVENT: u16 = 1 << 7;
const CUE_DAROU_PAIR: u16 = 1 << 8;
const CUE_HABITUAL: u16 = 1 << 9;
const CUE_WH_SCOPE: u16 = 1 << 10;
const CUE_ADMIRING: u16 = 1 << 11;
const CUE_REPORTED: u16 = 1 << 12;
const CUE_INSISTED: u16 = 1 << 13;
const CUE_DEGREE_SCOPE: u16 = 1 << 14;
const CUE_GRANTED: u16 = 1 << 15;
const CUE_SENTENCE_BOUND: u16 =
    CUE_INTERROGATIVE | CUE_CONCESSIVE | CUE_GRANTED | CUE_HYPOTHETICAL | CUE_EVENT | CUE_HABITUAL | CUE_ADMIRING
    | CUE_REPORTED | CUE_INSISTED;

pub struct LineCues {
    states: Vec<u16>,
}

impl LineCues {
    pub fn of(tokens: &[Token]) -> Self {
        let mut states = vec![0u16; tokens.len() + 1];
        let mut carried = 0u16;
        let mut wh_open = false;
        let mut degree_open = false;
        for (index, token) in tokens.iter().enumerate() {
            let stops = is_sentence_stop(token);
            let punctuation = is_punctuation(token);
            let definite_break = is_definite_break(token);
            let asks = !stops && interrogative_cue(tokens, index);
            let surface = semantic_class::classes_of_sym(token.surface.sym());
            let mut raised = 0u16;
            let mut broken = 0u16;
            if stops {
                broken |= CUE_SENTENCE_BOUND;
                wh_open = false;
            } else {
                if asks {
                    raised |= CUE_INTERROGATIVE;
                    wh_open |= !is_indefinite_interrogative(tokens, index);
                    degree_open |= is_degree_interrogative(token);
                } else if wh_open
                    && (closes_indefinite_clause(tokens, index)
                        || closes_embedded_question(tokens, index)
                        || closes_whatever_noun(tokens, index))
                {
                    wh_open = false;
                }
                if concessive_cue(tokens, index, asks, surface) {
                    raised |= CUE_CONCESSIVE;
                }
                if surface.contains(SemClass::HypotheticalAdverb) {
                    raised |= CUE_HYPOTHETICAL;
                }
                if surface.contains(SemClass::GrantedAdverb) {
                    raised |= CUE_GRANTED;
                }
                if surface.contains(SemClass::EventCueAdverb) {
                    raised |= CUE_EVENT;
                }
                if surface.contains(SemClass::HabitualSetting) {
                    raised |= CUE_HABITUAL;
                }
                if surface.contains(SemClass::PcAdmiringAdverb) {
                    raised |= CUE_ADMIRING;
                }
                if reported_speech_cue(tokens, index) {
                    raised |= CUE_REPORTED;
                }
                if semantic_class::has_sym(token.lemma_sym(), SemClass::TteInsistCue) {
                    raised |= CUE_INSISTED;
                }
            }
            if definite_break {
                broken |= CUE_DEFINITE;
            } else if definite_interrogative_cue(tokens, index, surface) {
                raised |= CUE_DEFINITE;
            }
            if punctuation {
                broken |= CUE_WHY | CUE_CLAUSE | CUE_WONDER;
            } else {
                if surface.contains(SemClass::WhyInterrogativeWord) {
                    raised |= CUE_WHY;
                }
                if clause_interrogative_cue(tokens, index, None) {
                    raised |= CUE_CLAUSE;
                    let wonder_follows = tokens.get(index + 1).is_some_and(|next| {
                        semantic_class::has_text(&next.surface, SemClass::WonderIndefiniteParticle)
                    });
                    if !wonder_follows {
                        raised |= CUE_WONDER;
                    }
                } else if closes_indefinite_clause(tokens, index) {
                    broken |= CUE_WONDER;
                }
            }
            carried = (carried | raised) & !broken;
            degree_open &= wh_open;
            states[index + 1] = carried
                | if wh_open { CUE_WH_SCOPE } else { 0 }
                | if degree_open { CUE_DEGREE_SCOPE } else { 0 };
        }
        mark_darou_pair_states(&mut states, tokens);
        Self { states }
    }

    fn has(&self, end: usize, cue: u16) -> bool {
        self.states[end] & cue != 0
    }

    pub fn sentence_cues(&self, tokens: &[Token], end: usize) -> SentenceCues {
        let end = end.min(tokens.len());
        SentenceCues {
            wh_before: self.has(end, CUE_INTERROGATIVE),
            wh_scope_before: self.has(end, CUE_WH_SCOPE),
            degree_scope_before: self.has(end, CUE_DEGREE_SCOPE),
            wh_definite_before: self.has(definite_tail(tokens, end), CUE_DEFINITE),
            wh_clause_before: self.has(end, CUE_CLAUSE),
            wh_wonder_before: self.has(end, CUE_WONDER),
            why_clause_before: self.has(end, CUE_WHY),
            concessive_cue: self.has(end, CUE_CONCESSIVE | CUE_DAROU_PAIR),
            hypothetical_before: self.has(end, CUE_HYPOTHETICAL),
            granted_before: self.has(end, CUE_GRANTED),
            event_cue_before: self.has(end, CUE_EVENT),
            habitual_before: self.has(end, CUE_HABITUAL),
            admiring_before: self.has(end, CUE_ADMIRING),
            tte_reported: self.has(end, CUE_REPORTED),
            tte_insisted: self.has(end, CUE_INSISTED),
        }
    }
}

const MIN_DAROU_PAIRS: usize = 2;

fn pair_clause_start(tokens: &[Token], sentence_start: usize, first_member: usize) -> usize {
    tokens[sentence_start..first_member]
        .iter()
        .rposition(is_punctuation)
        .map_or(sentence_start, |offset| sentence_start + offset + 2)
}

fn mark_darou_pair_states(states: &mut [u16], tokens: &[Token]) {
    let count = tokens.len();
    let mut sentence_start = 0;
    while sentence_start <= count {
        let sentence_stop = (sentence_start..count)
            .find(|&index| is_sentence_stop(&tokens[index]))
            .unwrap_or(count);
        let members: Vec<PairMember> = (sentence_start..sentence_stop)
            .filter_map(|index| pair_linker_at(tokens, index).map(|linker| PairMember { index, linker }))
            .collect();
        for linker in PAIR_LINKERS {
            let paired: Vec<usize> = (0..members.len())
                .filter(|&position| members[position].linker == linker && stands_in_pair(tokens, &members, position))
                .map(|position| members[position].index)
                .collect();
            if paired.len() >= MIN_DAROU_PAIRS {
                let pair_start = pair_clause_start(tokens, sentence_start, paired[0]);
                for state in &mut states[pair_start..=sentence_stop] {
                    *state |= CUE_DAROU_PAIR;
                }
            }
        }
        sentence_start = sentence_stop + 1;
    }
}

#[derive(Clone, Copy, Default)]
pub struct NextVerbSkip {
    pub adverb: bool,
    pub comma: bool,
    pub elongation: bool,
}

impl NextVerbSkip {
    pub const NONE: Self = Self { adverb: false, comma: false, elongation: false };
    pub const ADVERB: Self = Self { adverb: true, comma: false, elongation: false };
    pub const COMMA: Self = Self { adverb: false, comma: true, elongation: false };
    pub const ELONGATION: Self = Self { adverb: false, comma: false, elongation: true };
}

pub fn or_symbol(closed: bool, next_kind: Option<BunsetsuKind>) -> bool {
    closed || next_kind == Some(BunsetsuKind::Symbol)
}

pub fn or_bracket(closed: bool, closing_bracket_only: bool) -> bool {
    closed || closing_bracket_only
}

pub fn ends_bare_after(kind: Option<BunsetsuKind>, is_comma: bool) -> bool {
    kind.is_none() || (kind == Some(BunsetsuKind::Symbol) && !is_comma)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PoliteClose {
    pub past: bool,
    pub negative: bool,
    pub renyou: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PoliteCloseCode {
    Plain,
    Past,
    Negative,
    PastNegative,
    Renyou,
    RenyouPast,
    RenyouNegative,
    RenyouPastNegative,
}

impl PoliteCloseCode {
    pub fn of(close: PoliteClose) -> Self {
        match (close.renyou, close.past, close.negative) {
            (false, false, false) => Self::Plain,
            (false, true, false) => Self::Past,
            (false, false, true) => Self::Negative,
            (false, true, true) => Self::PastNegative,
            (true, false, false) => Self::Renyou,
            (true, true, false) => Self::RenyouPast,
            (true, false, true) => Self::RenyouNegative,
            (true, true, true) => Self::RenyouPastNegative,
        }
    }

    pub fn close(self) -> PoliteClose {
        let (renyou, past, negative) = match self {
            Self::Plain => (false, false, false),
            Self::Past => (false, true, false),
            Self::Negative => (false, false, true),
            Self::PastNegative => (false, true, true),
            Self::Renyou => (true, false, false),
            Self::RenyouPast => (true, true, false),
            Self::RenyouNegative => (true, false, true),
            Self::RenyouPastNegative => (true, true, true),
        };
        PoliteClose { past, negative, renyou }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AfterBreakMood {
    Fragment,
    Request,
    Statement,
    Narration,
    Reason,
}

#[derive(Clone, Copy)]
pub struct AfterSoftBreak<'a> {
    pub lazy: crate::transfer::context::LazyFacts<'a>,
    pub after: usize,
}

#[derive(Clone, Copy)]
pub enum QuoteCue {
    Reaction,
    Naru,
    Ieba,
    Suru,
    MeansVerb,
    PerceiveVerb,
    NaruNegated,
    FormalNominal,
    DoingThing,
    WakeNaiIdiom,
    Hazu,
    TimeHead,
    BeforeHead,
    PresumptiveHead,
    ResemblanceStem,
    Shireru,
    Yobu,
    Object,
    Speech,
    QuoteSubject,
    UncertainVerb,
    Evaluative,
    NiAhead,
    NextPredicateDepends,
    NextPredicateHasPassive,
    TokaFollows,
    TeMorauReceiver,
    KaraOrder,
    NanteAsk,
    NextKotoNai,
    FactiveVerb,
    RemoteCopulaQuote,
    WishVerb,
}

impl QuoteCue {
    pub const fn bit(self) -> u64 {
        1 << self as u64
    }
}

#[derive(Clone, Default)]
pub struct NextContext<'a> {
    pub next_verb_cache: std::cell::OnceCell<crate::case_frame::NextVerb>,
    pub site: ClauseSite,
    pub content_first_token: Option<&'a Token>,
    pub content_last_token: Option<&'a Token>,
    pub content_second_token: Option<&'a Token>,
    pub token_after_ni_verb: Option<&'a Token>,
    pub function_first_token: Option<&'a Token>,
    pub function_tokens: &'a [Token],
    pub bare_te_before_verb: bool,
    pub object_idiom: bool,
    pub dictionary: Option<&'a crate::dictionary::Dictionary>,
    pub next_next_kind: Option<BunsetsuKind>,
    pub next_next_content_first_token: Option<&'a Token>,
    pub state_after_next_next: bool,
    pub bracket_modifies_noun: bool,
    pub bracket_opens_head: bool,
    pub sentence: SentenceCues,
    pub quote: QuoteFollow<'a>,
    pub follow: FollowCues<'a>,
    pub lazy: crate::transfer::context::LazyFacts<'a>,
}

impl std::ops::Deref for NextContext<'_> {
    type Target = ClauseSite;

    fn deref(&self) -> &ClauseSite {
        &self.site
    }
}

#[derive(Clone, Copy, Default)]
pub struct NextPunct {
    pub is_exclaim_punct: bool,
    pub punct_run_has_question: bool,
    pub ellipsis_only_next: bool,
}

#[derive(Clone, Copy, Default)]
pub struct SentenceCues {
    pub wh_before: bool,
    pub wh_scope_before: bool,
    pub degree_scope_before: bool,
    pub wh_definite_before: bool,
    pub wh_clause_before: bool,
    pub wh_wonder_before: bool,
    pub why_clause_before: bool,
    pub concessive_cue: bool,
    pub hypothetical_before: bool,
    pub granted_before: bool,
    pub event_cue_before: bool,
    pub habitual_before: bool,
    pub admiring_before: bool,
    pub tte_reported: bool,
    pub tte_insisted: bool,
}

impl SentenceCues {
    pub fn final_tte_ending(self, unmarked: FrameEnding) -> FrameEnding {
        if self.tte_reported {
            FrameEnding::HEARSAY
        } else if self.tte_insisted {
            ir::insistent(ir::QuoteMood::Declarative)
        } else {
            unmarked
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct QuoteFollow<'a> {
    pub tte_quote_withheld: bool,
    pub copula_quote_withheld: bool,
    pub facts: crate::transfer::context::NextFacts<'a>,
    pub nominal_head: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NoKaNext {
    #[default]
    Other,
    End,
    Continues,
    Inverted,
    Interjection,
    DotsPlain,
    DotsEmbedded,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MainClause {
    #[default]
    Other,
    PastPlain,
    PastNegated,
    PastRegret,
    PastSurprise,
    PastPerceiving,
    PastUnrealised,
    Conjecture,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AdjacentMainClause {
    #[default]
    Other,
    Finding,
    Action,
    Ongoing,
    Consequent,
    Descriptive,
}

#[derive(Clone, Copy, Default)]
pub struct FollowCues<'a> {
    pub facts: crate::transfer::context::NextFacts<'a>,
    pub force_not_that: bool,
    pub orphan_no_follows: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThoughtFollow {
    Tara,
    Past,
    Held,
    Joined,
    Unforeseen,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WonderIdiom {
    Bare,
    Na,
    Jul,
    Sip,
    Gat,
}

pub fn classify_thought_follow(function: &[Token]) -> ThoughtFollow {
    let is_past_ta = |token: &Token| {
        token.is_ta_aux() && !token.form.is(JaForm::Conditional)
    };
    if let [tara] = function
        && tara.is_lemma(pos::AUX_VERB, "たら")
        && tara.form.is(JaForm::Conditional)
    {
        return ThoughtFollow::Tara;
    }
    let progressive = predicate_chain::progressive_prefix_len(function, 0);
    let skipped = progressive.unwrap_or_else(|| completive_prefix_len(function));
    let polite = usize::from(function.get(skipped).is_some_and(Token::is_masu));
    if function.get(skipped + polite).is_some_and(is_past_ta) {
        return if progressive.is_some() { ThoughtFollow::Held } else { ThoughtFollow::Past };
    }
    if progressive.is_none() && is_joined_thought(function) {
        return ThoughtFollow::Joined;
    }
    if unforeseen_aspect_len(function).is_some() {
        return ThoughtFollow::Unforeseen;
    }
    ThoughtFollow::Other
}

pub fn unforeseen_aspect_len(function: &[Token]) -> Option<usize> {
    let aspect = attempted_or_added_aspect_len(function)
        .unwrap_or_else(|| thought_aspect_len(function));
    let rest = &function[aspect..];
    let rest = &rest[usize::from(rest.first().is_some_and(Token::is_masu))..];
    let (negation, after) = rest.split_first()?;
    if !(negation.is_lemma(pos::AUX_VERB, "ない") || negation.is_lemma(pos::AUX_VERB, "ず")) {
        return None;
    }
    let polite_past = after.first().is_some_and(|token| token.is_lemma(pos::AUX_VERB, "です"));
    after[usize::from(polite_past)..]
        .first()
        .is_some_and(|token| token.is_ta_aux() && !token.form.is(JaForm::Conditional))
        .then_some(aspect)
}

fn attempted_or_added_aspect_len(function: &[Token]) -> Option<usize> {
    let [te, rest @ ..] = function else {
        return None;
    };
    let focus = usize::from(rest.first()?.is_lemma(pos::BINDING_PARTICLE, "も"));
    let auxiliary = rest.get(focus)?;
    let tries = auxiliary.is_lemma(pos::VERB_NON_INDEPENDENT, "見る");
    let lasts = focus == 1 && predicate_chain::is_iru_auxiliary(auxiliary);
    (te.is_te_de() && (tries || lasts)).then_some(focus + 2)
}

fn is_joined_thought(function: &[Token]) -> bool {
    match function {
        [te, rest @ ..] if te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") => {
            rest.iter().all(|next| next.is(pos::FINAL_PARTICLE))
        }
        _ => false,
    }
}

fn completive_prefix_len(function: &[Token]) -> usize {
    match function {
        [chau, ..] if chau.is_lemma(pos::AUX_VERB, "ちゃう") => 1,
        [te, shimau, ..] if te.is_te_de() && shimau.is_lemma(pos::VERB_NON_INDEPENDENT, "仕舞う") => 2,
        _ => 0,
    }
}

pub fn thought_aspect_len(function: &[Token]) -> usize {
    predicate_chain::progressive_prefix_len(function, 0).unwrap_or_else(|| completive_prefix_len(function))
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WonderedClause {
    pub volitional: bool,
    pub interrogative: bool,
    pub negated: bool,
    pub potential: bool,
    pub favour: Option<WonderedFavour>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WonderedFavour {
    Plain,
    Honorific,
}

impl WonderedClause {
    fn is_open(self, follow: ThoughtFollow) -> bool {
        self.interrogative
            || self.negated
                && (follow == ThoughtFollow::Joined
                    || self.favour == Some(WonderedFavour::Honorific)
                    || (self.potential || self.favour.is_some()) && follow == ThoughtFollow::Held)
    }
}

pub fn wonder_idiom(clause: WonderedClause, follow: Option<ThoughtFollow>) -> Option<WonderIdiom> {
    match follow? {
        _ if clause.volitional => Some(WonderIdiom::Bare),
        ThoughtFollow::Tara => Some(WonderIdiom::Na),
        ThoughtFollow::Other | ThoughtFollow::Unforeseen => None,
        settled if clause.is_open(settled) => Some(WonderIdiom::Bare),
        ThoughtFollow::Past | ThoughtFollow::Held | ThoughtFollow::Joined => Some(WonderIdiom::Jul),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuoteGovernor {
    Thought,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactiveToReading {
    Factive,
    Condition,
}

fn is_thought_governor(verb: &Token) -> bool {
    semantic_class::has_sym(verb.lemma.untagged_sym(), SemClass::WonderFollow)
}

pub fn is_say_passive_pair(verb: &Token, aux: &Token) -> bool {
    verb.lemma.as_ref() == "言う"
        && aux.is(pos::AUX_VERB)
        && semantic_class::has_exact_lemma(aux, SemClass::ReruLemma)
}

impl<'a> NextContext<'a> {
    pub fn lone_head_noun(&self) -> Option<&'a Token> {
        self.content_first_token
            .filter(|_| self.next_is_nominal() && self.content_second_token.is_none())
    }

    pub fn nante_clause_quote(&self) -> bool {
        self.quote.nante_quote() || (self.quote.licenses_tte_quote() && !self.quote_target_potential())
    }

    pub fn is_say_passive(&self) -> bool {
        matches!(
            (self.content_first_token, self.function_first_token),
            (Some(verb), Some(aux)) if is_say_passive_pair(verb, aux)
        )
    }

    pub fn is_say_concessive(&self) -> bool {
        let tail = match self.function_tokens {
            [aux, rest @ ..] if aux.is_passive_aux() => rest,
            all => all,
        };
        self.content_first_token.is_some_and(Token::is_say_verb)
            && matches!(tail, [te, focus @ ..] if te.is_te_de_conjunctive_particle()
                && focus.iter().all(|token| token.is(pos::BINDING_PARTICLE)))
    }

    pub fn reason_quoted(&self) -> Option<crate::transfer::ir::FrameEnding> {
        self.quote.reason_quoted(self.is_say_concessive())
    }

    pub fn as_nominal_head(&mut self) {
        self.next_verb_cache.take();
        self.site.as_nominal_head();
    }

    pub fn next_is_thought_verb(&self) -> bool {
        self.next_verb_token(NextVerbSkip::ADVERB)
            .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::ThinkFollowFeel))
    }

    pub fn next_verb_token(&self, skip: NextVerbSkip) -> Option<&'a Token> {
        let beyond = || {
            (self.next_next_kind == Some(BunsetsuKind::Predicate))
                .then_some(self.next_next_content_first_token)
                .flatten()
        };
        if skip.elongation
            && self.content_first_token.is_some_and(|t| {
                t.is(pos::SUPPLEMENTARY_SYMBOL)
                    && semantic_class::has_sym(t.surface.sym(), SemClass::ProlongedMarkSurface)
            })
        {
            return beyond();
        }
        match self.kind() {
            Some(BunsetsuKind::Predicate) => self.content_first_token,
            Some(BunsetsuKind::Adverbial) if skip.adverb => beyond(),
            _ if skip.comma && self.is_comma() => beyond(),
            _ => None,
        }
    }

    pub fn quote_verb_in_reach(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, index)| {
            super::kakari::quote_verb_follows(env.tokens, env.segments, index)
        })
    }

    pub fn next_is_speech_verb(&self) -> bool {
        let is_speech = |t: &Token| semantic_class::has_exact_lemma(t, SemClass::SpeechVerbLemma);
        (self.kind() == Some(BunsetsuKind::Predicate) && self.content_first_token.is_some_and(is_speech))
            || (self.kind() == Some(BunsetsuKind::Adverbial)
                && self.next_next_content_first_token.is_some_and(is_speech))
    }

    pub fn is_quote_subject(&self) -> bool {
        if self.kind() != Some(BunsetsuKind::Nominal) {
            return false;
        }
        if self
            .content_first_token
            .is_some_and(|t| t.is(pos::NOUN_PROPER) || t.is(pos::PRONOUN))
        {
            return true;
        }
        self.next_next_kind == Some(BunsetsuKind::Predicate)
            && self
                .next_next_content_first_token
                .is_some_and(|t| predicate_chain::quote_verb_licenses_tte(std::slice::from_ref(t)))
            && !self.content_first_token.is_some_and(|t| {
                semantic_class::has_text(t.lemma.text(), SemClass::QuoteSubjectFormalNoun)
            })
    }

    pub fn is_verbal_noun_predicate(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Predicate)
            && self.content_first_token.is_some_and(|t| t.is(pos::NOUN))
            && self.content_last_token.is_some_and(|t| t.lemma.as_ref() == "為る")
    }

    pub fn names_felt_state(&self) -> bool {
        self.content_second_token.is_none()
            && self.content_first_token.is_some_and(|t| {
                t.is(pos::NOUN)
                    && (semantic_class::has_sym(t.lemma.sym(), SemClass::CausalDeAuxShapedLemma)
                        || semantic_class::has(t.lemma.text(), SemClass::PquoteEmotionLemma))
            })
            && self.function_first_token.is_none_or(|t| {
                t.is_da_or_desu_aux() || t.is(pos::FINAL_PARTICLE)
            })
    }

    pub fn evaluates_quote_nominally(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Nominal)
            && !self.is_comma()
            && self.content_first_token.is_some_and(|t| {
                t.is(pos::ADJECTIVAL_NOUN)
                    || semantic_class::has_exact_lemma(t, SemClass::QuoteCueEvaluativeNominal)
            })
            && self
                .function_first_token
                .is_none_or(|t| t.is(pos::AUX_VERB) || t.is(pos::FINAL_PARTICLE))
    }

    pub fn attends_quote_verb(&self) -> bool {
        let names_quote = self
            .function_first_token
            .is_some_and(|t| {
                t.is_lemma(pos::CASE_PARTICLE, "を") || t.is_no_case_particle() || t.is_da_or_desu_aux()
            });
        self.is_quote_subject() && !names_quote
    }

    pub fn darou_quote_site(&self) -> DarouQuoteSite {
        DarouQuoteSite {
            wondering: self.sentence.wh_wonder_before,
            sentence_final: self.is_final_or_bracket(),
            comma: self.is_comma(),
            next_kind: self.kind(),
            quote_verb: self.quote_verb_governs().is_some(),
            clause_follows: self.quote.tte_clause_follows(),
            say_next: self.content_first_token.is_some_and(|t| t.is_lemma(pos::VERB, "言う")),
            suppose_next: self.content_first_token.is_some_and(|t| {
                t.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
                    && (t.form.is(JaForm::Terminal)
                        || t.form.is(JaForm::Adnominal)
                        || self.function_first_token.is_some_and(|f| {
                            f.is_te_de() || f.is_ta_aux() || f.is_masu()
                        }))
            }),
            concessive_next: self.content_first_token.is_some_and(|t| {
                semantic_class::has_exact_lemma(t, SemClass::DarouConcessiveNextLemma)
            }),
            formal_next: self.kind() == Some(BunsetsuKind::Nominal)
                && self.content_first_token.is_some_and(|t| {
                    t.is(pos::NOUN) && semantic_class::has_exact_lemma(t, SemClass::DarouFormalNoun)
                }),
            quote_after_break: self.quote.quote_after_break(),
        }
    }

    pub fn quote_next(&self) -> nominal_chain::QuoteNextContext<'_> {
        nominal_chain::QuoteNextContext::live(self)
    }

    fn content_lemma_in(&self, class: SemClass) -> bool {
        self.content_first_token.is_some_and(|t| semantic_class::has_exact_lemma(t, class))
    }

    fn content_lemma_sym_in(&self, class: SemClass) -> bool {
        self.content_first_token.is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), class))
    }

    fn content_sense_free_in(&self, class: SemClass) -> bool {
        self.content_first_token.is_some_and(|t| semantic_class::has_sense_free(&t.lemma, class))
    }

    pub fn quote_cue(&self, cue: QuoteCue) -> bool {
        let predicate = self.kind() == Some(BunsetsuKind::Predicate);
        let nominal = self.kind() == Some(BunsetsuKind::Nominal);
        match cue {
            QuoteCue::Reaction => self.punct.is_exclaim_punct || self.is_question_punct(),
            QuoteCue::Naru => predicate && self.content_lemma_in(SemClass::QuoteCueNaru),
            QuoteCue::Ieba => self.content_lemma_sym_in(SemClass::QuoteCueIeba),
            QuoteCue::Suru => predicate && self.content_lemma_in(SemClass::QuoteCueSuru),
            QuoteCue::PerceiveVerb => {
                predicate
                    && self.content_first_token.is_some_and(|t| {
                        t.has_perceive_lemma()
                            || (semantic_class::has_exact_lemma(t, SemClass::QuoteCuePerceiveThink)
                                && semantic_class::starts_with_class(
                                    t.surface.as_ref(),
                                    SemClass::QuoteCuePerceiveSurface,
                                ))
                    })
            }
            QuoteCue::MeansVerb => {
                predicate
                    && self.content_first_token.is_some_and(|t| {
                        let sym = t.lemma.sym();
                        (semantic_class::has_sym(sym, SemClass::QuoteCueMeansGood)
                            && (t.form.is(JaForm::Terminal)
                                || t.form.is(JaForm::Adnominal)
                                || t.form == CForm::CONTINUATIVE_SOKUONBIN))
                            || semantic_class::has_sym(sym, SemClass::QuoteCueMeansVerb)
                    })
            }
            QuoteCue::NaruNegated => {
                predicate
                    && self.content_lemma_in(SemClass::QuoteCueNaru)
                    && self
                        .function_first_token
                        .is_some_and(|t| t.is_lemma(pos::AUX_VERB, "ない") || t.is_masu_irrealis())
            }
            QuoteCue::FormalNominal => {
                matches!(self.kind(), Some(BunsetsuKind::Nominal | BunsetsuKind::Predicate))
                    && self.content_first_token.is_some_and(|t| t.is(pos::NOUN))
                    && self.content_lemma_in(SemClass::QuoteCueFormalNominal)
            }
            QuoteCue::DoingThing => {
                nominal
                    && self.content_first_token.is_some_and(|t| t.is(pos::NOUN_COMMON_GENERAL))
                    && self.content_lemma_sym_in(SemClass::QuoteCueDoingThing)
            }
            QuoteCue::WakeNaiIdiom => {
                nominal
                    && self.content_first_token.is_some_and(|t| t.is(pos::NOUN))
                    && self.content_sense_free_in(SemClass::QuoteCueWakeNaiIdiom)
                    && self.next_next_kind == Some(BunsetsuKind::Predicate)
                    && self.next_next_content_first_token.is_some_and(|t| {
                        let untagged = t.lemma_untagged();
                        (t.is(pos::ADJECTIVE)
                            && semantic_class::has(untagged, SemClass::QuoteCueWakeNaiAdjective))
                            || (t.is(pos::VERB)
                                && (t.has_exist_lemma()
                                    || semantic_class::has(untagged, SemClass::QuoteCueWakeNaiVerb)))
                    })
            }
            QuoteCue::Hazu => {
                nominal
                    && self.content_first_token.is_some_and(|t| t.is(pos::NOUN))
                    && self.content_sense_free_in(SemClass::QuoteCueHazu)
            }
            QuoteCue::TimeHead => {
                nominal && self.content_first_token.is_some_and(predicate_chain::is_time_head_noun)
            }
            QuoteCue::BeforeHead => {
                nominal
                    && self.content_first_token.is_some_and(|t| t.is_lemma(pos::NOUN, "前"))
                    && !self.function_first_token.is_some_and(|t| t.surface.as_ref() == "の")
            }
            QuoteCue::PresumptiveHead => {
                nominal && self.content_first_token.is_some_and(predicate_chain::is_presumptive_head_noun)
            }
            QuoteCue::ResemblanceStem => {
                nominal
                    && self.content_first_token.is_some_and(|t| t.is(pos::ADJECTIVAL_NOUN_AUX_STEM))
                    && self.content_lemma_in(SemClass::QuoteCueResemblanceStem)
            }
            QuoteCue::Shireru => self.next_is_shireru(),
            QuoteCue::Yobu => predicate && self.content_lemma_in(SemClass::QuoteCueYobu),
            QuoteCue::Object => {
                nominal
                    && self.function_first_token.is_some_and(|t| {
                        t.is(pos::CASE_PARTICLE)
                            && semantic_class::has_sym(t.surface_sym(), SemClass::QuoteCueObject)
                    })
            }
            QuoteCue::Speech => self.next_is_speech_verb(),
            QuoteCue::QuoteSubject => self.is_quote_subject(),
            QuoteCue::UncertainVerb => {
                predicate && self.content_first_token.is_some_and(predicate_chain::is_uncertain_verb)
            }
            QuoteCue::Evaluative => self.next_is_evaluative(),
            QuoteCue::NiAhead => self.ni_ahead(),
            QuoteCue::NextPredicateDepends => self.next_predicate_depends(),
            QuoteCue::NextPredicateHasPassive => self.next_predicate_has_passive(),
            QuoteCue::TokaFollows => self.toka_follows(),
            QuoteCue::TeMorauReceiver => self.te_morau_receiver(),
            QuoteCue::KaraOrder => self.kara_order(),
            QuoteCue::NanteAsk => self.nante_ask(),
            QuoteCue::NextKotoNai => self.next_koto_nai(),
            QuoteCue::FactiveVerb => self.next_is_factive_verb(),
            QuoteCue::RemoteCopulaQuote => self
                .remote_quote_governor(predicate_chain::quote_verb_licenses_remote_copula)
                .is_some(),
            QuoteCue::WishVerb => {
                predicate && self.content_first_token.is_some_and(Token::has_wish_lemma)
            }
        }
    }

    pub fn next_is_factive_verb(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Predicate)
            && self.content_lemma_in(SemClass::QuoteVerbFactive)
            && !self.function_first_token.is_some_and(is_voice_aux)
    }

    pub fn factive_to_reading(&self, predicate_end: Option<&Token>) -> Option<FactiveToReading> {
        if !self.next_is_factive_verb() {
            return None;
        }
        let function = self.function_tokens;
        let unambiguous_quote = predicate_end
            .is_some_and(|end| end.is_da_or_desu_aux() || end.is_ta_aux());
        let adjectival = function.iter().any(|token| token.is(pos::SUFFIX_ADJECTIVAL));
        let negative = predicate_chain::voice::is_negative_aux;
        let negated_after_negation =
            predicate_end.is_some_and(negative) && function.iter().any(negative);
        let plain_before_to = predicate_end.is_some_and(|end| end.form.is(JaForm::Terminal));
        let condition = adjectival
            || negated_after_negation
            || self.ends_plain_nonpast_sentence()
            || self.to_clause_inquires()
            || (plain_before_to && self.factive_verb_is_simple_nonpast());
        if unambiguous_quote || !condition {
            Some(FactiveToReading::Factive)
        } else {
            Some(FactiveToReading::Condition)
        }
    }

    fn factive_verb_is_simple_nonpast(&self) -> bool {
        !self.function_tokens.iter().any(|token| {
            token.is_ta_aux()
                || token.is_lemma(pos::AUX_VERB, "てる")
                || token.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        })
    }

    fn to_clause_inquires(&self) -> bool {
        let Some((env, index)) = self.lazy.env_and_index() else {
            return false;
        };
        let Some(clause) = env.segments.get(index) else {
            return false;
        };
        let tokens = &env.tokens[clause.span.start..clause.span.end];
        let inquiry = clause.kind == BunsetsuKind::Predicate
            && tokens.iter().any(|token| {
                semantic_class::has_exact_lemma(token, SemClass::ToInquiryConditionVerb)
            });
        let voiced = tokens.iter().any(|token| {
            token.is_passive_aux()
                || token.is_causative_aux()
                || token.is_godan_potential_verb()
                || semantic_class::has_sym(token.lemma.sym(), SemClass::PotentialMarker)
        });
        inquiry && !voiced && !clause_has_own_subject(&env, index)
    }

    fn ends_plain_nonpast_sentence(&self) -> bool {
        let mut inflected = self.function_tokens.iter().filter(|token| !token.is(pos::FINAL_PARTICLE));
        let terminal = match (inflected.next(), inflected.next()) {
            (None, _) => self.content_last_token,
            (Some(masu), None) if masu.is_masu() => Some(masu),
            _ => None,
        };
        let sentence_ends = self.next_next_kind.is_none()
            || self.next_next_content_first_token.is_some_and(Token::is_sentence_end_mark);
        terminal.is_some_and(|token| token.form.is(JaForm::Terminal)) && sentence_ends
    }

    pub fn next_is_evaluative_nominal(&self) -> bool {
        if self.is_comma() || self.kind() != Some(BunsetsuKind::Nominal) {
            return false;
        }
        let Some(first) = self.content_first_token else {
            return false;
        };
        if self.function_first_token.is_some_and(|t| {
            !(t.is(pos::AUX_VERB)
                || t.is(pos::FINAL_PARTICLE)
                || t.is(pos::CONJUNCTIVE_PARTICLE)
                || t.is_sentence_end_mark())
        }) {
            return false;
        }
        if semantic_class::has_sym(first.surface.sym(), SemClass::EvaluativeNominalSurface) {
            return true;
        }
        match first.surface.as_ref() {
            "久し" => self.content_second_token.is_some_and(|t| t.surface.as_ref() == "ぶり"),
            "気持ち" => {
                self.function_first_token.is_none()
                    && self.next_next_kind == Some(BunsetsuKind::Predicate)
                    && self
                        .next_next_content_first_token
                        .is_some_and(|t| t.lemma.as_ref() == "良い")
            }
            _ => first.is(pos::ADJECTIVAL_NOUN) || first.is(pos::NOUN_COMMON),
        }
    }

    pub fn next_is_adverbial_ni(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Nominal)
            && !self.is_comma()
            && self.content_last_token.is_some_and(|last| last.is_ni_case_or_copula())
    }

    pub fn next_is_vocative(&self) -> bool {
        if self.is_comma() || self.kind() != Some(BunsetsuKind::Nominal) || self.function_first_token.is_some() {
            return false;
        }
        let Some(first) = self.content_first_token else {
            return false;
        };
        let suffix = self.content_last_token.is_some_and(|second| {
            second.is(pos::SUFFIX) && semantic_class::has_sym(second.surface.sym(), SemClass::VocativeSuffix)
        });
        let all_katakana = first.surface.chars().count() >= 2
            && first.surface.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'));
        first.is(pos::NOUN_PROPER_PERSON)
            || suffix
            || semantic_class::has_sym(first.surface.sym(), SemClass::VocativeAddressWord)
            || (all_katakana && first.is(pos::NOUN))
    }

    fn next_is_evaluative(&self) -> bool {
        if self.is_comma() {
            return false;
        }
        let Some(first) = self.content_first_token else {
            return false;
        };
        if first.has_nai_or_exist_lemma()
            || semantic_class::starts_with_class(first.surface.as_ref(), SemClass::ResignationPrefix)
        {
            return false;
        }
        match self.kind() {
            Some(BunsetsuKind::Predicate) => {
                let negated = self.function_first_token.is_some_and(|t| {
                    t.is_nai()
                        || t.is_masu_irrealis()
                });
                (first.is(pos::ADJECTIVE)
                    && (first.form.is(JaForm::Terminal)
                        || first.form.is(JaForm::Adnominal)
                        || negated))
                    || semantic_class::has_exact_lemma(first, SemClass::QuoteCueEvaluativeVerb)
                    || (semantic_class::has_exact_lemma(first, SemClass::QuoteCueEvaluativeIru)
                        && self.function_first_token.is_some_and(|t| t.is_lemma(pos::AUX_VERB, "られる")))
                    || self.function_first_token.is_some_and(|t| {
                        t.is_lemma(pos::AUX_VERB, "ない")
                            || t.is_masu_irrealis()
                    })
            }
            Some(BunsetsuKind::Nominal) => {
                semantic_class::has_exact_lemma(first, SemClass::QuoteCueEvaluativeNominal)
                    || first.is(pos::ADJECTIVAL_NOUN)
            }
            _ => false,
        }
    }

    fn ni_verb_token(&self) -> Option<&'a Token> {
        if self.kind() != Some(BunsetsuKind::Predicate) {
            return None;
        }
        ni_verb_of(self.content_first_token, self.content_second_token)
    }

    fn next_verb(&self) -> crate::case_frame::NextVerb {
        *self.next_verb_cache.get_or_init(|| self.build_next_verb())
    }

    fn build_next_verb(&self) -> crate::case_frame::NextVerb {
        use crate::case_frame::{self, NextVerb};
        let passive = self
            .function_first_token
            .is_some_and(|t| t.is_passive_aux());
        let causative = self
            .function_first_token
            .is_some_and(|t| t.is_causative_aux());
        let mut next = NextVerb {
            passive,
            causative,
            te_morau: self.next_is_te_morau(),
            te_morau_causative: self.te_morau_causative(),
            te_morau_receive: self.te_morau_receive(),
            te_hoshii: self.next_is_te_hoshii(),
            te_ageru: self.next_is_te_ageru(),
            morau_listener: self.morau_listener(),
            hodo_negated: self.hodo_negated_ahead(),
            past: self.function_first_token.is_some_and(|t| t.is_ta_aux()),
            adnominal: self.function_first_token.is_none()
                && self.next_next_kind == Some(BunsetsuKind::Nominal),
            te_link: self.bare_te_before_verb || self.next_te_state_link(),
            object_idiom: self.object_idiom,
            ability_governs: self.ability_governs(),
            ..NextVerb::default()
        };
        if let Some(verb) = self.ni_verb_token() {
            let lemma = verb.lemma.as_ref();
            let table_lemma = if lemma == "会う" && passive && verb.surface.starts_with('遭') {
                "遭われる"
            } else if verb.is(pos::VERB)
                && lemma == "言う"
                && verb.conjugation_type.is(ctype::SHIMO_ICHIDAN)
                && (verb.surface.starts_with("言え") || verb.surface.starts_with("いえ"))
            {
                "言える"
            } else if verb.is(pos::VERB_NON_INDEPENDENT)
                && semantic_class::has_sym(verb.lemma.sym(), SemClass::SuruAuxLemma)
            {
                "為る"
            } else {
                verb.lemma.as_str()
            };
            let orthographic = orthographic_verb_key(verb);
            next.lemma = orthographic
                .and_then(case_frame::intern_lemma)
                .or_else(|| case_frame::intern_lemma(table_lemma));
            next.honorific = self.content_first_token.is_some_and(|t| !std::ptr::eq(t, verb));
            let sahen_noun = is_sahen_noun_head(verb, self.token_after_ni_verb);
            next.lemma_text = sense_government_key_of(verb, sahen_noun);
            let headword = headword_government_of(verb, sahen_noun);
            next.headword_text = headword.key();
            next.ungoverned = crate::transfer::bunsetsu::is_ungoverned_compound_verb("に", verb);
            if !passive && !causative && !next.ungoverned {
                next.sense_government = next.lemma_text;
            }
            next.sense_governor = next.sense_government;
            next.headword_argument_governor =
                (!next.ungoverned && !headword.text.is_empty()).then_some(next.headword_text);
            next.adjacent = verb.is(pos::VERB) || sahen_noun;
            next.intransitive = is_active_intransitive(verb, sahen_noun, passive || causative);
            if next.adjacent {
                next.classes = governing_verb_classes(verb);
            }
            let think = next.has_class(SemClass::QuoteVerbThink);
            next.ka_suffix = self.function_first_token.is_some_and(|t| t.is(pos::PARTICLE) && t.surface.as_ref() == "か")
                && self.next_next_kind == Some(BunsetsuKind::Nominal)
                && self.next_next_content_first_token.is_some_and(|t| t.is(pos::SUFFIX));
            next.yu_single = verb.surface.as_ref() == "ゆ";
            next.negative_zu = self.function_first_token.is_some_and(|t| t.is_lemma(pos::AUX_VERB, "ず"));
            next.zonbun = self.next_next_content_first_token.is_some_and(|t| t.lemma.as_ref() == "存分");
            next.sahen_nonthink = sahen_noun && !think;
            next.adjectival_suffix = self.function_first_token.is_some_and(|t| t.is(pos::SUFFIX_ADJECTIVAL));
        } else if let Some(remote) = self.remote_governor() {
            next.headword_argument_governor = remote.headword_key;
            next.sense_governor =
                if remote.takes_object { remote.sense_key } else { Default::default() };
            next.intransitive = remote.intransitive;
            next.far_governor_classes = remote.classes;
        }
        next.ni_frame = case_frame::verb_frame(&next);
        next
    }

    pub fn quote_verb_governs(&self) -> Option<QuoteGovernor> {
        let thought_next = self.thought_follow().is_some()
            || (self.kind() == Some(BunsetsuKind::Predicate)
                && self.content_first_token.is_some_and(is_thought_governor));
        let adjacent = self.quote.darou_quote_verb() || self.quote.licenses_tte_quote() || thought_next;
        if !adjacent {
            return self.remote_quote_verb_governs();
        }
        Some(if thought_next { QuoteGovernor::Thought } else { QuoteGovernor::Other })
    }

    fn quote_modifies_formal_head(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Nominal)
            && !self.is_comma()
            && self.quote_cue(QuoteCue::FormalNominal)
    }

    fn remote_quote_verb_governs(&self) -> Option<QuoteGovernor> {
        self.remote_quote_governor(|content, _| {
            predicate_chain::quote_verb_licenses_tte(content)
                || content.first().is_some_and(|verb| {
                    semantic_class::has_sym(verb.lemma.sym(), SemClass::QuoteVerbDarou)
                })
        })
    }

    fn remote_quote_governor(
        &self,
        licenses: impl Fn(&[Token], &[Token]) -> bool,
    ) -> Option<QuoteGovernor> {
        if self.quote_modifies_formal_head() {
            return None;
        }
        let (env, index) = self.lazy.env_and_index()?;
        let governor = env.kakari.head(index).filter(|&governor| governor > index + 1)?;
        let segment = env.segments.get(governor)?;
        let content = segment.content(env.tokens);
        let verb = content.first()?;
        let question_quote = is_question_quote(env.segments[index].function(env.tokens));
        let governs = segment.kind == BunsetsuKind::Predicate
            && !quote_slot_filled_between(&env, index, governor)
            && (question_quote || !content_slot_filled_between(&env, index, governor))
            && !predicate_dependent_between(&env, index, governor)
            && licenses(content, segment.function(env.tokens));
        governs.then(|| {
            if is_thought_governor(verb) { QuoteGovernor::Thought } else { QuoteGovernor::Other }
        })
    }

    fn ability_governs(&self) -> bool {
        let Some((env, index)) = self.lazy.env_and_index() else {
            return false;
        };
        if !env.segments[index].function(env.tokens).iter().any(|token| token.is_surface(pos::CASE_PARTICLE, "に")) {
            return false;
        }
        if knows_the_following_koto(&env, index) {
            return true;
        }
        let Some(governor) = env.kakari.head(index) else {
            return false;
        };
        let Some(segment) = env.segments.get(governor) else {
            return false;
        };
        let function = segment.function(env.tokens);
        let topical = !is_marked_by(&env, index, "に");
        let able = if function.first().is_some_and(is_voice_aux) {
            topical && has_rareru_ability(&env, index, governor)
        } else {
            names_ability(segment.content(env.tokens), topical, self.dictionary)
        };
        segment.kind == BunsetsuKind::Predicate
            && able
            && !function.iter().any(Token::is_receive_benefactive_aux)
            && allows_dative_subject(&env, index, governor)
            && !function.last().is_some_and(|last| last.is_surface(pos::ADVERBIAL_PARTICLE, "だけ"))
            && !(index + 1..governor)
                .any(|between| is_person_subject(&env, between) && !is_judged_person(&env, between, governor))
    }

    fn remote_governor(&self) -> Option<RemoteGovernor> {
        let (env, index) = self.lazy.env_and_index()?;
        let governor = env.kakari.head(index)?;
        let segment = env.segments.get(governor)?;
        if segment.kind != BunsetsuKind::Predicate {
            return None;
        }
        let content = segment.content(env.tokens);
        let verb = ni_verb_of(content.first(), content.get(1))?;
        let function = segment.function(env.tokens);
        if function.iter().any(is_speaker_benefactive_aux)
            || crate::transfer::bunsetsu::is_ungoverned_compound_verb("に", verb)
        {
            return None;
        }
        let voiced = function.first().is_some_and(is_voice_aux);
        let relative_clause = is_relative_clause(&env, governor);
        let topic_marked =
            segment_last_token(&env, index).is_some_and(|last| last.is(pos::BINDING_PARTICLE));
        let sahen_noun = is_sahen_noun_head(verb, token_after_ni_verb(content));
        let headword = headword_government_of(verb, sahen_noun);
        let compound_key = compound_governor_key(&env, governor, &headword.text);
        let (sense_key, headword_key, arguments_end) =
            match compound_key {
                Some(compound) => (compound, Some(compound), governor - 1),
                None => (
                    sense_government_key_of(verb, sahen_noun),
                    (!headword.text.is_empty()).then(|| headword.key()),
                    governor,
                ),
            };
        let nearer_argument = (index + 1..arguments_end).any(|between| {
            env.kakari.head(between) == Some(governor) && is_nearer_argument(&env, between)
        });
        let takes_object = !voiced && !relative_clause && !topic_marked && !nearer_argument;
        let intransitive =
            compound_key.is_none() && is_active_intransitive(verb, sahen_noun, voiced);
        let classes = if verb.is(pos::VERB) || sahen_noun {
            governing_verb_classes(verb)
        } else {
            Default::default()
        };
        Some(RemoteGovernor { sense_key, headword_key, takes_object, intransitive, classes })
    }

    pub fn next_is_shireru(&self) -> bool {
        self.kind() == Some(BunsetsuKind::Predicate)
            && (self.content_lemma_in(SemClass::ShireruLemma)
                || self.is_negated_shiru_outside_question())
    }

    fn is_negated_shiru_outside_question(&self) -> bool {
        !self.sentence.wh_clause_before
            && self.content_first_token.zip(self.function_first_token).is_some_and(
                |(shiru, negation)| {
                    shiru.is_lemma(pos::VERB, "知る")
                        && shiru.form.is(JaForm::Irrealis)
                        && (negation.is_nai() || negation.is_lemma(pos::AUX_VERB, "ず"))
                },
            )
    }

    pub fn kamo_shireru(&self) -> KamoShireru {
        KamoShireru::from(self.next_is_shireru())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamanFollow {
    Dekiru,
    Verbless,
}

#[derive(Clone, Copy, Default, PartialEq)]
pub struct GamanInputs {
    pub follow: Option<GamanFollow>,
    pub carried: bool,
}

impl GamanInputs {
    pub fn spent_by(self, kind: BunsetsuKind) -> Self {
        Self {
            follow: self.follow.filter(|_| kind != BunsetsuKind::Nominal),
            carried: self.carried && kind != BunsetsuKind::Predicate,
        }
    }
}

#[derive(Clone)]
pub struct NeighborContext<'a> {
    pub segments: &'a [Bunsetsu],
    pub gaman: GamanInputs,
    pub next: NextContext<'a>,
    pub previous_content_last_token: Option<&'a Token>,
    pub previous_adverbial_token: Option<&'a Token>,
    pub shushi_adnominal: bool,
    pub adnominal_head_content_first_token: Option<&'a Token>,
    pub adnominal_head_hou_sense: Option<crate::token::HouSense>,
    pub suru_passive: Option<predicate_chain::SuruPassive>,
    pub adverb_alone_before: bool,
    pub phrase_stem: bool,
    pub phrase_absorbs_causative: bool,
    pub collocation_voice: Option<crate::dictionary::CollocationVoicePhrase<'a>>,
    pub compete: bool,
    pub chain_alt: bool,
    pub retried_prefix: bool,
    pub before: BeforeCues<'a>,
    pub prev: PreviousCues<'a>,
    pub pair: PairRoles<'a>,
    pub scope: ScopeCues<'a>,
    pub kara: crate::kara_intent::KaraCues<'a>,
}

impl<'a> NeighborContext<'a> {
    pub fn bunsetsu_cut_at(&self, cut: usize) -> Option<&'a Bunsetsu> {
        self.segments.iter().find(|host| host.span.start < cut && cut < host.span.end)
    }

    pub fn host_before(&self, segment: &Bunsetsu) -> Option<&'a Bunsetsu> {
        let before = segment.content.start.checked_sub(1)?;
        let index = self.segments.partition_point(|host| host.span.end <= before);
        self.segments
            .get(index)
            .filter(|host| host.span.start <= before && host.span.end <= segment.span.start)
    }

    pub fn spent_by(&self, kind: BunsetsuKind) -> std::borrow::Cow<'_, NeighborContext<'a>> {
        let gaman = self.gaman.spent_by(kind);
        if gaman == self.gaman {
            return std::borrow::Cow::Borrowed(self);
        }
        std::borrow::Cow::Owned(NeighborContext { gaman, ..self.clone() })
    }
}

#[derive(Clone, Copy)]
pub struct PreviousCues<'a> {
    pub lazy: crate::transfer::context::LazyFacts<'a>,
    pub previous_nominal_ga_content_last_token: Option<&'a Token>,
    pub previous_explicit_ga_content_last_token: Option<&'a Token>,
    pub previous_explicit_ni_content_last_token: Option<&'a Token>,
    pub previous_verb_ha_mo: Option<&'a Token>,
    pub previous_ha_mo_stative: bool,
    pub previous_wonder: Option<WonderIdiom>,
    pub previous_de_mo: Option<nominal_chain::DeMoRole>,
    pub previous_de_mo_clause: Option<crate::transfer::context::DeMoClause>,
    pub previous_hou: bool,
    pub previous_contrast_focus: bool,
    pub previous_you_ni: bool,
    pub quote_say: Option<QuoteSay>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum QuoteHost {
    Quoted,
    MannerAdverb,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum SayStemShape {
    Plain,
    Progressive,
}

impl SayStemShape {
    pub fn of(stem: &crate::conjugate::Stem) -> Option<Self> {
        let root = stem.layer_data().map_or(stem, |data| data.root.as_ref());
        if !root.has_source_lemma(&["言う"]) || root.is_collocation() {
            return None;
        }
        match stem.layer_slice() {
            [] => Some(Self::Plain),
            [layer] if layer.op == crate::layer::LayerOp::Progressive => Some(Self::Progressive),
            _ => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct QuoteSay {
    pub role: Option<crate::case_frame::CaseRole>,
    pub host: QuoteHost,
    pub kana_spelled: bool,
}

impl QuoteSay {
    pub fn past_say_shape(self, stem: &crate::conjugate::Stem) -> Option<SayStemShape> {
        match self.host {
            QuoteHost::Quoted => SayStemShape::of(stem),
            QuoteHost::MannerAdverb => None,
        }
    }

    pub fn role_stem(self, stem: &crate::conjugate::Stem, past: bool) -> Option<crate::conjugate::Stem> {
        let (row, realize) = crate::case_frame::role_realize(self.role?)?;
        let rewritten = crate::case_frame::rewrite_say_stem(realize, stem, past, self.kana_spelled)?;
        crate::case_frame::log_via(row, crate::case_frame::Via::QuoteIdiom, "-", "言う");
        Some(rewritten)
    }
}

#[derive(Clone, Copy)]
pub struct PairRoles<'a> {
    pub lazy: crate::transfer::context::LazyFacts<'a>,
    pub de_mo: Option<nominal_chain::DeMoRole>,
    pub lexical_de_mo_clause: bool,
    pub tame_head: Option<nominal_chain::TameRole>,
    pub tame: Option<nominal_chain::TameRole>,
    pub koto_head: Option<nominal_chain::KotoRole>,
    pub koto: Option<nominal_chain::KotoRole>,
    pub sonna_koto: Option<nominal_chain::SonnaKotoRole>,
    pub dou_ka_suru: Option<nominal_chain::DouKaSuruRole>,
    pub toori: Option<nominal_chain::TooriRole>,
    pub toori_head: bool,
    pub kikareru: KikareruReading,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ResultComplement {
    #[default]
    Absent,
    Instrumental,
    Adverbial,
}

#[derive(Clone, Copy)]
pub struct ScopeCues<'a> {
    pub object_before: bool,
    pub agentive_adverbial_before: bool,
    pub agent_ni_before: bool,
    pub agent_particle_token: Option<usize>,
    pub causee_ni_before: bool,
    pub compound_agent_before: bool,
    pub ni_beside_compound_agent: bool,
    pub result_before: ResultComplement,
    pub agent_ni_honored: bool,
    pub agent_active_node: Option<usize>,
    pub agent_active_dative: bool,
    pub agent_active_first_person: bool,
    pub third_person_ni_person_before: bool,
    pub second_person_ni_before: bool,
    pub lazy: crate::transfer::context::LazyFacts<'a>,
}

impl ScopeCues<'_> {
    pub fn passive_agent_before(&self) -> bool {
        self.agent_ni_before || self.compound_agent_before
    }

}

#[derive(Clone, Copy, Default)]
pub struct BeforeCues<'a> {
    pub lazy: crate::transfer::context::LazyFacts<'a>,
}

impl<'a> BeforeCues<'a> {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn new(lazy: crate::transfer::context::LazyFacts<'a>) -> Self {
        Self { lazy }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum KikareruReading {
    #[default]
    Hear,
    Ask,
    Overheard,
    ActiveAsk,
    Honorific,
}

#[derive(Clone, Copy)]
pub struct CommaPrevious {
    pub kind: BunsetsuKind,
    pub plain_noun: bool,
    pub orphan_no_host: bool,
    pub orphan_bare_host: bool,
    pub polite_host: bool,
    pub copula_host: bool,
    pub nominal_host: bool,
    pub predicate_like: bool,
    pub adnominal_word: bool,
    pub case_host: bool,
}

pub fn is_predicate_negation(host: Option<&Token>, token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "ない")
        || (token.is_nai_adjective() && host.is_some_and(hosts_negation_adjective))
}

fn hosts_negation_adjective(host: &Token) -> bool {
    let adjectival = host.is(pos::ADJECTIVE)
        || host.is(pos::SUFFIX_ADJECTIVAL)
        || host.conjugation_type.is(ctype::AUX_TAI);
    (adjectival && host.form.is_plain(JaForm::Continuative)) || is_da_auxiliary_de_ja(host)
}

pub fn nakya_nakucha_len(tokens: &[Token], host: Option<&Token>) -> Option<usize> {
    let first = tokens.first()?;
    if is_predicate_negation(host, first) && first.form.fuses_ba() {
        return Some(1);
    }
    if first.is_lemma(pos::AUX_VERB, "ない") && first.form.is_plain(JaForm::Continuative)
    {
        let second = tokens.get(1)?;
        if second.is_te_wa_fused() {
            return Some(2);
        }
    }
    None
}

pub fn obligation_trigger_len(tokens: &[Token], host: Option<&Token>) -> Option<usize> {
    let [a, b, ..] = tokens else {
        return None;
    };
    if a.is_lemma(pos::AUX_VERB, "ず") && a.surface.as_ref() == "ね" && b.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") {
        return Some(2);
    }
    if !is_predicate_negation(host, a) {
        return None;
    }
    match a.form {
        CForm::CONDITIONAL_GENERAL if b.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") => Some(2),
        CForm::CONTINUATIVE_GENERAL => te_wa_at(tokens, 1).map(|te_wa| te_wa.len + 1),
        _ => None,
    }
}

pub fn obligation2_trigger_len(tokens: &[Token], host: Option<&Token>) -> Option<usize> {
    let a = tokens.first()?;
    if is_predicate_negation(host, a)
        && a.form.is_plain(JaForm::Terminal)
        && tokens.get(1).is_some_and(predicate_chain::is_to_particle)
    {
        return Some(2);
    }
    nakya_nakucha_len(tokens, host)
}

pub fn prohibition_trigger_len(tokens: &[Token]) -> Option<usize> {
    te_wa_at(tokens, 0).map(|te_wa| te_wa.len)
}

pub fn conj_tail_head(tail: &[Token]) -> Option<(FrameEnding, usize)> {
    let head = tail.first()?;
    if !head.is(pos::CONJUNCTIVE_PARTICLE) {
        return None;
    }
    let relation = conj_head_relation(head)?;
    let takes_mo = semantic_class::has_sym(head.surface.sym(), SemClass::ConjHeadKedo)
        && tail.get(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も"));
    Some((ir::relation(relation), if takes_mo { 2 } else { 1 }))
}

fn connective_ends_utterance(tail: &[Token], next: &ClauseSite) -> bool {
    next.ends_utterance()
        || (next.is_comma()
            && conj_tail_head(tail).is_some_and(|(_, head_len)| {
                predicate_chain::trailing_final_particles_only(&tail[head_len..])
            }))
}

pub fn finalize_at_utterance_end(
    ending: FrameEnding,
    tail: &[Token],
    next: &ClauseSite,
) -> FrameEnding {
    if connective_ends_utterance(tail, next) {
        ir::finalize(ending)
    } else {
        ending
    }
}

pub fn finalize_connective(conn: FrameEnding, tail: &[Token], next: &ClauseSite) -> FrameEnding {
    if conn == ir::GO_MALGO {
        return if next.ends_utterance() || next.is_comma() { ir::finalize(conn) } else { conn };
    }
    if ir::is_plain_relation(conn) || conn == ir::REASON_MON {
        finalize_at_utterance_end(conn, tail, next)
    } else {
        conn
    }
}

fn conj_head_relation(head: &Token) -> Option<Rel> {
    let surface = head.surface.sym();
    if semantic_class::has_sym(surface, SemClass::ConjHeadReason) {
        Some(Rel::Reason)
    } else if semantic_class::has_sym(surface, SemClass::ConjHeadSequence) {
        Some(Rel::Sequence)
    } else if semantic_class::has_sym(surface, SemClass::ConjHeadKedo)
        || (semantic_class::has_sym(surface, SemClass::ConjHeadGa)
            && semantic_class::has_exact_lemma(head, SemClass::ConjHeadGa))
    {
        Some(Rel::Background)
    } else if semantic_class::has_sym(surface, SemClass::ConjHeadAnd) {
        Some(Rel::And)
    } else {
        None
    }
}

fn katakana_head_then_hiragana(token: &Token) -> bool {
    let mut scripts = token.surface.chars().map(KanaScript::of);
    scripts.next() == Some(Some(KanaScript::Katakana))
        && scripts.any(|script| script == Some(KanaScript::Hiragana))
}

pub fn is_ikeru_or_naru(token: &Token, ika: IkaForm) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT)
        && ((token.lemma_untagged() == "行く"
            && !katakana_head_then_hiragana(token)
            && token.conjugation_type.is(ctype::SHIMO_ICHIDAN))
            || token.lemma.as_ref() == "成る"
            || (ika == IkaForm::Accept
                && token.lemma_untagged() == "行く"
                && token.surface.as_ref() == "いか"))
}

pub fn is_retagged_ikenai(token: &Token) -> bool {
    token.is(pos::VERB) && token.lemma.as_ref() == sense_keys::IKENAI_ANDOEDA
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum IkaForm {
    Reject,
    Accept,
}

impl IkaForm {
    pub fn accept_when(accepted: bool) -> Self {
        if accepted { Self::Accept } else { Self::Reject }
    }
}

const GUESS_CLOSING_CHARS: &str = "。.…、」』―─";
const GUESS_TRAILING_DOT_CHARS: &str = "。.…―─";
const QUESTION_EXCLAIM_CHARS: &str = "?!";
const EXCLAIM_CHARS: &str = "!";

#[derive(Clone, Copy, PartialEq, Eq)]
enum DarouEnding {
    Closed,
    Exclaimed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GuessCue {
    Prediction,
    Assessment,
}

fn consists_of(surface: &str, chars: &str) -> bool {
    !surface.is_empty() && surface.chars().all(|c| chars.contains(c))
}

fn is_volitional_darou(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        && token.form.is(JaForm::Volitional)
        && ((token.lemma.as_ref() == "だ" && token.surface.as_ref() == "だろう")
            || (token.is_desu_aux() && token.surface.as_ref() == "でしょう"))
}

pub fn has_question_mark_after(tokens: &[Token], end: usize) -> bool {
    for token in &tokens[end..] {
        let surface = token.surface.as_ref();
        if surface.chars().any(|c| QUESTION_EXCLAIM_CHARS.contains(c)) {
            return true;
        }
        if !consists_of(surface, GUESS_TRAILING_DOT_CHARS) {
            return false;
        }
    }
    false
}

fn exclaim_run_len(tokens: &[Token], end: usize) -> usize {
    tokens[end..].iter().take_while(|token| consists_of(token.surface.as_ref(), EXCLAIM_CHARS)).count()
}

fn darou_ending_at(tokens: &[Token], end: usize) -> Option<DarouEnding> {
    let exclaimed = exclaim_run_len(tokens, end);
    if exclaimed > 0 {
        return (!has_question_mark_after(tokens, end + exclaimed)).then_some(DarouEnding::Exclaimed);
    }
    let closing_follows = tokens
        .get(end)
        .is_none_or(|token| consists_of(token.surface.as_ref(), GUESS_CLOSING_CHARS));
    (closing_follows && !has_question_mark_after(tokens, end)).then_some(DarouEnding::Closed)
}

fn darou_site_at_end(tokens: &[Token], end: usize) -> Option<(usize, DarouEnding)> {
    if end == 0 || end > tokens.len() {
        return None;
    }
    let darou = end - 1;
    if !is_volitional_darou(&tokens[darou]) {
        return None;
    }
    darou_ending_at(tokens, end).map(|ending| (darou, ending))
}

fn sentence_start_before(tokens: &[Token], darou: usize) -> usize {
    tokens[..darou]
        .iter()
        .rposition(|token| {
            token.is(pos::PERIOD) || semantic_class::has_sym(token.surface.sym(), SemClass::SentenceBreakMark)
        })
        .map_or(0, |position| position + 1)
}

fn has_darou_interrogative(sentence: &[Token]) -> bool {
    sentence.iter().enumerate().any(|(index, token)| {
        (semantic_class::has_sym(token.surface.sym(), SemClass::DarouInterrogativeWord)
            || semantic_class::has_exact_lemma(token, SemClass::DarouInterrogativeLemma))
            && !is_indefinite_interrogative(sentence, index)
    })
}

fn follows_explanation_nominalizer(tokens: &[Token], darou: usize) -> bool {
    darou > 0
        && tokens[darou - 1].is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(tokens[darou - 1].surface.sym(), SemClass::TailNominalizer)
}

struct GuessCueSite<'a> {
    tokens: &'a [Token],
    sentence_start: usize,
    base: usize,
}

impl<'a> GuessCueSite<'a> {
    fn prev(&self, back: usize) -> Option<&'a Token> {
        self.base.checked_sub(back).and_then(|position| self.tokens.get(position))
    }
}

fn is_guess_adverb_token(token: &Token) -> bool {
    surface_has_class(token, SemClass::DarouGuessAdverb)
        || semantic_class::has_sym(token.lemma.sym(), SemClass::DarouGuessAdverb)
}

fn guess_adverb_in(sentence: &[Token]) -> bool {
    let text = joined_surface(sentence);
    sentence.iter().any(is_guess_adverb_token)
        || semantic_class::members(SemClass::DarouGuessAdverb).iter().any(|adverb| text.contains(adverb))
}

pub fn guess_adverb_before_end(tokens: &[Token], end: usize) -> bool {
    let Some(last) = end.checked_sub(1).filter(|&last| last < tokens.len()) else {
        return false;
    };
    guess_adverb_in(&tokens[sentence_start_before(tokens, last)..last])
}

fn is_counterfactual_quote_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbCounterfactual)
}

fn oku_distance(site: &GuessCueSite) -> Option<usize> {
    (2..=3).find(|&back| {
        site.prev(back).is_some_and(|token| {
            token.lemma.as_ref() == "置く"
                || semantic_class::has_sym(token.surface.sym(), SemClass::OkuContractionSurface)
        })
    })
}

fn quote_verb_before_oku(site: &GuessCueSite) -> bool {
    oku_distance(site).is_some_and(|back| {
        (back + 1..=back + 3).any(|far| site.prev(far).is_some_and(is_counterfactual_quote_verb))
    })
}

fn past_counterfactual_guess(site: &GuessCueSite) -> bool {
    let Some(past) = site.prev(1) else {
        return false;
    };
    if !(past.is(pos::AUX_VERB)
        && past.lemma.as_ref() == "た"
        && semantic_class::has_sym(past.surface.sym(), SemClass::TaDaSurface))
    {
        return false;
    }
    let conditional = site.tokens[site.sentence_start..site.base].iter().any(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::GmodBaTaraDaraSurface)
            && (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
    });
    let after_quote_verb = site.prev(2).is_some_and(is_counterfactual_quote_verb);
    conditional && !after_quote_verb && !quote_verb_before_oku(site)
}

const KOTO_NI_NARU: &str = "ことになる";

fn koto_ni_naru(site: &GuessCueSite) -> bool {
    let merged = site.prev(1).is_some_and(|last| last.lemma.headword().ends_with(KOTO_NI_NARU));
    merged
        || matches!(
            (site.prev(3), site.prev(2), site.prev(1)),
            (Some(a), Some(b), Some(c))
                if a.lemma.as_ref() == "事"
                    && b.surface.as_ref() == "に"
                    && c.surface.as_ref() == "なる"
        )
}

fn hou_ga_ii(site: &GuessCueSite) -> bool {
    matches!(
        (site.prev(3), site.prev(2), site.prev(1)),
        (Some(a), Some(b), Some(c))
            if semantic_class::has_sym(a.surface.sym(), SemClass::HouNoun)
                && b.surface.as_ref() == "が"
                && semantic_class::has_sym(c.surface.sym(), SemClass::GmodIiSurface)
    )
}

fn is_ie_before_ru(site: &GuessCueSite) -> bool {
    site.prev(2).is_some_and(|before| semantic_class::has_sym(before.surface.sym(), SemClass::GmodIeSurface))
}

fn ieru_tail(site: &GuessCueSite) -> bool {
    site.prev(1).is_some_and(|last| {
        semantic_class::has_sym(last.surface.sym(), SemClass::GmodIeruSurface)
            || (last.surface.as_ref() == "る" && is_ie_before_ru(site))
    })
}

pub fn darou_cue(tokens: &[Token], end: usize) -> Option<GuessCue> {
    let (darou, ending) = darou_site_at_end(tokens, end)?;
    let sentence_start = sentence_start_before(tokens, darou);
    let sentence = &tokens[sentence_start..darou];
    if has_darou_interrogative(sentence) {
        return None;
    }
    let after_explanation = follows_explanation_nominalizer(tokens, darou);
    let base = if after_explanation { darou - 1 } else { darou };
    let site = GuessCueSite { tokens, sentence_start, base };
    if guess_adverb_in(sentence) {
        return Some(GuessCue::Prediction);
    }
    if ending == DarouEnding::Exclaimed {
        return None;
    }
    if past_counterfactual_guess(&site) {
        return Some(GuessCue::Prediction);
    }
    if after_explanation {
        return None;
    }
    if koto_ni_naru(&site) {
        return Some(GuessCue::Prediction);
    }
    (hou_ga_ii(&site) || ieru_tail(&site)).then_some(GuessCue::Assessment)
}
