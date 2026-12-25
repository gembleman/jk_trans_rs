use crate::token::{ctype, pos, CopulaForm, TeLink};
use crate::noun_class::NounClass;
use super::*;
use crate::transfer::grammar::{
    headword_government_key_of, ClauseSite,
};
use crate::case_frame::log_particle;
use crate::transfer::table_eval::columns::{ChainIn, FactsIn, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    NOT_THAT_PARTICLES_ONLY_REF, NOUN_CLAUSE_TAIL_FROM_REF, NotThatParticlesRowIn,
    NounClauseTailRowIn,
};
use crate::verb_government::{self, SlotSet};
use crate::sahen_passive::{host_subject_reading, SahenSubjectReading};
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark;
use crate::transfer::bunsetsu::sahen_host_transitivity;
use jk_trans_rules_ir::generate_schema::{NotThatParticlesCond, Truth};
use jk_trans_rules_ir::table_ir::fixed::Realization;

pub mod bare_stem;
pub mod copula_tail;
pub mod explanation_tail;
pub mod not_that_tail;

pub use self::bare_stem::{absence_manner_closes, bare_stem_ending};
pub use self::copula_tail::is_hearsay_final;
pub use self::explanation_tail::explanation_tail_ending;
pub use self::not_that_tail::not_that_tail_ending;

pub fn stem_relation(last: &Token) -> FrameEnding {
    match last.mark.te_link {
        Some(TeLink::Cause) => ir::relation(Rel::Sequence),
        Some(TeLink::Series) | None => ir::relation(Rel::And),
    }
}

pub fn is_nominalizer_no(token: &Token) -> bool {
    token.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
}

pub fn noun_clause_particle_from(rest: &[Token]) -> Option<(ir::Particle, usize)> {
    let first = rest.first()?;
    if first.is_lemma(pos::BINDING_PARTICLE, "は") || first.is_surface(pos::ADVERBIAL_PARTICLE, "って") {
        return Some((ir::Particle::Topic, 1));
    }
    if first.is_surface(pos::CASE_PARTICLE, "が") {
        return Some((ir::Particle::Subject, 1));
    }
    if first.is_surface(pos::CASE_PARTICLE, "を") {
        return Some((ir::Particle::Object, 1));
    }
    if first.is_surface(pos::BINDING_PARTICLE, "も") {
        return Some((ir::Particle::Also, 1));
    }
    if first.is_surface(pos::CASE_PARTICLE, "と") {
        return Some((ir::Particle::With, 1));
    }
    None
}

pub fn noun_clause_tail_from(rest: &[Token]) -> Option<&'static str> {
    let input = NounClauseTailRowIn { window: TokensIn::of(rest) };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(NOUN_CLAUSE_TAIL_FROM_REF, &input)
    else {
        return None;
    };
    let Realization::Word(word) = row.out() else { return None };
    log_particle(row);
    Some(word)
}

pub fn is_explanation_desu(token: &Token) -> bool {
    token.is_desu_aux()
        && (token.surface.as_ref() == "です"
            || token.mark.retag == Some(crate::token::RetagMark::ReSuDesu))
}

pub fn plain_da_explanation(
    ending: FrameEnding,
    nominalizer: &Token,
    rest: &[Token],
    polite: bool,
) -> FrameEnding {
    let bare_plain_da = ending == FrameEnding::ASSERTIVE
        && !polite
        && nominalizer.surface.as_ref() == "の"
        && matches!(rest, [da] if da.surface.as_ref() == "だ");
    if bare_plain_da { ir::NOUN_CLAUSE_DA } else { ending }
}

pub struct ExplanationSite {
    pub next: ClauseSite,
    pub modal_stem: bool,
}

pub fn polite_yo_explanation(ending: FrameEnding, rest: &[Token], site: ExplanationSite) -> FrameEnding {
    let polite_yo = matches!(rest, [desu, yo]
        if is_explanation_desu(desu)
            && yo.is_lemma(pos::FINAL_PARTICLE, "よ")
            && !yo.has_wave_dash());
    let question_follows = site.next.is_question_punct() || site.next.punct.punct_run_has_question;
    let open = site.next.ends_utterance() && !question_follows && !site.modal_stem;
    if polite_yo && open && ending == FrameEnding::ASSERTIVE {
        ir::finalize(ir::REASON_MON)
    } else {
        ending
    }
}

