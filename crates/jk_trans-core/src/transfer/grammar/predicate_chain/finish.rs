use crate::conjugate::{LexAux, StemFocus};
use crate::token::TeLink;
use super::*;
use super::mood::without_doing::closes_on_naide;
use super::promise::{asks_hearers_will, is_honorific_predicate, names_volitional_act};
use crate::transfer::NextContext;
use crate::transfer::context::DeMoClause;
use crate::transfer::grammar::{AdjacentMainClause, MainClause};
use crate::transfer::inflection::{Register, realize};

const SHAREABLE_NEEDS: [NecessityForm; 4] =
    [NecessityForm::Nakereba, NecessityForm::Nakute, NecessityForm::Naito, NecessityForm::Nakya];

#[derive(Clone, Copy)]
pub struct PredicateFinish<'t> {
    pub ctx: &'t crate::transfer::grammar::NeighborContext<'t>,
    pub content_tokens: &'t [Token],
    pub function_tokens: &'t [Token],
    pub tail: TailFacts,
    pub tail_negated_teiru: Option<NegatedTeiru>,
    pub ki_idiom: Option<KiIdiom>,
    pub de_mo_role: Option<DeMoRole>,
    pub argument_shift: ArgumentShift,
}

pub fn finish_predicate_match(
    facts: PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
    unknown: Vec<String>,
    read_roles: Vec<(usize, ReadRole)>,
) -> PredicateChainMatch {
    let (stem, inflection, argument_shift) = match finish_predicate_chain(facts, stem, inflection) {
        Ok(finished) => finished,
        Err(matched) => return *matched,
    };
    PredicateChainMatch {
        stem,
        inflection,
        rule_id: match argument_shift {
            ArgumentShift::AgentToSubject => RULE_PREDICATE_ACTIVE,
            _ => "chain.predicate",
        },
        argument_shift,
        unknown,
        read_roles,
    }
}

fn finish_predicate_chain(
    facts: PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> Result<(Stem, Inflection, ArgumentShift), Box<PredicateChainMatch>> {
    let mut inflection = settle_tail_negated_teiru(&facts, inflection);
    if is_dou_natteiru(&facts, &inflection) {
        return Err(Box::new(PredicateChainMatch::unrecorded(
            Stem::regular(DOU_NARU_STEM, PredKind::Copula),
            inflection,
            "idiom.dou_natteiru",
            Vec::new(),
        )));
    }
    ask_proposal(&facts, &mut inflection);
    let stem = offer_own_giving(&facts, stem, &mut inflection);
    mark_benefactive_give_promise(&facts, &stem, &mut inflection);
    let (go_to_do, function_tokens) = split_go_to_do(facts.function_tokens);
    let facts = PredicateFinish { function_tokens, ..facts };
    let stem = promise_go_and_give(&facts, stem, &mut inflection);
    mark_te_kuru_promise(&facts, go_to_do, &mut inflection);
    mark_oku_promise(&facts, &mut inflection);
    mark_masu_promise(&facts, &mut inflection);
    mark_open_promise(&facts, &stem, &mut inflection);
    mark_humble_volitional(&facts, &mut inflection);
    mark_cued_guess(&facts, &stem, &mut inflection);
    mark_negated_ka_reading(&facts, &stem, &mut inflection);
    mark_bare_invitation(&facts, &stem, &mut inflection);
    mark_will_question(&facts, &stem, &mut inflection);
    request_to_imperative(&facts, &mut inflection);
    mark_scornful_outburst(&facts, &mut inflection);
    retarget_relation_endings(&facts, &stem, &mut inflection);
    let stem = counterfactual_perfect_stem(&facts, stem, &inflection);
    let (stem, inflection) = humble_self_speech(&facts, stem, inflection);
    let (stem, inflection) = humble_permission_speech(&facts, stem, inflection);
    let (stem, inflection) = kizuku_missed_stem(&facts, stem, inflection);
    let (stem, inflection) = moushiwake_apology_stem(&facts, stem, inflection);
    let (stem, inflection) = de_mo_existence_negation(&facts, stem, inflection);
    let (stem, inflection) = verb_ha_mo_negation(&facts, stem, inflection);
    let stem = settle_contrast_focus(&facts, stem, &inflection);
    let inflection = te_mo_negation_past(&facts, &stem, inflection);
    let (stem, inflection) = potential_perfect_negation_stem(stem, inflection);
    let inflection = super::state_adnominal::state_adnominal_past(&facts, &stem, inflection);
    let (stem, inflection) = super::state_adnominal::lasting_past_adnominal(&facts, stem, inflection);
    let stem = super::state_adnominal::unaware_past_adnominal(stem, &inflection);
    let stem = super::state_adnominal::plain_you_na_adnominal(&facts, stem, &inflection);
    let stem = share_need(stem, &inflection);
    Ok((stem, inflection, facts.argument_shift))
}

fn ji_negates_shiru(facts: &PredicateFinish<'_>, verb: &Token) -> bool {
    let causativized = facts.function_tokens.first().is_some_and(Token::is_causative_aux);
    verb.lemma.as_ref() == "知る" && !causativized
}

fn ji_negation_stem(facts: &PredicateFinish<'_>, verb: &Token, kind: PredKind) -> Stem {
    let text = if ji_negates_shiru(facts, verb) { JI_NEGATION_SHIRU } else { JI_NEGATION_STEM };
    Stem::new(text, kind).marked(PredOp::Negate(NegKind::Ji))
}

fn share_need(stem: Stem, inflection: &Inflection) -> Stem {
    if inflection.final_mood() != Some(ir::FinalMood::Exclamative) || !takes_promise_shade(inflection) {
        return stem;
    }
    SHAREABLE_NEEDS
        .into_iter()
        .find_map(|form| stem.without_outer_layer_replayed(LayerOp::Obligation(Necessity::Must, form)))
        .map(|inner| Stem::layered(&inner, necessity_layer(necessity::named::MUST_SHARED, NecessityForm::Shared)))
        .unwrap_or(stem)
}

fn takes_promise_shade(inflection: &Inflection) -> bool {
    inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && matches!(
            inflection.final_mood(),
            Some(ir::FinalMood::Declarative | ir::FinalMood::Assertive | ir::FinalMood::Exclamative)
        )
        && inflection.ending.typed.final_shade.is_none()
}

fn give_promise(inflection: &mut Inflection) {
    inflection.ending = inflection.ending.with_final_shade(FinalShade::GivePromise);
}

fn give_promise_asking(inflection: &mut Inflection) {
    inflection.ending = inflection.ending.with_final_shade(FinalShade::GivePromiseAsking);
}

fn settle_tail_negated_teiru(facts: &PredicateFinish<'_>, inflection: Inflection) -> Inflection {
    let still_negated = inflection.polarity == Polarity::Negative;
    let negated_teiru = inflection
        .negated_teiru
        .or(facts.tail_negated_teiru)
        .filter(|negated| negated.entry == NegationEntry::Chain || still_negated);
    Inflection { negated_teiru, ..inflection }
}

fn is_dou_natteiru(facts: &PredicateFinish<'_>, inflection: &Inflection) -> bool {
    is_dou_naru(facts.content_tokens, facts.ctx.previous_content_last_token)
        && inflection.is_bare_final()
        && inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && progressive_prefix_len(facts.function_tokens, 0).is_some()
        && facts.function_tokens.iter().any(|token| {
            token.is_lemma(pos::NOMINALIZING_PARTICLE, "の") || token.is_lemma(pos::FINAL_PARTICLE, "の")
        })
}

fn mark_benefactive_give_promise(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: &mut Inflection,
) {
    if inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.final_mood() == Some(ir::FinalMood::Declarative)
        && inflection.ending.typed.final_shade.is_none()
        && !facts.ctx.before.third_person_topic()
        && stem.outer_is_benefactive()
        && ends_with_offer(facts.function_tokens, inflection.polite)
    {
        let shade = if inflection.polite { FinalShade::GivePromise } else { FinalShade::HumbleVolitional };
        inflection.ending = inflection.ending.with_final_shade(shade);
    }
}

fn ends_with_offer(function: &[Token], polite: bool) -> bool {
    match function {
        [.., give, masu] if polite => {
            give.is_give_benefactive_aux() && masu.is_masu() && masu.form.is_plain(JaForm::Terminal)
        }
        [.., yaru] if !polite => yaru.is_lemma(pos::VERB_NON_INDEPENDENT, "遣る") && yaru.form.is_plain(JaForm::Terminal),
        _ => false,
    }
}

fn after_volitional_give<'t>(content: &'t [Token], function: &'t [Token]) -> Option<&'t [Token]> {
    let (give, rest) = match function.iter().rposition(Token::has_give_benefactive_lemma) {
        Some(at) => (&function[at], &function[at + 1..]),
        None => (content.last()?, function),
    };
    if !(give.is(pos::VERB) && give.has_give_benefactive_lemma()) {
        return None;
    }
    match rest {
        _ if give.form.is(JaForm::Volitional) => Some(rest),
        [masu, after @ ..] if masu.is_masu() && masu.form.is(JaForm::Volitional) => Some(after),
        _ => None,
    }
}

fn urges_listener(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "ぜ")
        || (token.is(pos::FINAL_PARTICLE) && semantic_class::has_exact_lemma(token, SemClass::NeYoLemma))
}

