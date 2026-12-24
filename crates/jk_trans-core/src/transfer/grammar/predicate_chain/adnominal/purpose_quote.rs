use crate::token::{pos, CopulaForm};
use super::*;

type AboutStage = fn(&ChainInput<'_>, &[Token]) -> TailStep;

static PURPOSE_QUOTE_STAGES: [(&str, Stage); 7] = [
    ("purpose_ni", purpose_ni),
    ("no_ni", no_ni),
    ("about", about_quantity),
    ("nante_te", nante_te),
    ("nante", nante),
    ("quote_demo", quote_demo),
    ("quote_dake", quote_dake),
];

static ABOUT_STAGES: [(&str, AboutStage); 12] = [
    ("bare", about_bare),
    ("no", about_no),
    ("ni", |_, tail| {
        about_single(tail, |ni| ni.is_surface(pos::CASE_PARTICLE, "に"), ir::ABOUT_TO)
    }),
    ("ni_topic", about_ni_topic),
    ("topic", |_, tail| {
        about_single(tail, |ha| ha.is_lemma(pos::BINDING_PARTICLE, "は"), ir::ABOUT_TOPIC)
    }),
    ("subject", |_, tail| {
        about_single(tail, |ga| ga.is_surface(pos::CASE_PARTICLE, "が"), ir::ABOUT_SUBJECT)
    }),
    ("also", |_, tail| {
        about_single(tail, |mo| mo.is_surface(pos::BINDING_PARTICLE, "も"), ir::ABOUT_ALSO)
    }),
    ("baeya", about_baeya),
    ("concessive", about_concessive),
    ("final", about_final),
    ("question", about_question),
    ("finals_only", about_finals_only),
];

tail_stage!(pub fn adnominal_tail_purpose_quote(input, state, rest) {
    run_stages(&PURPOSE_QUOTE_STAGES, input, state, rest)
});

fn is_verb_terminal_before(input: &ChainInput<'_>, state: &ChainState) -> bool {
    last_token_before(input, state.cursor).is_some_and(|prev| {
        prev.is(pos::VERB) && prev.form.function.ends_clause()
    })
}

fn ni_suffix(
    input: &ChainInput<'_>,
    state: &ChainState,
    particle: Option<&Token>,
) -> Option<&'static str> {
    let next_is_itaru = input.next_first().is_some_and(|token| token.lemma.as_ref() == "至る");
    match particle {
        None => Some(""),
        Some(t)
            if t.is_lemma(pos::BINDING_PARTICLE, "は")
                && (next_is_itaru || state.stem.kind != PredKind::Action) =>
        {
            Some("는")
        }
        Some(t) if t.is_surface(pos::BINDING_PARTICLE, "も") => Some("도"),
        Some(_) => None,
    }
}

fn next_is_chigai(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|token| {
        token.has_kakawaru_lemma()
            || semantic_class::has_sym(token.lemma.sym(), SemClass::PcNextIsChigai)
    })
}

fn purpose_ni(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if is_verb_terminal_before(input, state)
        && state.tense.source() != Tense::Past
        && !next_is_chigai(input)
        && let [ni, tail @ ..] = rest
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && tail.len() <= 1
        && let Some(suffix) = ni_suffix(input, state, tail.first())
        && (!tail.is_empty() || matches!(input.ctx.next.kind(), Some(BunsetsuKind::Predicate)))
    {
        return TailStep::claim(rest.len(), ir::purpose_ni(suffix));
    }
    TailStep::Pass
}

fn no_ni(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if is_verb_terminal_before(input, state)
        && let [no, ni, particle] = rest
        && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && let Some(suffix) = ni_suffix(input, state, Some(particle))
            .or_else(|| particle.is_lemma(pos::BINDING_PARTICLE, "は").then_some("는"))
            .filter(|s| !s.is_empty())
    {
        return TailStep::claim(3, ir::no_ni(suffix));
    }
    TailStep::Pass
}

fn about_quantity(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    let [first, tail @ ..] = rest else { return TailStep::Pass };
    if !first.is_lemma(pos::ADVERBIAL_PARTICLE, "くらい") {
        return TailStep::Pass;
    }
    for (_, stage) in &ABOUT_STAGES {
        let step = stage(input, tail);
        if !matches!(step, TailStep::Pass) {
            return step;
        }
    }
    TailStep::Pass
}

fn about(tail: &[Token], ending: FrameEnding, polite: bool) -> TailStep {
    TailStep::claim_polite(1 + tail.len(), ending, polite)
}

fn about_single(tail: &[Token], hits: impl Fn(&Token) -> bool, ending: FrameEnding) -> TailStep {
    match tail {
        [token] if hits(token) => about(tail, ending, false),
        _ => TailStep::Pass,
    }
}

fn about_bare(_input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if tail.is_empty() {
        return about(tail, ir::ABOUT_TO, false);
    }
    TailStep::Pass
}

fn about_no(input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if let [no] = tail
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && (input.ctx.next.head_is_nominal
            || (input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
                && input.ctx.next.content_first_token.is_some_and(|token| {
                    token.is(pos::VERB) && token.form.is_plain(JaForm::Continuative)
                })))
    {
        return about(tail, ir::ABOUT_OF, false);
    }
    TailStep::Pass
}