pub fn carries_modal_layer(stem: &Stem) -> bool {
    stem.outer_is_permission() || stem.outer_necessity().is_some() || stem.outer_is_gyeot()
}

pub fn haeche_zo_explanation(
    ending: FrameEnding,
    nominalizer: &Token,
    rest: &[Token],
) -> FrameEnding {
    match rest.first() {
        Some(copula) => haeche_zo_copula(ending, Some(nominalizer), copula),
        None => ending,
    }
}

pub fn haeche_zo_copula(
    ending: FrameEnding,
    nominalizer: Option<&Token>,
    copula: &Token,
) -> FrameEnding {
    if is_plain_zo(ending) && is_haeche_zo_copula(nominalizer, copula) { FrameEnding::ASSERTIVE } else { ending }
}

fn is_haeche_zo_copula(nominalizer: Option<&Token>, copula: &Token) -> bool {
    let n_da = nominalizer.is_some_and(|n| n.surface.as_ref() == "ん")
        && copula.is_da_aux();
    copula.is_ja_copula() || n_da
}

pub fn keep_plain_before_zo(ending: FrameEnding, swallowed: &[Token]) -> FrameEnding {
    let ends_with_zo = swallowed.last().is_some_and(is_zo);
    let ends_declarative = matches!(ending.frames.last(), Some(ir::Frame::Final(ir::FinalMood::Declarative)));
    let haeche_copula = match swallowed {
        [.., nominalizer, copula, _zo] => is_haeche_zo_copula(Some(nominalizer), copula),
        [.., copula, _zo] => is_haeche_zo_copula(None, copula),
        _ => false,
    };
    if ends_with_zo && ends_declarative && ending.typed.final_shade.is_none() && !haeche_copula {
        ending.with_final_shade(ir::FinalShade::KeepPlain)
    } else {
        ending
    }
}

fn is_zo(token: &Token) -> bool {
    token.is_surface(pos::FINAL_PARTICLE, "ぞ") || token.is(pos::AUX_VERB) && token.orth_base.as_ref() == "ぞ"
}

pub fn fact_told_with_zo(ending: FrameEnding, node: &[Token], predicate: Option<PredKind>) -> FrameEnding {
    let declares = matches!(ending.frames.last(), Some(ir::Frame::Final(ir::FinalMood::Declarative)));
    if ending.typed.final_shade != Some(ir::FinalShade::KeepPlain) || !declares {
        return ending;
    }
    let Some(zo) = node.iter().rposition(is_zo) else { return ending };
    let acts_now = predicate == Some(PredKind::Action)
        && node[..zo].last().is_some_and(|host| !host.is_ta_aux() && !host.is_nai() && !host.is_n_negation());
    let literary_explanation = matches!(
        &node[..zo],
        [.., no, copula] if copula.is_da_aux() && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
    );
    if acts_now || literary_explanation { ending } else { ending.with_final_shade(ir::FinalShade::StatesFact) }
}

fn is_plain_zo(ending: FrameEnding) -> bool {
    ending.same_shape(FrameEnding::DECLARATIVE)
        && ending.typed.final_shade == Some(ir::FinalShade::KeepPlain)
}

pub fn polite_not_that_head(rest: &[Token]) -> Option<(bool, &[Token])> {
    let is_ja = Token::is_fused_copula;
    let is_de = |t: &Token| {
        t.is_de_copula_or_case()
    };
    match rest {
        [ja, ari, mase, n, tail @ ..]
            if is_ja(ja) && ari.is_polite_existence_stem() && mase.is_masu_mase() && n.is_zu_n() =>
        {
            Some((false, tail))
        }
        [de, wa, ari, mase, n, tail @ ..]
            if is_de(de)
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && ari.is_polite_existence_stem()
                && mase.is_masu_mase()
                && n.is_zu_n() =>
        {
            Some((true, tail))
        }
        _ => None,
    }
}