fn asks_with_proposal(next: &NextContext<'_>, polite: bool) -> bool {
    if next.is_question_punct() {
        return polite || next.sentence.wh_clause_before;
    }
    polite && next.sentence.wh_wonder_before && next.next_is_vocative()
}

fn ask_proposal(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let next = &facts.ctx.next;
    if inflection.final_mood() == Some(ir::FinalMood::Propositive)
        && inflection.ending.typed.final_shade.is_none()
        && inflection.polarity == Polarity::Affirmative
        && asks_with_proposal(next, inflection.polite)
    {
        inflection.ending = FrameEnding::WONDER.keep_marks(inflection.ending);
    }
}

fn names_parties(before: &crate::transfer::grammar::BeforeCues<'_>) -> bool {
    before.first_person_ga() || before.second_person_receiver()
}

fn offers_own_giving(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &Inflection) -> bool {
    let before = &facts.ctx.before;
    inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.final_mood() == Some(ir::FinalMood::Propositive)
        && inflection.ending.typed.final_shade.is_none()
        && (stem.text.ends_with(GIVE_STEM_END) || stem.text.ends_with(HUMBLE_GIVE_STEM_END))
        && after_volitional_give(facts.content_tokens, facts.function_tokens).is_some_and(|rest| {
            if names_parties(before) {
                return inflection.polite || !rest.iter().any(urges_listener);
            }
            !rest.iter().any(urges_listener)
                && !facts.ctx.scope.written_line()
                && !before.joint_action()
        })
}

fn offer_own_giving(facts: &PredicateFinish<'_>, stem: Stem, inflection: &mut Inflection) -> Stem {
    if !offers_own_giving(facts, &stem, inflection) {
        return stem;
    }
    if !inflection.polite || !names_parties(&facts.ctx.before) {
        inflection.ending = FrameEnding::CONFIRM.keep_marks(inflection.ending);
        return stem;
    }
    inflection.ending = FrameEnding::DECLARATIVE.keep_marks(inflection.ending);
    give_promise(inflection);
    let spaced_giver = stem.text.ends_with(GIVE_STEM_END) && stem.text.chars().count() > 1;
    spaced_giver.then(|| humble_give_stem(&stem)).flatten().unwrap_or(stem)
}

fn split_go_to_do(function_tokens: &[Token]) -> (bool, &[Token]) {
    match function_tokens {
        [ni, iku, rest @ ..]
            if ni.is_surface(pos::CASE_PARTICLE, "に") && iku.is(pos::VERB) && iku.lemma.as_ref() == "行く" =>
        {
            (true, rest)
        }
        _ => (false, function_tokens),
    }
}

fn mark_te_kuru_promise(facts: &PredicateFinish<'_>, go_to_do: bool, inflection: &mut Inflection) {
    let PredicateFinish { ctx, content_tokens, function_tokens, .. } = *facts;
    if takes_promise_shade(inflection)
        && (!ctx.next.is_question_punct() || ends_with_ne(function_tokens))
        && !ctx.before.other_subject()
        && let Some(head) = content_tokens.last()
        && let [te, ku, rest @ ..] = function_tokens
        && te.is_te_de()
        && ku.is(pos::VERB_NON_INDEPENDENT)
        && ku.lemma.as_ref() == "来る"
        && te_kuru_tail_ok(ku, rest)
        && head.is(pos::VERB)
        && is_speaker_errand(head, content_tokens, go_to_do, ctx)
    {
        if ctx.next.is_question_punct() {
            give_promise_asking(inflection);
        } else {
            give_promise(inflection);
        }
    }
}

fn ends_with_ne(function_tokens: &[Token]) -> bool {
    function_tokens.last().is_some_and(|last| last.is_lemma(pos::FINAL_PARTICLE, "ね"))
}

