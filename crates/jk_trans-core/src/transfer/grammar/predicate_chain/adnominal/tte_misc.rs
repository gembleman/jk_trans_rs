use crate::token::{pos, CopulaForm};
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark;
use super::*;

#[derive(Clone, Copy)]
struct TteProbe<'a> {
    next_is_final: bool,
    rest: &'a [Token],
    first: &'a Token,
    mood_from_form: Option<QuoteMood>,
    qmood: QuoteMood,
}

impl TteProbe<'_> {
    fn first_is_tte(&self) -> bool {
        self.first.is_surface(pos::ADVERBIAL_PARTICLE, "って")
    }

    fn mood_allows_topic(&self) -> bool {
        matches!(self.mood_from_form, None | Some(QuoteMood::Propositive))
    }
}

tail_stage!(pub fn adnominal_tail_tte_misc(input, state, rest) {
    let Some(first) = rest.first() else { return TailStep::Pass };
    if !prev_is_quote_form(state, input) {
        return TailStep::Pass;
    }
    let mood_from_form = state.nucleus_quote_mood(input, false);
    let qmood = mood_from_form.unwrap_or(QuoteMood::Declarative);
    let next_is_final = input.ctx.next.is_final();
    let probe = TteProbe { next_is_final, rest, first, mood_from_form, qmood };
    if is_tte_or_tsuu(first) || is_tsuu_rentai(first) {
        return tte_suffix_tail(&probe);
    }
    toka_tail(&probe)
});

pub fn copula_tte_ending(rest: &[Token], next_is_final: bool) -> Option<FrameEnding> {
    let first = rest.first()?;
    let qmood = QuoteMood::Declarative;
    let probe = TteProbe { next_is_final, rest, first, mood_from_form: None, qmood };
    match tte_suffix_tail(&probe) {
        TailStep::Claim(tail) if tail.consumed == rest.len() => Some(tail.ending),
        _ => None,
    }
}

fn quote(count: usize, ending: FrameEnding) -> TailStep {
    TailStep::claim(count, ending)
}

fn is_degree_particle(t: &Token) -> bool {
    t.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_exact_lemma(t, SemClass::DegreeLemma)
}

fn is_dake_de(dake: &Token, de: &Token) -> bool {
    dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") && de.is_de_copula_or_case()
}

fn tte_suffix_tail(probe: &TteProbe) -> TailStep {
    let tail = &probe.rest[1..];
    match tail {
        [a] => tte_after_one(probe, a),
        [a, b] => tte_after_two(probe, a, b),
        [a, b, c] => tte_after_three(probe, a, b, c),
        _ => TailStep::Pass,
    }
}

fn tte_after_one(probe: &TteProbe, token: &Token) -> TailStep {
    let qmood = probe.qmood;
    let first_tte = probe.first_is_tte();
    if is_degree_particle(token) {
        return quote(2, ir::quote_tte_go(qmood, " 할 정도"));
    }
    if probe.mood_allows_topic() && first_tte && token.is_lemma(pos::BINDING_PARTICLE, "は") {
        if probe.mood_from_form.is_some() {
            return quote(2, ir::quote_tte_go(qmood, "는"));
        }
        return quote(2, ir::quote_focus(Particle::Topic));
    }
    if probe.mood_allows_topic()
        && first_tte
        && token.is_surface(pos::BINDING_PARTICLE, "も")
        && probe.mood_from_form.is_some()
    {
        return quote(2, ir::quote_tte_go(qmood, "도"));
    }
    if probe.mood_from_form.is_none() && first_tte && token.is_surface(pos::BINDING_PARTICLE, "も") {
        return quote(2, ir::quote_focus(Particle::Also));
    }
    if probe.next_is_final && token.is_surface(pos::FINAL_PARTICLE, "か") {
        return quote(2, ir::quote_tte_suffix(qmood, " 거야"));
    }
    if qmood == QuoteMood::Imperative
        && probe.first_is_tte()
        && token.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
    {
        return quote(2, ir::quote_focus_of(qmood, Particle::Only));
    }
    if probe.next_is_final
        && is_tsuu_rentai(probe.first)
        && token.is(pos::NOMINALIZING_PARTICLE)
        && token.surface.as_ref() == "の"
    {
        return quote(2, ir::quote_tte_suffix(qmood, " 거야"));
    }
    TailStep::Pass
}