fn not_that_darou_widened(tail: &[Token], sentence_final: bool) -> Option<ir::NotThatEnd> {
    let after_no = match tail {
        [no, rest @ ..] if is_not_that_no(no) => rest,
        _ => tail,
    };
    let [darou, rest @ ..] = after_no else {
        return None;
    };
    if !darou.is_copula_volitional() || is_short_deshou(darou) {
        return None;
    }
    let polite = darou.has_desu_lemma();
    let is_ne_na = |t: &Token| {
        let light = semantic_class::has_exact_lemma(t, SemClass::NeNaFinalLemma);
        t.is(pos::FINAL_PARTICLE) && light && !t.has_wave_dash()
    };
    let is_ga_kedo = |t: &Token| {
        t.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") || t.is_lemma(pos::CONJUNCTIVE_PARTICLE, "けれど")
    };
    match rest {
        [ka] if is_ka_final_lemma_without_wave_mark(ka) && !polite =>
            Some(ir::NotThatEnd::WONDER_GE),
        [ka, ne] if is_ka_final_lemma_without_wave_mark(ka) && is_ne_na(ne) && !polite =>
            Some(ir::NotThatEnd::WONDER_GE),
        [yo] if yo.is_lemma(pos::FINAL_PARTICLE, "よ") => {
            Some(if polite { ir::NotThatEnd::POLITE_GUESS } else { ir::NotThatEnd::CASUAL_GUESS })
        }
        [conj, more @ ..] if is_ga_kedo(conj) && finals_or_empty(more) => {
            Some(ir::NotThatEnd::GUESS_CONCESSIVE)
        }
        [shi, more @ ..]
            if shi.is_surface(pos::CONJUNCTIVE_PARTICLE, "し")
                && finals_or_empty(more) =>
        {
            Some(ir::NotThatEnd::GUESS_AND)
        }
        [kara, more @ ..]
            if kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && finals_or_empty(more) =>
        {
            Some(if polite && sentence_final {
                ir::NotThatEnd::GUESS_REASON_POLITE
            } else {
                ir::NotThatEnd::GUESS_REASON
            })
        }
        [q] if q.is_surface(pos::CASE_PARTICLE, "と")
            || q.is_tte_surface_quote() =>
        {
            Some(ir::NotThatEnd::GUESS_QUOTE)
        }
        _ => None,
    }
}

pub fn is_not_that_no(token: &Token) -> bool {
    token.is_lemma(pos::NOMINALIZING_PARTICLE, "の") || token.is_lemma(pos::FINAL_PARTICLE, "の")
}