fn te_kuru_tail_ok(ku: &Token, rest: &[Token]) -> bool {
    let (polite_form, tail) = match rest {
        [masu, tail @ ..] if masu.is_masu() && masu.form.is_plain(JaForm::Terminal) => {
            (true, tail)
        }
        _ => (false, rest),
    };
    let particle_ok = match tail {
        [] => true,
        [p] => p.is_final_particle_of(SemClass::FinalWaNeYoZoZeSaLemma),
        [wa, p] => {
            wa.is_lemma(pos::FINAL_PARTICLE, "わ")
                && p.is_final_particle_of(SemClass::NeYoLemma)
        }
        _ => false,
    };
    let form_ok = if polite_form {
        ku.form.is_plain(JaForm::Continuative)
    } else {
        ku.form.is_plain(JaForm::Terminal)
    };
    particle_ok && form_ok
}

fn is_yaru_read_as_do(head: &Token, previous_last_token: Option<&Token>) -> bool {
    semantic_class::has_sym(head.lemma.sym(), SemClass::YaruVerb)
        && previous_last_token_blocks_yaru_kuru(previous_last_token)
}

const SELF_ERRAND_EXEMPT_CLASSES: [SemClass; 2] =
    [SemClass::Nonvolitional, SemClass::TeKuruIncomingVerb];

fn is_done_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_SURU_CAPABLE) || token.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
}

fn is_speaker_errand(
    head: &Token,
    content_tokens: &[Token],
    go_to_do: bool,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> bool {
    if go_to_do {
        return true;
    }
    let done_noun = match content_tokens {
        [.., noun, _] => Some(noun),
        _ => ctx.previous_content_last_token,
    };
    let done_without_act = head.lemma.as_ref() == "為る"
        && !done_noun.is_some_and(|noun| {
            is_done_noun(noun)
                && !semantic_class::has_sym(noun.lemma.sym(), SemClass::Nonvolitional)
        });
    let arrives_as_yaru = semantic_class::has_sym(head.lemma.sym(), SemClass::YaruVerb)
        && !is_yaru_read_as_do(head, ctx.previous_content_last_token);
    let moves_unclaimed = !ctx.before.speaker_cue()
        && !ctx.before.future_cue()
        && semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsErrandVerb);
    !done_without_act
        && !arrives_as_yaru
        && !moves_unclaimed
        && names_volitional_act(content_tokens, &SELF_ERRAND_EXEMPT_CLASSES)
}

fn go_and_give_stem(stem: &Stem) -> Option<Stem> {
    let give = benefactive_layer(benefactive::named::GIVE_TE);
    let come = LayerOp::TeAux(TeAuxKind::Come);
    let done = stem.without_outer_layer(give.op)?.without_outer_layer(come)?;
    let given = Stem::layered(&done, give).inherit_source(&done);
    let back = Layer::new(come, Join::Go, "고 오", PredKind::Action);
    Some(Stem::layered(&given, back))
}

fn promise_go_and_give(facts: &PredicateFinish<'_>, stem: Stem, inflection: &mut Inflection) -> Stem {
    let ctx = facts.ctx;
    let offered = matches!(
        facts.function_tokens,
        [te, ku, give_te, yaru, rest @ ..]
            if te.is_te_de()
                && ku.is_lemma(pos::VERB_NON_INDEPENDENT, "来る")
                && give_te.is_te_de()
                && yaru.is_lemma(pos::VERB_NON_INDEPENDENT, "遣る")
                && yaru.form.is_plain(JaForm::Terminal)
                && rest.iter().all(|token| token.is(pos::FINAL_PARTICLE))
    );
    if !offered
        || inflection.tense != Tense::NonPast
        || inflection.polarity != Polarity::Affirmative
        || ctx.next.is_question_punct()
        || ctx.before.other_subject()
    {
        return stem;
    }
    let Some(joined) = go_and_give_stem(&stem) else {
        return stem;
    };
    give_promise(inflection);
    joined
}

fn mark_oku_promise(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    if takes_promise_shade(inflection)
        && !ctx.next.is_question_punct()
        && ctx.next.is_final_or_bracket()
        && speaker_oku_promise(facts.function_tokens)
    {
        give_promise(inflection);
    }
}

fn mark_masu_promise(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    if takes_promise_shade(inflection)
        && !ctx.next.is_question_punct()
        && !ctx.before.other_subject()
        && facts.content_tokens.len() == 1
        && (volition_masu_promise(&facts.content_tokens[0], facts.function_tokens)
            || (ctx.prev.previous_ends_you_ni()
                && you_ni_suru_resolution(&facts.content_tokens[0], facts.function_tokens)))
    {
        give_promise(inflection);
    }
}

fn mark_open_promise(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    if takes_promise_shade(inflection)
        && stem.kind != PredKind::Descriptive
        && !ctx.next.is_question_punct()
        && ctx.next.is_final_or_bracket()
        && !ctx.before.other_subject()
        && open_promise(PromiseFacts {
            content_tokens: facts.content_tokens,
            function_tokens: facts.function_tokens,
            speaker_cue_before: ctx.before.speaker_cue(),
            future_cue_before: ctx.before.future_cue(),
            habitual_before: ctx.next.sentence.habitual_before,
            also_marked_before: ctx.before.also_marked(),
            first_person_before: ctx.before.first_person_subject(),
            potential: stem.outer_is_potential(),
            honorific_si: is_honorific_predicate(stem, facts.content_tokens),
        })
    {
        give_promise(inflection);
    }
}

fn mark_humble_volitional(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    if inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.final_mood() == Some(ir::FinalMood::Declarative)
        && inflection.ending.typed.final_shade.is_none()
        && !ctx.next.is_question_punct()
        && ctx.next.is_final_or_bracket()
        && !ctx.before.other_subject()
        && is_bare_show_resolve(facts.content_tokens, facts.function_tokens)
    {
        inflection.ending = inflection.ending.with_final_shade(FinalShade::HumbleVolitional);
    }
}

fn closes_as_told_guess(function_tokens: &[Token]) -> bool {
    let told_alone = function_tokens.last().is_none_or(|last| {
        !last.is(pos::FINAL_PARTICLE) || last.lemma.as_ref() == "よ" || last.lemma.as_ref() == "わ"
    });
    let guesses_already = |token: &Token| token.is_lemma(pos::AUX_VERB, "まい");
    told_alone
        && !function_tokens
            .iter()
            .any(|token| token.is(pos::NOMINALIZING_PARTICLE) || guesses_already(token))
}