fn tte_after_two(probe: &TteProbe, a: &Token, b: &Token) -> TailStep {
    let qmood = probe.qmood;
    if is_dake_de(a, b) {
        return quote(3, ir::quote_tte_suffix(qmood, " 것만으로"));
    }
    if is_degree_particle(a) && b.is_surface(pos::CASE_PARTICLE, "に") {
        return quote(3, ir::quote_tte_go(qmood, " 할 정도로"));
    }
    if probe.next_is_final
        && ((a.is_surface(pos::FINAL_PARTICLE, "か") && b.is_surface(pos::FINAL_PARTICLE, "よ"))
            || (is_tsuu_rentai(probe.first) && is_nominalized_quote_tail(a, b)))
    {
        return quote(3, ir::quote_tte_suffix(qmood, " 거냐"));
    }
    if probe.next_is_final && is_tsuu_rentai(probe.first) && is_nominalized_quote_assertion(a, b) {
        return quote(3, ir::quote_tte_suffix(qmood, " 거야"));
    }
    TailStep::Pass
}

fn is_nominalized_quote_assertion(no: &Token, particle: &Token) -> bool {
    no.is_lemma(pos::NOMINALIZING_PARTICLE, "の") && particle.is_lemma(pos::FINAL_PARTICLE, "よ")
}

fn is_nominalized_quote_tail(no: &Token, particle: &Token) -> bool {
    no.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
        && particle.is_final_particle_of(SemClass::KaSaLemma)
}

fn tte_after_three(probe: &TteProbe, a: &Token, b: &Token, c: &Token) -> TailStep {
    let qmood = probe.qmood;
    if is_dake_de(a, b) && c.is_surface(pos::BINDING_PARTICLE, "も") {
        return quote(4, ir::quote_tte_suffix(qmood, " 것만으로도"));
    }
    if probe.next_is_final
        && is_tsuu_rentai(probe.first)
        && a.is_lemma(pos::NOMINALIZING_PARTICLE, "の")
        && b.is_surface(pos::FINAL_PARTICLE, "か")
    {
        if c.is_surface(pos::FINAL_PARTICLE, "い") || c.is_surface(pos::FINAL_PARTICLE, "よ") {
            return quote(4, ir::quote_tte_suffix(qmood, " 거냐"));
        }
        if c.is_surface(pos::FINAL_PARTICLE, "な") {
            return quote(4, ir::quote_tte_suffix(qmood, " 걸까"));
        }
    }
    TailStep::Pass
}

fn toka_tail(probe: &TteProbe) -> TailStep {
    let rest = probe.rest;
    let after_toka = match rest {
        [only, tail @ ..] if only.is_lemma(pos::ADVERBIAL_PARTICLE, "とか") => tail,
        [to, ka, tail @ ..]
            if to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か") =>
        {
            tail
        }
        _ => return TailStep::Pass,
    };
    let head_len = rest.len() - after_toka.len();
    let toka = |count: usize, suffix: &'static str| quote(head_len + count, ir::toka_suffix(suffix));
    match after_toka {
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => toka(1, " 하는 건"),
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => toka(1, " 하는 것도"),
        [ne] if probe.next_is_final
            && ne.is_plain_final_particle(SemClass::FinalNaYoNeLemma) =>
        {
            toka(1, " 말이야")
        }
        [no] if no.is_surface(pos::CASE_PARTICLE, "の") => toka(1, " 하는"),
        [ga] if ga.is_surface(pos::CASE_PARTICLE, "が") => toka(1, " 하는 게"),
        [wo] if wo.is_surface(pos::CASE_PARTICLE, "を") => toka(1, " 하는 걸"),
        [de, ha] if de.is_de_copula_or_case() && ha.is_lemma(pos::BINDING_PARTICLE, "は") => toka(2, " 하는 건"),
        [de, mo] if de.is_de_copula_or_case() && mo.is_surface(pos::BINDING_PARTICLE, "も") => toka(2, " 해도"),
        [ka] if probe.next_is_final && is_ka_final_lemma_without_wave_mark(ka) => {
            quote(head_len + 1, ir::quote_toka_of(probe.qmood))
        }
        [ka, na]
            if probe.next_is_final
                && ka.is_surface(pos::FINAL_PARTICLE, "か")
                && na.is_surface(pos::FINAL_PARTICLE, "な") =>
        {
            toka(2, "일까")
        }
        [desho, ka]
            if probe.next_is_final
                && desho.is_desu_aux()
                && desho.surface.as_ref() == "でしょう"
                && ka.is_surface(pos::FINAL_PARTICLE, "か") =>
        {
            toka(2, "일까요")
        }
        [da, tara]
            if da.is_copula(CopulaForm::PlainPast)
                && tara.is_lemma(pos::AUX_VERB, "たら")
                && tara.surface.as_ref() == "たら" =>
        {
            toka(2, " 하면")
        }
        _ => TailStep::Pass,
    }
}