pub fn not_that_particles_only(tokens: &[Token]) -> bool {
    let fact = |cond: NotThatParticlesCond| not_that_particles_cond_holds(tokens, cond);
    let no_class = |_: &str| false;
    let input = NotThatParticlesRowIn {
        head: tokens.first(),
        chain: ChainIn(tokens),
        fact: FactsIn { lemma: None, head: None, fact: &fact, class: &no_class },
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(NOT_THAT_PARTICLES_ONLY_REF, &input)
    else {
        return false;
    };
    log_particle(row);
    matches!(row.out(), Truth::Holds)
}

fn not_that_particles_cond_holds(tokens: &[Token], cond: NotThatParticlesCond) -> bool {
    match cond {
        NotThatParticlesCond::KaNaPair => tokens.windows(2).any(|pair| {
            is_ka_final_lemma_without_wave_mark(&pair[0])
                && pair[1].is_lemma(pos::FINAL_PARTICLE, "な")
        }),
    }
}

pub fn not_that_tail_extended(tail: &[Token], formal: bool, bare: ir::NotThatEnd) -> Option<ir::NotThatEnd> {
    if formal {
        return None;
    }
    let is_desu = |t: &Token| {
        t.is_desu_aux() && semantic_class::has_sym(t.surface.sym(), SemClass::EndingDesuSurface)
    };
    if let [no, da, rest @ ..] = tail
        && no.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
        && da.is_copula(CopulaForm::Plain)
    {
        if finals_or_empty(rest) {
            return Some(ir::NotThatEnd::DENY);
        }
        if let [kara, after @ ..] = rest
            && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
            && finals_or_empty(after)
        {
            return Some(ir::NotThatEnd::BECAUSE);
        }
        return None;
    }
    let after_no = after_nominalizer_no(tail);
    if let [desu, rest @ ..] = after_no
        && is_desu(desu)
    {
        if finals_or_empty(after_plain_ka(rest)) {
            return Some(ir::NotThatEnd::POLITE);
        }
        return None;
    }
    if let [conj, after @ ..] = tail
        && conj.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(conj.surface.sym(), SemClass::EndingKaraShiSurface)
        && finals_or_empty(after)
    {
        return Some(ir::NotThatEnd::BECAUSE);
    }
    if let Some(kind) = not_that_connective(tail) {
        return Some(kind);
    }
    not_that_particles_only(tail).then_some(bare)
}

fn not_that_connective(tail: &[Token]) -> Option<ir::NotThatEnd> {
    match tail {
        [no, ni, more @ ..]
            if is_not_that_no(no) && ni.is_surface(pos::CASE_PARTICLE, "に")
                && finals_or_empty(more) =>
        {
            Some(ir::NotThatEnd::BACKGROUND)
        }
        [nara, more @ ..]
            if nara.is_da_aux()
                && nara.form.is_plain(JaForm::Conditional)
                && finals_or_empty(more) =>
        {
            Some(ir::NotThatEnd::CONDITION)
        }
        [ba, more @ ..]
            if ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
                && finals_or_empty(more) =>
        {
            Some(ir::NotThatEnd::CONDITION)
        }
        [mon, more @ ..]
            if mon.is_lemma(pos::FINAL_PARTICLE, "もの") && !mon.has_wave_dash()
                && finals_or_empty(more) =>
        {
            Some(ir::NotThatEnd::PROTEST)
        }
        _ => conj_tail_head(tail)
            .filter(|(conn, len)| {
                ir::is_relation(*conn, Rel::Background)
                    && finals_or_empty(&tail[*len..])
            })
            .map(|_| ir::NotThatEnd::BACKGROUND),
    }
}

fn after_nominalizer_no(tokens: &[Token]) -> &[Token] {
    match tokens {
        [no, rest @ ..] if is_nominalizer_no(no) => rest,
        _ => tokens,
    }
}

fn after_plain_ka(tokens: &[Token]) -> &[Token] {
    match tokens {
        [ka, rest @ ..] if is_ka_final_lemma_without_wave_mark(ka) => rest,
        _ => tokens,
    }
}

fn is_quote_or_tsuu_tte(token: &Token) -> bool {
    token.is_quote_particle() || (token.is_tsuu_aux() && token.surface.as_ref() == "って")
}

fn is_kashira_close(rest: &[Token]) -> bool {
    matches!(after_nominalizer_no(rest), [kashira]
        if kashira.is_lemma(pos::FINAL_PARTICLE, "かしら") && !kashira.has_wave_dash())
}

fn past_question_end(after_no: &[Token]) -> Option<ir::NotThatEnd> {
    match after_no {
        [ka, na]
            if is_ka_final_lemma_without_wave_mark(ka)
                && na.is_lemma(pos::FINAL_PARTICLE, "な")
                && !na.has_wave_dash() =>
        {
            Some(ir::NotThatEnd::PAST_WONDER)
        }
        [ka, quote] if is_ka_final_lemma_without_wave_mark(ka) && is_quote_or_tsuu_tte(quote) => {
            Some(ir::NotThatEnd::PAST_QUOTE_WONDER)
        }
        [ka, na, quote]
            if is_ka_final_lemma_without_wave_mark(ka)
                && na.is_lemma(pos::FINAL_PARTICLE, "な")
                && is_quote_or_tsuu_tte(quote) =>
        {
            Some(ir::NotThatEnd::PAST_QUOTE_WONDER)
        }
        _ => None,
    }
}

fn is_no_da_close(rest: &[Token]) -> bool {
    matches!(rest, [no, da, more @ ..]
        if is_nominalizer_no(no) && da.is_copula(CopulaForm::Plain) && finals_or_empty(more))
}

fn is_past_ssu_close(after_no: &[Token]) -> bool {
    matches!(after_no, [desu, more @ ..]
        if desu.is_desu_aux()
            && semantic_class::has_sym(desu.surface.sym(), SemClass::DesuSsuSurface)
            && finals_or_empty(after_plain_ka(more)))
}

pub fn not_that_past_tail(tail: &[Token]) -> Option<ir::NotThatEnd> {
    let (ta, rest) = tail.split_first()?;
    if !ta.is_ta_aux() {
        return None;
    }
    if rest.is_empty() || not_that_particles_only(rest) {
        return Some(ir::NotThatEnd::PAST);
    }
    if is_kashira_close(rest) {
        return Some(ir::NotThatEnd::PAST_WONDER);
    }
    let after_no = after_nominalizer_no(rest);
    if let Some(end) = past_question_end(after_no) {
        return Some(end);
    }
    if is_no_da_close(rest) {
        return Some(ir::NotThatEnd::PAST);
    }
    is_past_ssu_close(after_no).then_some(ir::NotThatEnd::POLITE_PAST)
}

pub fn is_ta_or_tara_lemma(token: &Token) -> bool {
    token.is_ta_aux() || token.is_lemma(pos::AUX_VERB, "たら")
}

pub fn is_ta_aux_plain_terminal(token: &Token) -> bool {
    token.is_ta_aux() && token.form.is_plain(JaForm::Terminal)
}

pub fn is_past_ta_rentai(tokens: &[Token], idx: usize) -> bool {
    tokens
        .get(idx)
        .is_some_and(|t| t.is_ta_aux() && t.form.is_plain(JaForm::Adnominal))
}

pub fn head_is_intransitive_for_rareru(head: Option<&Token>) -> bool {
    head.is_some_and(|token| {
        token.conjugation_type.is(ctype::KA_IRREGULAR) || token.lemma.as_ref() == "居る"
    })
}

fn honored_subject_with_object(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let scope = &input.ctx.scope;
    input.tokens.get(state.cursor).is_some_and(|voice| {
        voice.lemma.as_ref() == "れる"
            || (voice.lemma.as_ref() == "られる" && rareru_reports_own_deed(input, state))
    }) && input.ctx.before.honored_subject()
        && scope.object_before
        && !actor_before(input)
        && !loses_own_object(input)
}

fn honored_subject_receives_object(input: &ChainInput<'_>, state: &ChainState) -> bool {
    input.tokens.get(state.cursor).is_some_and(|voice| voice.lemma.as_ref() == "られる")
        && input.content.last().is_some_and(|verb| verb.lemma_base() == "受ける")
        && rareru_is_settled(input, state)
        && !input.ctx.before.achievement()
        && honored_topic(input)
        && input.ctx.scope.object_before
}

fn rareru_is_settled(input: &ChainInput<'_>, state: &ChainState) -> bool {
    input.tokens[state.cursor + 1..]
        .iter()
        .find(|token| !token.is_lemma(pos::AUX_VERB, "ます"))
        .is_some_and(|token| token.is_ta_aux() || token.is_te_de())
}

fn rareru_reports_own_deed(input: &ChainInput<'_>, state: &ChainState) -> bool {
    rareru_is_settled(input, state)
        && !input.ctx.before.achievement()
        && input.content.last().is_some_and(is_self_initiated_verb)
}

fn is_self_initiated_verb(verb: &Token) -> bool {
    verb.lemma_base() != "見る"
        && RECEIVED_BY_SUBJECT_CLASSES
            .iter()
            .all(|&class| !semantic_class::has(verb.lemma.as_ref(), class))
}

const RECEIVED_BY_SUBJECT_CLASSES: [SemClass; 7] = [
    SemClass::ActiveRecipientVerb,
    SemClass::RareruNegatedRecipientVerb,
    SemClass::RareruAgentObjectExcludedVerb,
    SemClass::RareruSubjectRecipientVerb,
    SemClass::RareruPassiveAnyTailVerb,
    SemClass::RareruPassiveAnyTailCompoundVerb,
    SemClass::RareruPassiveLeaningVerb,
];

const OWN_NOUN_CLASSES: [NounClass; 7] = [
    NounClass::Body,
    NounClass::Emotion,
    NounClass::Tool,
    NounClass::Container,
    NounClass::Garment,
    NounClass::Footwear,
    NounClass::Vehicle,
];

fn loses_own_object(input: &ChainInput<'_>) -> bool {
    let verb_is = |class| {
        input.content.last().is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), class))
    };
    let object = voice::governed_object_head(input);
    (verb_is(SemClass::SubjectLossVerb) && object.is_none_or(is_own_noun))
        || (verb_is(SemClass::SubjectContactVerb)
            && object.is_some_and(is_touched_noun)
            && !voice::object_is_another_persons(input))
}