fn mark_cued_guess(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    let own_act = ctx.before.speaker_cue()
        && volitional_act(facts.content_tokens, stem.outer_is_potential(), is_honorific_predicate(stem, facts.content_tokens));
    if inflection.tense == Tense::NonPast
        && matches!(
            inflection.final_mood(),
            Some(ir::FinalMood::Declarative | ir::FinalMood::Assertive | ir::FinalMood::Exclamative)
        )
        && inflection.is_bare_final()
        && inflection.ending.typed.final_shade.is_none()
        && ctx.before.guess_cue()
        && !ctx.next.is_question_punct()
        && ctx.next.is_final_or_bracket()
        && !own_act
        && closes_as_told_guess(facts.function_tokens)
    {
        inflection.ending = FrameEnding::GUESS_WILL_FINAL.keep_marks(inflection.ending);
    }
}

fn humble_volitional_ending(ending: FrameEnding) -> FrameEnding {
    FrameEnding::DECLARATIVE.keep_marks(ending).with_final_shade(FinalShade::HumbleVolitional)
}

fn humble_self_speech(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    mut inflection: Inflection,
) -> (Stem, Inflection) {
    let next = &facts.ctx.next;
    let closes = is_humble_self_clause(&stem, inflection.tense, inflection.polarity)
        && inflection.ending.typed.final_shade.is_none()
        && next.is_final_or_symbol();
    if !closes {
        return (stem, inflection);
    }
    let ends_volitional =
        facts.function_tokens.last().is_some_and(|token| token.form.is(JaForm::Volitional));
    match inflection.final_mood() {
        Some(ir::FinalMood::Question) => return humble_asking(stem, inflection),
        Some(ir::FinalMood::Propositive) => {
            inflection.ending = humble_volitional_ending(inflection.ending);
        }
        Some(ir::FinalMood::Declarative) if !next.is_question_punct() && ends_volitional => {
            inflection.ending = humble_volitional_ending(inflection.ending);
        }
        Some(ir::FinalMood::Declarative)
            if !next.is_question_punct() && !facts.ctx.before.third_person_topic() =>
        {
            let will = Layer::gyeot(Join::Text, PredKind::Descriptive);
            return (Stem::layered_regular(&stem, will), inflection);
        }
        _ => {}
    }
    (stem, inflection)
}

fn humble_asking(stem: Stem, mut inflection: Inflection) -> (Stem, Inflection) {
    let formal_ask = inflection.polite
        && matches!(
            inflection.final_mood(),
            Some(ir::FinalMood::Question | ir::FinalMood::Declarative)
        );
    if formal_ask {
        let will = Layer::gyeot(Join::Text, PredKind::Descriptive);
        return (Stem::layered_regular(&stem, will), inflection);
    }
    inflection.ending = FrameEnding::WONDER.keep_marks(inflection.ending);
    (stem, inflection)
}

fn humble_permission_base(stem: &Stem) -> Option<Stem> {
    let humble = stem.without_potential_layer()?;
    humble.outer_is_causative_marker().then_some(humble)
}

fn humble_permission_speech(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    let plain_question = inflection.final_mood() == Some(ir::FinalMood::Declarative)
        && facts.ctx.next.is_question_punct();
    let asks = inflection.has_question() || plain_question;
    let humble = humble_permission_base(&stem);
    let Some(humble) = humble.filter(|_| asks && inflection.tense == Tense::NonPast) else {
        return (stem, inflection);
    };
    let permission = Stem::layered(&humble, Layer::permission());
    if inflection.polarity == Polarity::Affirmative {
        return (permission, inflection);
    }
    if !inflection.is_bare_final() {
        return (stem, inflection);
    }
    humble_asking(permission, inflection.with_polarity(Polarity::Affirmative))
}

fn is_polite_negative_ka(function_tokens: &[Token]) -> bool {
    let [.., masu, zu, ka] = function_tokens else {
        return false;
    };
    masu.is_masu()
        && masu.form.is_plain(JaForm::Irrealis)
        && zu.is_lemma(pos::AUX_VERB, "ず")
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
}

fn is_plain_negative_ka(function_tokens: &[Token]) -> bool {
    let [.., negation, ka] = function_tokens else {
        return false;
    };
    (negation.is_lemma(pos::AUX_VERB, "ない") || negation.is_lemma(pos::AUX_VERB, "ず"))
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
}

fn invitation_form_fits(facts: &PredicateFinish<'_>, polite: bool) -> bool {
    let ctx = facts.ctx;
    if polite {
        return is_polite_negative_ka(facts.function_tokens)
            && (ctx.before.invitation_cue() || !ctx.before.person_subject());
    }
    is_plain_negative_ka(facts.function_tokens)
        && !ctx.next.exclaim_first_in_run()
        && !ctx.before.uninvitable_subject()
}

fn has_binding_particle(function_tokens: &[Token]) -> bool {
    function_tokens.iter().any(|token| token.is(pos::BINDING_PARTICLE))
}

fn invitation_op_fits(op: Option<PredOp>) -> bool {
    matches!(
        op,
        None | Some(
            PredOp::Benefactive
                | PredOp::BenefactiveHonorific
                | PredOp::Honorific
                | PredOp::HonorificCome
                | PredOp::Causative
                | PredOp::CausativeLexical
                | PredOp::Lexical(
                    LexAux::Benefactive { .. }
                        | LexAux::BenefactiveHonorific
                        | LexAux::HonorificCome
                        | LexAux::Causative
                )
        )
    )
}

const STATE_OR_COGNITION_CLASSES: [SemClass; 2] =
    [SemClass::Nonvolitional, SemClass::NegativeQuestionVerb];

fn has_tari(function_tokens: &[Token]) -> bool {
    function_tokens.iter().any(|token| token.is_lemma(pos::ADVERBIAL_PARTICLE, "たり"))
}

pub fn is_volitional_act(content_tokens: &[Token]) -> bool {
    names_volitional_act(content_tokens, &STATE_OR_COGNITION_CLASSES)
}

fn names_plain_volitional_act(content_tokens: &[Token], function_tokens: &[Token]) -> bool {
    is_volitional_act(content_tokens) && !has_tari(function_tokens) && !has_binding_particle(function_tokens)
}

pub fn names_negated_invitation(content_tokens: &[Token], function_tokens: &[Token]) -> bool {
    names_plain_volitional_act(content_tokens, function_tokens) && is_plain_negative_ka(function_tokens)
}

