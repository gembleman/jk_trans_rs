use super::*;
use super::step::Step;
use super::te_auxiliary::TeAuxRead;

const RECEIVE_MUST_TAIL: &str = " 줘야겠";
const RECEIVE_MUST_HONORIFIC_TAIL: &str = " 주셔야겠";
const RULE_RECEIVE_DIRECTIVE: &str = "chain.benefactive_directive";
const RULE_DEMAND_CONTINUES: &str = "chain.benefactive_demand";
const HONORIFIC_BENEFACTIVE_TAIL: &str = "주시";

struct ListenerSite {
    invite: bool,
    soft_wonder: bool,
    wh_wonder: bool,
    sokuon_wonder: bool,
    elongated: bool,
}

impl ListenerSite {
    fn of(read: &TeAuxRead, wonder: bool) -> Self {
        let after_aux = read.after_aux;
        Self {
            invite: !wonder
                && !closes_with_masculine_particle(read)
                && matches!(
                    after_aux,
                    [t, ..]
                        if t.is(pos::FINAL_PARTICLE)
                            && semantic_class::has_sym(t.surface.sym(), SemClass::TeDemandParticleSurface)
                ),
            soft_wonder: matches!(after_aux, [ka, ..] if ka.is_surface(pos::FINAL_PARTICLE, "かしら"))
                || matches!(after_aux, [_, na, ..] if na.is_surface(pos::FINAL_PARTICLE, "な")),
            wh_wonder: read.input.ctx.next.sentence.wh_definite_before,
            sokuon_wonder: wonder && read.last_consumed.surface.ends_with('っ'),
            elongated: after_aux.is_empty()
                && read.input.next_first().is_some_and(|t| {
                    t.is(pos::SUPPLEMENTARY_SYMBOL)
                        && semantic_class::has_sym(t.surface.sym(), SemClass::SokuonChouonSurface)
                }),
        }
    }
}

fn closes_with_masculine_particle(read: &TeAuxRead) -> bool {
    let masculine = |t: &Token| {
        t.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::TeDemandMasculineSurface)
    };
    read.is_morau_volitional() && matches!(read.after_aux, [t] if masculine(t))
}