fn is_touched_noun(noun: &Token) -> bool {
    semantic_class::has_sym(noun.lemma.sym(), SemClass::SubjectOwnNoun)
        || crate::noun_class::token_noun_classes(noun).contains(&NounClass::Body)
}

fn is_own_noun(noun: &Token) -> bool {
    semantic_class::has_sym(noun.lemma.sym(), SemClass::SubjectOwnNoun)
        || crate::noun_class::token_noun_classes(noun)
            .iter()
            .any(|class| OWN_NOUN_CLASSES.contains(class))
}

struct VoiceHead<'a> {
    token: &'a Token,
    sahen_noun: bool,
}

fn voice_head(content: &[Token]) -> Option<VoiceHead<'_>> {
    match content {
        [verb] if verb.is(pos::VERB) => Some(VoiceHead { token: verb, sahen_noun: false }),
        [noun, suru]
            if noun.is(pos::NOUN_SURU_CAPABLE) && suru.is_lemma(pos::VERB, "為る") =>
        {
            Some(VoiceHead { token: noun, sahen_noun: true })
        }
        _ => None,
    }
}

fn is_intransitive_verb(voice: &VoiceHead<'_>) -> bool {
    let key = headword_government_key_of(voice.token, voice.sahen_noun);
    let acc = verb_government::any_frame_has(key, SlotSet::ACC);
    semantic_class::has_sym(voice.token.lemma.sym(), SemClass::PcHonorificReruReading)
        || acc == Some(false)
        || crate::verb_transitivity::is_intransitive_verb(voice.token.lemma_base())
}