fn asks_negated_volitional_act(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: &Inflection,
) -> bool {
    let ctx = facts.ctx;
    inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Negative
        && inflection.final_mood() == Some(ir::FinalMood::Question)
        && inflection.ending.typed.final_shade.is_none()
        && !ctx.next.sentence.wh_clause_before
        && stem.kind == PredKind::Action
        && names_plain_volitional_act(facts.content_tokens, facts.function_tokens)
        && inflection.negated_teiru.is_none()
        && ctx.prev.previous_verb_ha_mo.is_none()
        && invitation_op_fits(stem.outer_op())
}

fn is_n_negation_ka(function_tokens: &[Token]) -> bool {
    let without_kai_tail = match function_tokens {
        [head @ .., i] if i.is_surface(pos::FINAL_PARTICLE, "い") => head,
        all => all,
    };
    let [before @ .., negation, ka] = without_kai_tail else {
        return false;
    };
    negation.is_n_negation()
        && ka.is_surface(pos::FINAL_PARTICLE, "か")
        && !before.last().is_some_and(Token::is_masu)
}

fn scolds_with_n_negation(facts: &PredicateFinish<'_>) -> bool {
    let next = &facts.ctx.next;
    is_n_negation_ka(facts.function_tokens)
        && !next.is_question_punct()
        && (next.is_final_or_bracket() || next.is_comma())
        && !facts.ctx.before.uninvitable_subject()
}

fn asks_to_join_bare(facts: &PredicateFinish<'_>) -> bool {
    let Some((negation, before)) = facts.function_tokens.split_last() else {
        return false;
    };
    let tries = before.last().is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "見る"));
    negation.is_lemma(pos::AUX_VERB, "ない")
        && negation.form.is_plain(JaForm::Terminal)
        && facts.ctx.next.is_question_punct()
        && !facts.ctx.before.uninvitable_subject()
        && (tries || facts.ctx.before.invitation_cue())
}

fn mark_bare_invitation(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    if !asks_to_join_bare(facts) {
        return;
    }
    let mut asked = inflection.clone();
    asked.ending = FrameEnding::QUESTION.keep_marks(inflection.ending);
    if asks_negated_volitional_act(facts, stem, &asked) {
        inflection.ending = asked.ending.with_final_shade(FinalShade::InvitationQuestion);
    }
}

fn mark_will_question(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    let ctx = facts.ctx;
    if inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && inflection.is_bare_final()
        && ctx.next.is_question_punct()
        && !ctx.next.sentence.wh_clause_before
        && !ctx.next.sentence.habitual_before
        && !ctx.before.uninvitable_subject()
        && ctx.prev.previous_verb_ha_mo.is_none()
        && stem.kind == PredKind::Action
        && volitional_act(facts.content_tokens, stem.outer_is_potential(), is_honorific_predicate(stem, facts.content_tokens))
        && asks_hearers_will(facts.content_tokens, facts.function_tokens, ctx.before.joint_action())
    {
        inflection.ending = inflection.ending.with_final_shade(FinalShade::WillQuestion);
    }
}

fn mark_negated_ka_reading(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    if !asks_negated_volitional_act(facts, stem, inflection) {
        return;
    }
    if scolds_with_n_negation(facts) {
        inflection.polarity = Polarity::Affirmative;
        inflection.ending = FrameEnding::IMPERATIVE.keep_marks(inflection.ending);
    } else if facts.ctx.next.is_final_or_bracket()
        && invitation_form_fits(facts, inflection.polite)
    {
        inflection.ending = inflection.ending.with_final_shade(FinalShade::InvitationQuestion);
    }
}

fn request_to_imperative(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    if facts.tail.kudasai_request && inflection.is_bare_final() {
        inflection.ending = FrameEnding::IMPERATIVE.keep_marks(inflection.ending);
        inflection.polite = true;
    }
}

fn mark_scornful_outburst(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let trailing = facts.function_tokens.iter().rev().take_while(|t| t.is(pos::FINAL_PARTICLE)).count();
    if inflection.polarity == Polarity::Affirmative
        && facts.ctx.next.is_final_or_bracket()
        && let [.., yagaru, te] = &facts.function_tokens[..facts.function_tokens.len() - trailing]
        && yagaru.is_lemma(pos::AUX_VERB, "やがる")
        && te.is_te_de()
    {
        inflection.ending = FrameEnding::NANTE.keep_marks(inflection.ending);
    }
}

fn retarget_relation_endings(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &mut Inflection) {
    if written_te_form_applies(facts, stem, inflection) {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::AND_TE);
    }
    if closes_written_stem_cause(facts, inflection) {
        inflection.ending = ir::retarget_relation(inflection.ending, written_cause_ending(stem));
    }
    if facts.tail.wonder_close == Some(WonderClose::Go) && inflection.polarity == Polarity::Affirmative {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(Rel::And));
    }
    if (facts.tail.wonder_close == Some(WonderClose::Deoni) || facts.ki_idiom == Some(KiIdiom::Wake))
        && ir::has_relation(inflection.ending, Rel::Condition)
        && inflection.polarity == Polarity::Affirmative
    {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(Rel::Deoni));
    }
    if let Some(relation) = tara_before_past_main_clause(facts, inflection) {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(relation));
    }
    if let Some(relation) = condition_finds_past_fact(facts, inflection) {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(relation));
    }
    if facts.ki_idiom == Some(KiIdiom::Careful)
        && ir::has_relation(inflection.ending, Rel::And)
        && inflection.polarity == Polarity::Affirmative
    {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(Rel::Sequence));
    }
    retarget_alternation_close(facts, inflection);
    close_head_with_retried_relation(facts, stem, inflection);
}

fn retarget_alternation_close(facts: &PredicateFinish<'_>, inflection: &mut Inflection) {
    let closes_alternation = facts.content_tokens.first().is_some_and(Token::is_alternation_close);
    if closes_alternation && ir::continues_clause(inflection.ending) {
        inflection.ending = ir::retarget_relation(inflection.ending, ir::relation(Rel::Alternating));
        inflection.tense = Tense::Past;
    }
}

fn close_head_with_retried_relation(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: &mut Inflection,
) {
    let Some(relation) = facts.ctx.next.relation_ending() else {
        return;
    };
    let Some(ending) = ir::head_copula_closed_with(inflection.ending, relation) else {
        return;
    };
    let closed = Inflection { ending, ..inflection.clone() };
    let register = if closed.polite { Register::Haeyo } else { Register::Plain };
    if realize(stem, &closed, register).is_some() {
        *inflection = closed;
    }
}