fn closes_with_zo(read: &TeAuxRead) -> bool {
    let run_before = mood_token_before(read.input.tokens, read.state.cursor + read.consumed);
    let shade = crate::transfer::grammar::final_particle_shade(run_before, read.after_aux);
    read.is_morau_volitional() && shade == Some(FinalShade::KeepPlain)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Giver {
    Hearer,
    ThirdParty,
    Unknown,
}

impl Giver {
    fn takes_listener_form(self) -> bool {
        self != Self::ThirdParty
    }
}

fn giver_of(read: &TeAuxRead) -> Giver {
    let scope = &read.input.ctx.scope;
    if scope.third_person_ni_person_before {
        Giver::ThirdParty
    } else if scope.second_person_ni_before {
        Giver::Hearer
    } else {
        Giver::Unknown
    }
}

fn benefactive_base(stem: &Stem) -> Option<String> {
    match stem.aux() {
        Some(AuxLayer::Benefactive { base_end }) => Some(stem.text[..base_end].to_string()),
        _ if stem.outer_is_benefactive_honorific() => stem
            .text
            .strip_suffix(HONORIFIC_BENEFACTIVE_TAIL)
            .map(|base| base.trim_end().to_string()),
        _ => None,
    }
}

fn demand_base(read: &TeAuxRead) -> Option<String> {
    let aux_source = if read.is_cha_volitional() {
        &read.state.stem
    } else if read.is_morau_volitional() {
        read.new_stem
    } else {
        return None;
    };
    benefactive_base(aux_source)
}

fn must_receive_layer(honorific: bool) -> Layer {
    let tail = if honorific { RECEIVE_MUST_HONORIFIC_TAIL } else { RECEIVE_MUST_TAIL };
    Layer::new(LayerOp::DemandedGiving, Join::Text, tail, PredKind::Descriptive)
}

fn is_statement_particle(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE)
        && !token.is_surface(pos::FINAL_PARTICLE, "の")
        && !semantic_class::has_exact_lemma(token, SemClass::KaKashiraLemma)
        && !token.has_wave_dash()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectiveClose {
    Chain,
    Assertion,
}

#[derive(Clone, Copy)]
struct DirectiveTail {
    polite: bool,
    close: DirectiveClose,
    announced: bool,
}

fn directive_tail(read: &TeAuxRead) -> Option<DirectiveTail> {
    let (polite, rest) = match read.after_aux {
        [masu, rest @ ..] if masu.is_masu() && masu.form.is_plain(JaForm::Terminal) => (true, rest),
        rest => (false, rest),
    };
    let form = &read.last_consumed.form;
    let verb_fits = if polite {
        form.is_plain(JaForm::Continuative)
    } else {
        form.is_plain(JaForm::Terminal) || form.is_plain(JaForm::Adnominal)
    };
    if !verb_fits {
        return None;
    }
    let (close, announced) = match rest {
        [kara, particles @ ..]
            if kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && particles.iter().all(is_statement_particle) =>
        {
            (announced_close(read, particles.is_empty())?, true)
        }
        particles if particles.iter().all(is_statement_particle) => (DirectiveClose::Chain, false),
        _ => return None,
    };
    Some(DirectiveTail { polite, close, announced })
}

fn announced_close(read: &TeAuxRead, bare: bool) -> Option<DirectiveClose> {
    let next = &read.input.ctx.next;
    if !bare || next.is_final() {
        return Some(DirectiveClose::Assertion);
    }
    let reassures = next
        .next_next_content_first_token
        .is_some_and(|token| token.has_permission_or_wide_lemma());
    (!reassures).then_some(DirectiveClose::Chain)
}

fn directs_hearer(read: &TeAuxRead, announced: bool) -> bool {
    let ctx = &read.input.ctx;
    let next = &ctx.next;
    let question_follows =
        next.is_question_punct() || next.punct.punct_run_has_question || next.sentence_asks();
    let quote_continues =
        next.is_closing_bracket_only() && next.next_next_kind == Some(BunsetsuKind::Nominal);
    (read.op == "Benefactive" || (announced && read.op == "BenefactiveHonorific"))
        && read.last_consumed.is_receive_benefactive_aux()
        && read.last_consumed.conjugation_type.is(ctype::GODAN)
        && !causative_form_before(read.input, read.state)
        && read.state.tense.source() == Tense::NonPast
        && read.state.polarity == Polarity::Affirmative
        && next.is_final_or_symbol()
        && !question_follows
        && !quote_continues
        && !next.quote_after_comma_or_bracket()
        && !next.sentence.habitual_before
        && !ctx.before.beneficiary_subject()
        && giver_of(read).takes_listener_form()
}

fn receive_directive(read: &TeAuxRead) -> Option<Step> {
    let tail = directive_tail(read)?;
    if !directs_hearer(read, tail.announced) {
        return None;
    }
    let base = benefactive_base(read.new_stem)?;
    let honorific = tail.polite || read.op == "BenefactiveHonorific";
    let stem = Stem::layered_text_regular_over(
        read.new_stem,
        &base,
        PredKind::Action,
        must_receive_layer(honorific),
    );
    if tail.close == DirectiveClose::Assertion {
        let inflection = read
            .state
            .inflection(FrameEnding::DECLARATIVE, RULE_RECEIVE_DIRECTIVE)
            .with_polarity(Polarity::Affirmative)
            .with_polite(tail.polite);
        return Some(Step::done_with(stem, inflection, read.note_to_end("BenefactiveDirective")));
    }
    let consumed = read.input.tokens.len() - read.state.cursor - read.after_aux.len();
    let edits = vec![
        Edit::Stem(stem),
        Edit::Other(RULE_RECEIVE_DIRECTIVE),
        Edit::SourceBenefactive,
    ];
    Transition::new(read.state, read.input, consumed, edits, read.op)
        .map(|transition| Step::Return(Proposal::Apply(transition)))
}

fn thinks_follow(read: &TeAuxRead) -> bool {
    let input = read.input;
    let thinks = |token: Option<&Token>| {
        token.is_some_and(|t| {
            t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::IntentionFollow)
        })
    };
    let next_thinks = |skip: NextVerbSkip| thinks(input.ctx.next.next_verb_token(skip));
    let to_then_think = matches!(
        read.after_aux,
        [to, rest @ ..]
            if (to.is_surface(pos::CASE_PARTICLE, "と")
                || semantic_class::has_sym(to.surface.sym(), SemClass::TteNanteSurface))
                && rest.iter().all(|t| semantic_class::has_sym(t.surface.sym(), SemClass::BindingWaMoSurface))
    ) && next_thinks(NextVerbSkip::COMMA);
    let elongation_then_think = read.after_aux.is_empty()
        && input.ctx.next.next_verb_token(NextVerbSkip::NONE).is_none()
        && next_thinks(NextVerbSkip::ELONGATION);
    to_then_think || elongation_then_think
}

fn demand_wonder(after_aux: &[Token]) -> bool {
    match after_aux {
        [ka, rest @ ..] => {
            (ka.is_surface(pos::FINAL_PARTICLE, "か") || ka.is_surface(pos::FINAL_PARTICLE, "かしら"))
                && rest.iter().all(|t| {
                    t.is(pos::FINAL_PARTICLE)
                        && semantic_class::has_sym(t.surface.sym(), SemClass::TeDemandFinalSurface)
                })
        }
        [] => false,
    }
}