pub fn actor_before(input: &ChainInput<'_>) -> bool {
    let scope = &input.ctx.scope;
    scope.passive_agent_before()
        || scope.third_person_ni_person_before
        || scope.second_person_ni_before
        || governs_ni_argument(input)
}

fn intransitive_honored_subject(
    input: &ChainInput<'_>,
    state: &ChainState,
    voice: &VoiceHead<'_>,
) -> bool {
    input.passive_lexical_stem.is_none()
        && is_intransitive_verb(voice)
        && (honored_subject(input)
            || honored_topic(input)
            || kata_head(input, KataReading::OnlyKata)
            || asks_listener_politely(input, state))
        && !agent_of_adversity_before(input)
}

pub fn is_quit_verb(verb: &Token) -> bool {
    verb.lemma.as_ref() == "辞める"
}

fn rareru_is_negated(input: &ChainInput<'_>, state: &ChainState) -> bool {
    input.tokens[state.cursor + 1..]
        .iter()
        .take(2)
        .any(|token| token.is_lemma(pos::AUX_VERB, "ない") || token.is_lemma(pos::AUX_VERB, "ず"))
}

fn honored_arrival_or_quitting(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let scope = &input.ctx.scope;
    input.content.last().filter(|verb| verb.is(pos::VERB)).is_some_and(|verb| {
        let arrives = semantic_class::has_sym(verb.lemma.sym(), SemClass::PcHonorificReruReading);
        (arrives && rareru_is_settled(input, state))
            || (is_quit_verb(verb) && !scope.object_before && !rareru_is_negated(input, state))
    })
        && input.tokens.get(state.cursor).is_some_and(|voice| voice.lemma.as_ref() == "られる")
        && honored_topic(input)
        && !scope.compound_agent_before
        && !scope.third_person_ni_person_before
        && !scope.second_person_ni_before
        && !voice::governs_person_ni_argument(input)
}

fn has_other_explicit_subject(input: &ChainInput<'_>) -> bool {
    input
        .ctx
        .prev
        .previous_explicit_ga_content_last_token
        .is_some_and(|noun| !semantic_class::is_honored_or_familiar_title(noun))
}

fn honored_topic(input: &ChainInput<'_>) -> bool {
    input.ctx.before.honored_subject() && !has_other_explicit_subject(input)
}

fn asks_listener_politely(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let at = |offset: usize| input.tokens.get(state.cursor + offset);
    !has_other_explicit_subject(input)
        && at(1).is_some_and(|masu| masu.is_lemma(pos::AUX_VERB, "ます"))
        && at(2).is_some_and(Token::is_ta_aux)
        && at(3).is_some_and(|ka| ka.is_surface(pos::PARTICLE, "か"))
}

fn agent_of_adversity_before(input: &ChainInput<'_>) -> bool {
    let scope = &input.ctx.scope;
    scope.passive_agent_before()
        || scope.third_person_ni_person_before
        || scope.second_person_ni_before
        || voice::governs_non_place_ni_argument(input)
}

fn sahen_host_subject_reading(input: &ChainInput<'_>) -> Option<SahenSubjectReading> {
    if input.is_suru_bunsetsu {
        let (_, host) = input.content.split_last()?;
        return Some(host_subject_reading(
            sahen_passive_form(input.ctx, input.content, true),
            sahen_host_transitivity(host),
        ));
    }
    input.ctx.suru_passive.and_then(|role| role.sahen_host)
}