fn counterfactual_perfect_stem(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: &Inflection,
) -> Stem {
    if !ir::has_relation(inflection.ending, Rel::Counterfactual)
        || !is_past_progressive_condition(facts)
    {
        return stem;
    }
    match stem.without_outer_layer(LayerOp::Progressive) {
        Some(perfect) => perfect.with_focus(stem.focus),
        None => stem,
    }
}

fn written_te_form_applies(facts: &PredicateFinish<'_>, stem: &Stem, inflection: &Inflection) -> bool {
    ir::has_relation(inflection.ending, Rel::And)
        && facts.ctx.scope.written_line()
        && inflection.polarity == Polarity::Affirmative
        && inflection.tense == Tense::NonPast
        && !facts.ctx.next.main_clause_directive()
        && !facts.ctx.next.content_first_token.is_some_and(|next| next.is(pos::VERB_NON_INDEPENDENT))
        && ends_with_te_or_renyou(facts)
        && (stem.takes_written_te_form() || sino_te_form_applies(facts, stem))
}

fn closes_written_stem_cause(facts: &PredicateFinish<'_>, inflection: &Inflection) -> bool {
    ir::has_relation(inflection.ending, Rel::Sequence)
        && facts.ctx.scope.written_line()
        && inflection.polarity == Polarity::Affirmative
        && last_token(facts).is_some_and(|last| {
            last.form.is_stem_continuative() && last.mark.te_link == Some(TeLink::Cause)
        })
}

fn written_cause_ending(stem: &Stem) -> FrameEnding {
    if stem.text.ends_with(['하', '되']) { ir::AND_TE } else { ir::INFINITIVE }
}

fn sino_te_form_applies(facts: &PredicateFinish<'_>, stem: &Stem) -> bool {
    stem.text.ends_with('하')
        && ends_with_te(facts)
        && is_suru_compound(facts.content_tokens)
        && (!facts.ctx.next.is_comma() || facts.content_tokens.iter().any(names_a_means))
}

fn is_suru_compound(content: &[Token]) -> bool {
    let [.., last] = content else {
        return false;
    };
    if !last.conjugation_type.is(ctype::SA_IRREGULAR) {
        return false;
    }
    if !last.is_lemma(pos::VERB, "為る") {
        return true;
    }
    content.len().checked_sub(2).and_then(|noun| content.get(noun)).is_some_and(|noun| noun.is(pos::NOUN))
}

fn names_a_means(token: &Token) -> bool {
    let means = SemClass::MeansVerb;
    semantic_class::has_sym(token.lemma.sym(), means) || semantic_class::has_sym(token.surface.sym(), means)
}

fn last_token<'a>(facts: &PredicateFinish<'a>) -> Option<&'a Token> {
    facts.function_tokens.last().or(facts.content_tokens.last())
}

fn ends_with_te(facts: &PredicateFinish<'_>) -> bool {
    last_token(facts).is_some_and(Token::is_te_de)
}

fn ends_with_te_or_renyou(facts: &PredicateFinish<'_>) -> bool {
    last_token(facts)
        .is_some_and(|last| last.is_te_de() || last.form.is_plain(JaForm::Continuative))
}

fn tara_before_past_main_clause(facts: &PredicateFinish<'_>, inflection: &Inflection) -> Option<Rel> {
    let ctx = facts.ctx;
    let last = facts.function_tokens.last()?;
    let progressive = is_past_progressive_condition(facts);
    let ends_with_tara = last.is_lemma(pos::AUX_VERB, "たら") && last.form.is(JaForm::Conditional);
    let ends_with_progressive_ba = progressive && last.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば");
    let main_clause = ctx.next.main_clause();
    if !ir::has_relation(inflection.ending, Rel::Condition)
        || !(ends_with_tara || ends_with_progressive_ba)
        || main_clause == MainClause::Other
        || ctx.next.sentence.wh_clause_before
        || ctx.next.wh_follows()
        || (ctx.next.noun_phrase_follows() && main_clause != MainClause::Conjecture)
        || ctx.next.quoted_nominal_follows()
        || ctx.next.habit_follows()
        || (ctx.next.plan_follows() && main_clause != MainClause::Conjecture)
        || repeats_condition_verb(facts)
    {
        return None;
    }
    if ends_with_progressive_ba {
        return (!ctx.next.sentence.habitual_before).then_some(Rel::Counterfactual);
    }
    let supposes_the_opposite = inflection.polarity == Polarity::Negative
        || negates_lexically(facts)
        || ctx.next.sentence.hypothetical_before;
    if is_cognition_condition(facts) && !supposes_the_opposite {
        return Some(Rel::Deoni);
    }
    if supposes_the_opposite || main_clause == MainClause::Conjecture || knowing_state_condition(facts) {
        return Some(Rel::Counterfactual);
    }
    let event_cue = ctx.next.sentence.event_cue_before || ctx.next.event_cue_after();
    match main_clause {
        MainClause::PastNegated => progressive.then_some(Rel::Counterfactual),
        MainClause::PastSurprise | MainClause::PastPerceiving => Some(Rel::Deoni),
        MainClause::PastRegret | MainClause::PastUnrealised if progressive && !event_cue => Some(Rel::Counterfactual),
        MainClause::PastPlain | MainClause::PastRegret
            if !event_cue
                && (mental_state_progressive_condition_before_open_main(facts)
                    || progressive_condition_before_consequent_state(facts)) =>
        {
            Some(Rel::Counterfactual)
        }
        _ if event_cue => Some(Rel::Deoni),
        _ => (progressive && !ctx.next.sentence.habitual_before).then_some(Rel::Background),
    }
}

fn knowing_state_condition(facts: &PredicateFinish<'_>) -> bool {
    is_past_progressive_condition(facts)
        && facts.content_tokens.last().is_some_and(|verb| {
            semantic_class::has_sym(verb.lemma.sym(), SemClass::PcIsCognitionProgressive)
        })
}

fn mental_state_progressive_condition_before_open_main(facts: &PredicateFinish<'_>) -> bool {
    is_past_progressive_condition(facts) && names_mental_state(facts) && !found_event_follows(facts)
}

fn progressive_condition_before_consequent_state(facts: &PredicateFinish<'_>) -> bool {
    is_past_progressive_condition(facts)
        && facts.ctx.next.adjacent_main_clause() == AdjacentMainClause::Consequent
}

fn found_event_follows(facts: &PredicateFinish<'_>) -> bool {
    matches!(
        facts.ctx.next.adjacent_main_clause(),
        AdjacentMainClause::Finding | AdjacentMainClause::Action
    )
}