fn about_ni_topic(_input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if let [ni, ha] = tail
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && ha.is_lemma(pos::BINDING_PARTICLE, "は")
    {
        return about(tail, ir::ABOUT_TO_TOPIC, false);
    }
    TailStep::Pass
}

fn about_baeya(_input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if let [da] = tail
        && da.is_da_aux()
        && da.surface.as_ref() == "なら"
    {
        return about(tail, ir::ABOUT_BAEYA, false);
    }
    TailStep::Pass
}

fn about_concessive(_input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if let [da, rest_tail @ ..] = tail
        && da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && let Some((background, head_len)) = conj_tail_head(rest_tail)
        && ir::is_relation(background, Rel::Background)
        && (rest_tail.len() == head_len || trailing_final_particles_only(&rest_tail[head_len..]))
    {
        return about(tail, ir::ABOUT_CONCESSIVE, da.has_desu_lemma());
    }
    TailStep::Pass
}

fn about_final(_input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if let [da, rest_tail @ ..] = tail
        && da.is_da_or_desu_aux()
        && semantic_class::has_sym(da.surface.sym(), SemClass::DaDesuNaSurface)
        && (rest_tail.is_empty() && da.surface.as_ref() != "な"
            || (rest_tail.len() <= 2
                && !rest_tail.is_empty()
                && rest_tail.iter().all(|t| t.is_plain_final_particle(SemClass::FinalParticleWideLemma))))
    {
        let bare_da = rest_tail.is_empty() && da.lemma.as_ref() == "だ";
        let ending = if bare_da { ir::ABOUT_HODO_FINAL } else { ir::ABOUT_FINAL };
        return about(tail, ending, da.has_desu_lemma());
    }
    TailStep::Pass
}

fn about_question(input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if input.closes_or_terminal_punct()
        && let Some((mood, used)) =
            final_particle_mood(None, tail, MoodSite::Predicate { after_verb_terminal: false })
        && used == tail.len()
        && (mood == FrameEnding::QUESTION || mood == FrameEnding::WONDER)
    {
        let ending = if mood == FrameEnding::WONDER { ir::ABOUT_WONDER } else { ir::ABOUT_QUESTION };
        return TailStep::claim(1 + used, ending);
    }
    TailStep::Pass
}

fn about_finals_only(input: &ChainInput<'_>, tail: &[Token]) -> TailStep {
    if tail.len() <= 2
        && trailing_final_particles_only(tail)
        && input.closes_or_terminal_punct()
    {
        return TailStep::claim(1 + tail.len(), ir::ABOUT_FINAL);
    }
    TailStep::Pass
}

fn nante_len(rest: &[Token]) -> Option<usize> {
    match rest {
        [only] if only.is_nante_particle() => Some(1),
        [da, nante]
            if da.is_copula(CopulaForm::Plain)
                && nante.is_nante_particle() =>
        {
            Some(2)
        }
        [da, tail @ ..]
            if da.is_copula(CopulaForm::Plain)
                && tail.len() >= 2
                && nante_tail_kind(tail).is_some() =>
        {
            Some(1 + tail.len())
        }
        [nante, tail @ ..]
            if nante.is_nante_particle() && nante_tail_kind(rest).is_some() =>
        {
            Some(1 + tail.len())
        }
        _ => None,
    }
}

fn nante_te(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    if let [te, nante] = rest
        && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
        && nante.is_nante_particle()
        && !input.ctx.next.nante_clause_quote()
    {
        return TailStep::claim(2, FrameEnding::NANTE_TE);
    }
    TailStep::Pass
}

fn nante(input: &ChainInput<'_>, _state: &ChainState, rest: &[Token]) -> TailStep {
    let Some(consumed) = nante_len(rest) else { return TailStep::Pass };
    if input.ctx.next.quote.nante_quote_neg_thought() && nante_tail_kind(rest) != Some(ir::NANTE_TTE) {
        return TailStep::claim(consumed, ir::quote_focus(Particle::Topic));
    }
    if input.ctx.next.nante_clause_quote() {
        return TailStep::claim(consumed, ir::quotative(QuoteMood::Declarative));
    }
    let nante_rest = match rest {
        [da, tail @ ..] if da.is_da_aux() => tail,
        _ => rest,
    };
    let ending = nante_tail_kind(nante_rest).unwrap_or(FrameEnding::NANTE);
    TailStep::claim(consumed, ending)
}

fn quote_demo(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [to, de, mo] = rest
        && to.is_enumeration_to()
        && de.is_de_copula_or_case()
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        let ending = if input.ctx.next.is_final() {
            ir::QUOTE_DEMO_FINAL
        } else if input.ctx.next.quote.licenses_tte_quote() {
            ir::quotative(state.imperative_quote_mood(input))
        } else {
            ir::quote_focus_of(state.imperative_quote_mood(input), Particle::EvenRado)
        };
        return TailStep::claim(3, ending);
    }
    TailStep::Pass
}

fn quote_dake(input: &ChainInput<'_>, state: &ChainState, rest: &[Token]) -> TailStep {
    if let [to, dake] = rest
        && to.is_enumeration_to()
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
    {
        return TailStep::claim(2, ir::quote_focus_of(state.imperative_quote_mood(input), Particle::Only));
    }
    TailStep::Pass
}