fn demand_note(read: &TeAuxRead) -> Note {
    Note::new(read.state.cursor, read.input.tokens.len(), "BenefactiveDemandVolitional")
}

fn stem_is_honorific_form(stem: &Stem) -> bool {
    stem.ends_with_honorific_si()
        || (stem.has_no_ops()
            && stem.source.as_ref().is_some_and(|source| {
                semantic_class::has(source.lemma.as_ref(), SemClass::HonorificLexemeVerb)
            }))
}

fn kudasai_given(stem: &Stem) -> Stem {
    Stem::layered(stem, benefactive_layer(benefactive::named::GIVE_TE)).inherit_source(stem)
}

fn kudasai_given_absorbed(stem: &Stem) -> bool {
    matches!(stem.aux(), Some(AuxLayer::Benefactive { .. }))
        || stem.text == "주"
        || stem.outer_is_preparative()
}

fn is_own_act_word(word: &str) -> bool {
    semantic_class::has(word, SemClass::ListenerOwnActVerb)
}

fn asks_listener_own_act(stem: &Stem, input: &ChainInput<'_>) -> bool {
    if stem.outer_layer().is_some_and(|layer| layer.op == LayerOp::TeAux(TeAuxKind::Try)) {
        return true;
    }
    if !stem.has_no_ops() {
        return false;
    }
    let source = stem.source.as_ref().map(|source| source.lemma.as_ref());
    let Some(verb) = source.or_else(|| input.content.last().map(|token| token.lemma.as_ref()))
    else {
        return false;
    };
    is_own_act_word(verb)
        || matches!(input.content, [.., noun, _] if input.content_ends_in_suru && is_own_act_word(noun.lemma.as_ref()))
        || input.prev_last().is_some_and(|object| is_own_act_word(&format!("{}を{verb}", object.lemma)))
}

fn received_from_other(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    let received = input.tokens[..state.cursor].last()?;
    if !received.is_receive_benefactive_aux() {
        return None;
    }
    let base = benefactive_base(&state.stem)?;
    Some(Stem::layered_text_over(
        &state.stem,
        &base,
        PredKind::Action,
        benefactive_layer(benefactive::named::REQUEST_TE_MORAU_DEMAND),
    ))
}

pub fn kudasai_finish(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let stem = &state.stem;
    let given = if let Some(demand) = received_from_other(state, input) {
        demand.marked(PredOp::Honorific)
    } else if kudasai_given_absorbed(stem) {
        stem.clone()
    } else if stem_is_honorific_form(stem) || asks_listener_own_act(stem, input) {
        stem.clone().marked(PredOp::Honorific)
    } else {
        kudasai_given(stem)
    };
    Proposal::Done(
        given,
        state.inflection(FrameEnding::IMPERATIVE, "chain.kudasai").with_polite(true),
        vec![Note::new(state.cursor, input.tokens.len(), "Kudasai")],
    )
}

pub fn benefactive_demand(read: &TeAuxRead) -> Step {
    let (state, input) = (read.state, read.input);
    if state.polite {
        return Step::Pass;
    }
    if let Some(directive) = receive_directive(read) {
        return directive;
    }
    if is_morau_polite_volitional(read) {
        return polite_volitional_demand(read);
    }
    let Some(base) = demand_base(read) else {
        return Step::Pass;
    };
    let demand = Stem::layered_text_over(
        read.new_stem,
        &base,
        PredKind::Action,
        benefactive_layer(benefactive::named::REQUEST_TE_MORAU_DEMAND),
    );
    if read.is_morau_volitional() && thinks_follow(read) {
        return Step::done_with(
            demand,
            state
                .inflection(ir::relation(Rel::Intention), "chain.benefactive_intention")
                .with_polarity(Polarity::Affirmative),
            read.note_to_end("BenefactiveIntention"),
        );
    }
    let wonder = demand_wonder(read.after_aux);
    let tto_tail = matches!(read.after_aux, [tto] if tto.is_surface(pos::CASE_PARTICLE, "っと"))
        && input.closes_comma_or_bracket();
    let closes_final = (read.ends_here || read.tail_particles) && input.ctx.next.is_final();
    let closes_masculine = closes_with_masculine_particle(read) && input.ctx.next.is_final();
    if wonder || closes_final || tto_tail || closes_masculine {
        return close_demand(read, &base, demand, wonder);
    }
    if read.is_morau_volitional() && !read.causative_before() && !read.after_aux.is_empty() {
        return demand_continues(read, demand);
    }
    Step::Pass
}