fn names_mental_state(facts: &PredicateFinish<'_>) -> bool {
    facts
        .content_tokens
        .first()
        .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::EmotionCognitionLemma))
}

fn condition_finds_past_fact(facts: &PredicateFinish<'_>, inflection: &Inflection) -> Option<Rel> {
    let ctx = facts.ctx;
    let last = facts.function_tokens.last()?;
    let finds_by_tara = last.is_lemma(pos::AUX_VERB, "たら") && last.form.is(JaForm::Conditional);
    let finds_by_to = last.is_surface(pos::CONJUNCTIVE_PARTICLE, "と");
    let main_clause = ctx.next.adjacent_main_clause();
    let progressive = is_past_progressive_condition(facts);
    let reports_past_fact = match main_clause {
        AdjacentMainClause::Other => {
            progressive
                && finds_by_tara
                && matches!(
                    ctx.next.main_clause(),
                    MainClause::PastPlain | MainClause::PastSurprise | MainClause::PastPerceiving
                )
        }
        AdjacentMainClause::Action | AdjacentMainClause::Finding | AdjacentMainClause::Ongoing => true,
        AdjacentMainClause::Consequent | AdjacentMainClause::Descriptive => {
            !(finds_by_tara && progressive)
        }
    };
    if !ir::has_relation(inflection.ending, Rel::Condition)
        || !(finds_by_tara || finds_by_to)
        || !reports_past_fact
        || inflection.polarity == Polarity::Negative
        || negates_lexically(facts)
        || ctx.next.sentence.wh_clause_before
        || ctx.next.sentence.hypothetical_before
        || ctx.next.sentence.habitual_before
        || ctx.next.wh_follows()
        || ctx.next.noun_phrase_follows()
        || ctx.next.quoted_nominal_follows()
        || ctx.next.habit_follows()
        || ctx.next.plan_follows()
        || repeats_condition_verb(facts)
        || !names_event_verb(facts)
        || (finds_by_to && is_discourse_marker_condition(facts))
    {
        return None;
    }
    Some(if progressive {
        Rel::Background
    } else if finds_by_to {
        Rel::Discovery
    } else {
        Rel::Deoni
    })
}

fn names_event_verb(facts: &PredicateFinish<'_>) -> bool {
    facts.content_tokens.last().is_some_and(|head| {
        head.is(pos::VERB) && !semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsStativeNegationHost)
    })
}

fn is_discourse_marker_condition(facts: &PredicateFinish<'_>) -> bool {
    facts.content_tokens.first().is_some_and(|verb| {
        semantic_class::has_sym(verb.lemma.sym(), SemClass::DiscourseMarkerVerb)
            || (semantic_class::has_sym(verb.lemma.sym(), SemClass::LookBackVerb)
                && object_noun(facts).is_some_and(|object| !is_faced_noun(object)))
    })
}

fn object_noun<'t>(facts: &PredicateFinish<'t>) -> Option<&'t Token> {
    let (env, index) = facts.ctx.next.lazy.env_and_index()?;
    let object = env.kakari.dependents(index).map(|dependent| &env.segments[dependent]).find(|segment| {
        segment
            .function(env.tokens)
            .last()
            .is_some_and(|last| last.is_surface(pos::CASE_PARTICLE, "を"))
    })?;
    object.content(env.tokens).last()
}

fn is_faced_noun(noun: &Token) -> bool {
    crate::transfer::grammar::nominal_chain::is_dative_personal(noun)
        || [SemClass::DirectionNoun, SemClass::SpatialAdverbialNoun]
            .into_iter()
            .any(|class| semantic_class::has_sym(noun.lemma.sym(), class))
}

fn repeats_condition_verb(facts: &PredicateFinish<'_>) -> bool {
    let next = &facts.ctx.next;
    next.kind() == Some(BunsetsuKind::Predicate)
        && facts
            .content_tokens
            .last()
            .zip(next.content_first_token)
            .is_some_and(|(cond, repeated)| cond.lemma == repeated.lemma)
}

fn is_cognition_condition(facts: &PredicateFinish<'_>) -> bool {
    facts
        .content_tokens
        .first()
        .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::TaraDiscoveryVerb))
}

fn is_past_progressive_condition(facts: &PredicateFinish<'_>) -> bool {
    let tokens = facts.content_tokens.iter().chain(facts.function_tokens);
    tokens.rev().nth(1).is_some_and(te_aux::is_iru_auxiliary)
}

fn negates_lexically(facts: &PredicateFinish<'_>) -> bool {
    let tokens = facts.content_tokens.iter().chain(facts.function_tokens);
    tokens.rev().nth(1).is_some_and(|before_tara| {
        before_tara.is_lemma_untagged(pos::ADJECTIVE, "無い") || before_tara.is_lemma(pos::AUX_VERB, "ない")
    })
}

fn kizuku_missed_stem(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    let desiderative_negation = facts
        .function_tokens
        .iter()
        .any(|token| token.is_lemma(pos::AUX_VERB, "たい"));
    if facts.tail.is_kizuku
        && inflection.polarity == Polarity::Negative
        && !desiderative_negation
        && (facts.tail.is_notice || stem.text == "깨닫")
        && let Some(missed) = Stem::from_rule_form(
            if facts.tail.is_notice {
                "알아차리지 못하다"
            } else {
                "눈치채지 못하다"
            },
            PredKind::Action,
        )
        .map(|missed| missed.marked(PredOp::Negate(NegKind::Potential)))
    {
        (missed, inflection.with_polarity(Polarity::Affirmative))
    } else {
        (stem, inflection)
    }
}

fn potential_perfect_negation_stem(
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    let cannot = (inflection.negated_teiru.is_some_and(|negated| negated.is_perfect())
        && inflection.past_korean_only
        && inflection.polarity == Polarity::Negative)
    .then(|| super::mood::perfect_cannot_stem(&stem))
    .flatten();
    match cannot {
        Some(cannot) => (cannot, inflection.with_polarity(Polarity::Affirmative)),
        None => (stem, inflection),
    }
}

fn moushiwake_apology_stem(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    let is_moushiwake_ari = matches!(
        facts.content_tokens,
        [noun, verb]
            if is_moushiwake_noun(noun)
                && verb.is_exist_verb()
    );
    let starts_with_masen = matches!(
        facts.function_tokens,
        [first, second, ..]
            if first.is_masu()
                && second.is_lemma(pos::AUX_VERB, "ず")
    );
    if is_moushiwake_ari && starts_with_masen {
        match Stem::from_rule_form("죄송하다", PredKind::Descriptive) {
            Some(sorry_stem) => (sorry_stem, inflection.with_polarity(Polarity::Affirmative)),
            None => (stem, inflection),
        }
    } else {
        (stem, inflection)
    }
}