fn sahen_host_reads_respectful(input: &ChainInput<'_>) -> bool {
    match sahen_host_subject_reading(input) {
        Some(SahenSubjectReading::Respectful) => true,
        Some(SahenSubjectReading::PatientUnlessAgentive) => {
            input.ctx.scope.agentive_adverbial_before || semantic_class::has_agentive_adverbial(input.content)
        }
        Some(SahenSubjectReading::Patient) | None => false,
    }
}

fn honored_own_act(input: &ChainInput<'_>, state: &ChainState) -> bool {
    state.cursor == 0
        && voice_head(input.content).is_some_and(|voice| {
            semantic_class::has_sym(voice.token.lemma.sym(), SemClass::ReruOwnAct)
        })
        && honored_topic(input)
        && !actor_before(input)
}

fn honored_head_did_to_object(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let honored_head = input.ctx.next.head_is_nominal
        && (input.adnominal_head_first().is_some_and(semantic_class::is_honored_or_familiar_title)
            || kata_head(input, KataReading::OnlyKata));
    state.cursor == 0
        && honored_head
        && input.tokens.get(state.cursor).is_some_and(|voice| voice.lemma.as_ref() == "れる")
        && voice_head(input.content).is_some_and(|voice| voice.sahen_noun)
        && input.ctx.scope.object_before
        && !actor_before(input)
        && !loses_own_object(input)
}

fn person_only_sahen_act(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let scope = &input.ctx.scope;
    let wished_against = input.tokens.get(state.cursor + 1).is_some_and(|next| next.is_lemma(pos::AUX_VERB, "たい"));
    state.cursor == 0
        && voice_head(input.content).is_some_and(|voice| {
            voice.sahen_noun
                && semantic_class::has_sym(voice.token.lemma.sym(), SemClass::SahenReruPersonAct)
        })
        && !wished_against
        && !scope.passive_agent_before()
        && !scope.third_person_ni_person_before
        && !scope.second_person_ni_before
        && !voice::governs_person_ni_argument(input)
}

fn honored_sahen_host_subject(input: &ChainInput<'_>, state: &ChainState) -> bool {
    state.cursor == 0
        && sahen_host_reads_respectful(input)
        && input.ctx.before.honored_subject()
        && !actor_before(input)
}

pub fn honorific_reru_reading(input: &ChainInput<'_>, state: &ChainState) -> bool {
    if honored_subject_with_object(input, state)
        || honored_subject_receives_object(input, state)
        || honored_sahen_host_subject(input, state)
        || honored_own_act(input, state)
        || person_only_sahen_act(input, state)
        || honored_head_did_to_object(input, state)
        || honored_arrival_or_quitting(input, state)
    {
        return true;
    }
    if let Some(voice) = voice_head(input.content)
        && intransitive_honored_subject(input, state, &voice)
    {
        return true;
    }
    let Some(head) = input.head_single_token else {
        return false;
    };
    if !head.is(pos::VERB) {
        return false;
    }
    if semantic_class::has_sym(head.lemma.sym(), SemClass::SpeechHonorificReruVerb) {
        return true;
    }
    if !semantic_class::has_sym(head.lemma.sym(), SemClass::PcHonorificVerb) {
        return false;
    }
    let motion = semantic_class::has_sym(head.lemma.sym(), SemClass::PcHonorificReruReading);
    let negated_rareru = input.tokens.get(state.cursor).is_some_and(|voice| voice.lemma.as_ref() == "られる")
        && input.tokens.get(state.cursor + 1).is_some_and(|next| next.is_lemma(pos::AUX_VERB, "ない"));
    let say_by_clause_subject = head.lemma.as_ref() == "言う"
        && input.ctx.before.honored_subject()
        && !actor_before(input)
        && (progressive_prefix_len(input.tokens, state.cursor + 1).is_none()
            || !input.prev_last().is_some_and(|quote| {
                quote.is(pos::PARTICLE)
                    && semantic_class::has_sym(
                        quote.surface.sym(),
                        SemClass::ToTteSurface,
                    )
            }));
    honored_subject(input)
        || say_by_clause_subject
        || (motion && honored_topic(input) && !negated_rareru && !agent_of_adversity_before(input))
        || (motion && kata_head(input, KataReading::OnlyKata))
}

pub fn honored_subject(input: &ChainInput<'_>) -> bool {
    input
        .ctx
        .prev
        .previous_nominal_ga_content_last_token
        .is_some_and(semantic_class::is_honored_or_familiar_title)
}