fn demand_continues(read: &TeAuxRead, demand: Stem) -> Step {
    let edits = vec![
        Edit::Stem(demand),
        Edit::Other(RULE_DEMAND_CONTINUES),
        Edit::SourceBenefactive,
    ];
    Step::Return(Proposal::apply(read.state, read.input, read.consumed, edits, read.op))
}

fn is_morau_polite_volitional(read: &TeAuxRead) -> bool {
    read.is_receive_benefactive()
        && read.last_consumed.form.is(JaForm::Continuative)
        && matches!(read.after_aux, [masu, ..] if masu.is_masu() && masu.form.is(JaForm::Volitional))
}

fn polite_volitional_demand(read: &TeAuxRead) -> Step {
    let base = benefactive_base(read.new_stem).filter(|_| !read.causative_before());
    let Some(base) = base else {
        return Step::Pass;
    };
    let next = &read.input.ctx.next;
    let asks = next.is_question_punct()
        || matches!(read.after_aux, [_, ka, ..] if ka.is_surface(pos::FINAL_PARTICLE, "か"));
    let asks_hearer_politely =
        asks && read.op == "BenefactiveHonorific" && giver_of(read).takes_listener_form();
    if asks_hearer_politely {
        return Step::Pass;
    }
    let closes_here = read.after_aux.len() == 1 && next.is_final() && !next.is_question_punct();
    if closes_here && giver_of(read).takes_listener_form() {
        let stem = Stem::layered_text_regular_over(
            read.new_stem,
            &base,
            PredKind::Action,
            must_receive_layer(true),
        );
        let inflection = read
            .state
            .inflection(FrameEnding::DECLARATIVE, "chain.benefactive_listener_must")
            .with_polarity(Polarity::Affirmative)
            .with_polite(true);
        return Step::done_with(stem, inflection, read.note_to_end("BenefactiveListenerDemand"));
    }
    let demand = Stem::layered_text_over(
        read.new_stem,
        &base,
        PredKind::Action,
        benefactive_layer(benefactive::named::REQUEST_TE_MORAU_DEMAND),
    );
    demand_continues(read, demand)
}

fn close_demand(read: &TeAuxRead, base: &str, demand: Stem, wonder: bool) -> Step {
    let state = read.state;
    let question = read.input.ctx.next.is_question_punct();
    let plain_zo = closes_with_zo(read) && !wonder && !question;
    let masculine = closes_with_masculine_particle(read) && !plain_zo;
    let site = ListenerSite::of(read, wonder);
    let declarative = if plain_zo {
        FrameEnding::DECLARATIVE.with_final_shade(FinalShade::KeepPlain)
    } else {
        FrameEnding::DECLARATIVE
    };
    if let Some((stem, rule_id)) = listener_demand(read, base, &site, giver_of(read), question) {
        return Step::done_with(
            stem,
            state
                .inflection(declarative, rule_id)
                .with_polarity(Polarity::Affirmative)
                .with_role(crate::transfer::inflection::InflectionRole::DemandClosesQuestion),
            vec![
                demand_note(read),
                Note::new(state.cursor, read.input.tokens.len(), "BenefactiveListenerDemand"),
            ],
        );
    }
    if masculine {
        return Step::Pass;
    }
    let wonder_mood = wonder || (site.wh_wonder && read.is_morau_volitional());
    let mood = if wonder_mood {
        FrameEnding::WONDER
    } else if question || read.is_cha_volitional() || site.invite || site.elongated {
        FrameEnding::PROPOSITIVE
    } else if plain_zo {
        declarative
    } else {
        FrameEnding::RESOLVE
    };
    let role = if wonder_mood {
        crate::transfer::inflection::InflectionRole::DemandWonderAbsorbsQuestion
    } else {
        crate::transfer::inflection::InflectionRole::Plain
    };
    Step::done_with(
        demand,
        state
            .inflection(mood, "chain.benefactive_demand")
            .with_polarity(Polarity::Affirmative)
            .with_role(role),
        vec![demand_note(read)],
    )
}

fn listener_demand(
    read: &TeAuxRead,
    base: &str,
    site: &ListenerSite,
    giver: Giver,
    question: bool,
) -> Option<(Stem, &'static str)> {
    if giver.takes_listener_form()
        && read.is_morau_volitional()
        && !read.causative_before()
        && !site.invite
        && !site.soft_wonder
        && !site.wh_wonder
        && !site.sokuon_wonder
        && !site.elongated
        && !question
    {
        return Some((
            Stem::layered_text_regular_over(
                read.new_stem,
                base,
                PredKind::Action,
                must_receive_layer(read.op == "BenefactiveHonorific"),
            ),
            "chain.benefactive_listener_must",
        ));
    }
    None
}