fn split_at_negation(stem: &Stem) -> Option<(&[Layer], &Layer, &[Layer])> {
    let layers = stem.layer_data()?.layers.as_slice();
    let negated_at = layers.iter().position(|layer| matches!(layer.op, LayerOp::Negate(_)))?;
    let (before, from_negation) = layers.split_at(negated_at);
    let (negation, after) = from_negation.split_first()?;
    Some((before, negation, after))
}

fn replay_layers(layers: &[Layer], base: Stem) -> Stem {
    layers.iter().fold(base, |inner, layer| Stem::layered_regular(&inner, layer.clone()))
}

fn rebase_negated_stem(negated: &Stem, negation_stem: Stem) -> Option<Stem> {
    let (_, _, after_negation) = split_at_negation(negated)?;
    Some(replay_layers(after_negation, negation_stem))
}

struct FrontNegationStems {
    ji: Stem,
    prohibition: Stem,
}

fn rebase_after_front_ji_negation(
    negated: &Stem,
    stems: FrontNegationStems,
    front_took_voices: bool,
) -> Option<Stem> {
    let (voices, negation, after_negation) = split_at_negation(negated)?;
    let replacement = match negation.op {
        LayerOp::Negate(NegKind::Ji) => stems.ji,
        LayerOp::Negate(NegKind::Mal) => stems.prohibition,
        _ => return None,
    };
    (voices.is_empty() || front_took_voices).then(|| replay_layers(after_negation, replacement))
}

fn de_mo_existence_negation(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    match (facts.content_tokens, facts.de_mo_role.and_then(de_mo_negation_stem)) {
        ([only], Some(negation_stem))
            if only.is_exist_verb() && inflection.polarity == Polarity::Negative =>
        {
            (negation_stem, inflection.with_polarity(Polarity::Affirmative))
        }
        ([only], Some(negation_stem)) if only.is_exist_verb() => {
            let rebased = rebase_negated_stem(&stem, negation_stem);
            (rebased.unwrap_or(stem), inflection)
        }
        _ => (stem, inflection),
    }
}

fn te_mo_negation_past(
    facts: &PredicateFinish<'_>,
    stem: &Stem,
    inflection: Inflection,
) -> Inflection {
    let after_te_mo = facts.ctx.prev.previous_de_mo_clause == Some(DeMoClause::Te);
    let ji_negated = stem.outer_op() == Some(PredOp::Negate(NegKind::Ji));
    if after_te_mo && ji_negated && inflection.tense == Tense::NonPast {
        inflection.with_surface_tense(Tense::Past, true)
    } else {
        inflection
    }
}

fn settle_contrast_focus(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: &Inflection,
) -> Stem {
    if !facts.ctx.prev.previous_contrast_focus {
        return stem;
    }
    let negative = inflection.polarity == Polarity::Negative;
    let focus = negative.then(|| stem.focus.unwrap_or(StemFocus::Contrast));
    stem.with_focus(focus)
}

fn verb_ha_mo_negation(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    inflection: Inflection,
) -> (Stem, Inflection) {
    let ctx = facts.ctx;
    match (facts.content_tokens, ctx.prev.previous_verb_ha_mo) {
        ([only], Some(verb))
            if only.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") && inflection.polarity == Polarity::Negative =>
        {
            let kind = ctx.prev.ha_mo_suru_kind().unwrap_or(PredKind::Action);
            let stem = ji_negation_stem(facts, verb, kind);
            (stem, inflection.with_polarity(Polarity::Affirmative))
        }
        ([only], Some(verb))
            if only.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
                && inflection.polarity == Polarity::Affirmative
                && (inflection.ending == ir::WITHOUT_DOING
                    || inflection.ending == ir::WITHOUT_DOING_TOPIC
                    || (prohibition_as_imperative(inflection.ending).is_some()
                        && closes_on_naide(facts.function_tokens))) =>
        {
            let mut inflection = inflection;
            inflection.ending = if inflection.ending == ir::WITHOUT_DOING_TOPIC {
                ir::relation_focus(Rel::And, Particle::Topic)
            } else {
                ir::relation(Rel::And)
            };
            (ji_negation_stem(facts, verb, PredKind::Action), inflection)
        }
        ([only], Some(_))
            if only.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
                && inflection.polarity == Polarity::Affirmative
                && prohibition_as_imperative(inflection.ending).is_some() =>
        {
            let mut inflection = inflection;
            if let Some(imperative) = prohibition_as_imperative(inflection.ending) {
                inflection.replace_ending(imperative);
            }
            (ji_prohibition_stem(), inflection)
        }
        _ => (rebase_on_front_negation(facts, stem, inflection.polarity), inflection),
    }
}

const GIVE_STEM_END: &str = "주";
const HUMBLE_GIVE_STEM_END: &str = "드리";
const JI_NEGATION_STEM: &str = "않";
const JI_NEGATION_SHIRU: &str = "못하";
const JI_PROHIBITION_STEM: &str = "말";

fn ji_prohibition_stem() -> Stem {
    Stem::new(JI_PROHIBITION_STEM, PredKind::Action).marked(PredOp::Negate(NegKind::Mal))
}

fn prohibition_as_imperative(ending: FrameEnding) -> Option<FrameEnding> {
    match ending {
        FrameEnding::PROHIBITIVE => Some(FrameEnding::IMPERATIVE),
        FrameEnding::PROHIBITIVE_LITERARY => Some(FrameEnding::IMPERATIVE_LITERARY),
        _ => None,
    }
}

fn rebase_on_front_negation(
    facts: &PredicateFinish<'_>,
    stem: Stem,
    polarity: Polarity,
) -> Stem {
    let ctx = facts.ctx;
    let rebased = match (facts.content_tokens, ctx.prev.previous_verb_ha_mo) {
        ([only], Some(verb))
            if only.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") && polarity == Polarity::Affirmative =>
        {
            let kind = ctx.prev.ha_mo_suru_kind().unwrap_or(PredKind::Action);
            let negation_stem = ji_negation_stem(facts, verb, kind);
            rebase_after_front_ji_negation(
                &stem,
                FrontNegationStems { ji: negation_stem, prohibition: ji_prohibition_stem() },
                ctx.prev.negated_suru_bunsetsu(),
            )
        }
        _ => None,
    };
    rebased.unwrap_or(stem)
}
