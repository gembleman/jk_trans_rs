use jk_trans_rules_ir::chain_ir::StageFn;
use crate::token::{CopulaForm, joined_surface, pos};
use crate::ja_form::{FormVariant, JaForm};
use super::*;
use crate::transfer::grammar::predicate_chain::head_janai::{is_musing_particle, negation_goes_on};

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuessTail {
    Any,
    NeedsConnective,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum UOnbinHost {
    Excluded,
    Included,
}

struct NominalTailProbe<'a, 'i> {
    state: &'a ChainState,
    input: &'a ChainInput<'i>,
    rest: &'a [Token],
    stem: Stem,
    nai_renyou_host: bool,
    negative_host: bool,
    plain_host: bool,
}

type HostArm = fn(&NominalTailProbe) -> Option<(usize, String)>;

static HOST_ARMS: [(&str, HostArm); 9] = [
    ("te_koso", host_te_koso),
    ("tari_to_ka", host_tari_to_ka),
    ("tari", host_tari),
    ("kara", host_kara),
    ("ba_koso", host_ba_koso),
    ("no_de_wa", host_no_de_wa),
    ("te_kara", host_te_kara),
    ("te_copula", host_te_copula),
    ("te_particle", host_te_particle),
];

impl<'a, 'i> NominalTailProbe<'a, 'i> {
    fn new(state: &'a ChainState, input: &'a ChainInput<'i>) -> NominalTailProbe<'a, 'i> {
        let nai_renyou_host = input.token_before_or_none(state.cursor).is_some_and(|prev| {
            prev.is_lemma(pos::AUX_VERB, "ない") && prev.form.is(JaForm::Continuative)
        });
        let negative_host = state.polarity == Polarity::Negative || nai_renyou_host;
        let plain_host = !negative_host
            && te_host_is_verbal(state, input, UOnbinHost::Excluded)
            && state
                .cursor
                .checked_sub(1)
                .and_then(|i| input.tokens.get(i))
                .or(input.content.last())
                .is_some_and(|prev| prev.form.is(JaForm::Continuative))
            && !(te_host_is_compound(input)
                && !input.content.last().is_some_and(|v| {
                    semantic_class::has_sym(v.lemma.sym(), SemClass::PcNew)
                }));
        NominalTailProbe {
            state,
            input,
            rest: &input.tokens[state.cursor..],
            stem: state.baked_stem(),
            nai_renyou_host,
            negative_host,
            plain_host,
        }
    }

    fn past(&self, stem: &Stem) -> Stem {
        self.state.tensed(stem)
    }

    fn previous_token(&self) -> Option<&'a Token> {
        self.state.cursor.checked_sub(1).and_then(|i| self.input.tokens.get(i)).or(self.input.content.last())
    }

    fn tari_potential(&self) -> bool {
        matches!(
            self.state.stem.outer_op(),
            Some(PredOp::Potential { .. } | PredOp::Lexical(crate::conjugate::LexAux::Potential))
        )
    }

    fn negative_or_plain_te_host(&self) -> bool {
        (self.negative_host && (self.nai_renyou_host || te_host_is_predicate(self.state, self.input)))
            || self.plain_host
    }

    fn host_done(&self, text: String, word: &'static str, rule_id: &'static str) -> Option<Proposal> {
        Some(Proposal::Done(
            Stem::regular(text, PredKind::Copula)
                .with_text_origin_of(&self.state.stem)
                .derived_from(&self.state.stem)
                .marked(PredOp::NominalCopulaHead),
            self.state.inflection(FrameEnding::attach(word), rule_id),
            vec![Note::new(self.state.cursor, self.input.tokens.len(), "ConnectiveNominalTail")],
        ))
    }

    fn layered_done(
        &self,
        join: Join,
        tail: &'static str,
        word: &'static str,
        rule_id: &'static str,
    ) -> Option<Proposal> {
        let layer = Layer::phrase(join, tail, self.state.stem.kind);
        Some(Proposal::Done(
            Stem::layered(&self.state.stem, layer).with_closed(),
            self.state.inflection(FrameEnding::attach(word), rule_id),
            vec![Note::new(self.state.cursor, self.input.tokens.len(), "ConnectiveNominalTail")],
        ))
    }

    fn copula_word(&self, copula: &Token, particle: &[Token], max_particles: usize) -> Option<&'static str> {
        if !copula.is(pos::AUX_VERB)
            || !semantic_class::has_sym(copula.surface.sym(), SemClass::DaDesuSurface)
            || particle.len() > max_particles
            || !particle.iter().all(|p| {
                p.is(pos::FINAL_PARTICLE)
                    && (self.negative_host
                        || crate::transfer::rewrite_table::CommonList::ToneParticleSurfaces.contains_exact(&p.surface))
            })
        {
            return None;
        }
        match (copula.surface.as_ref(), particle.first().map(|p| p.surface.as_ref())) {
            ("です", _) => Some("요"),
            ("だ", Some(next)) if semantic_class::has(next, SemClass::NaVariantSurface) => {
                Some(" 말이지")
            }
            _ => Some(" 말이야"),
        }
    }

    fn te_host_done(&self, suffix: &'static str, word: &'static str, rule_id: &'static str) -> Option<Proposal> {
        self.host_done(format!("{}{}", self.stem.a_form(), suffix), word, rule_id)
    }
}

fn ba_tail_word(input: &ChainInput<'_>, tail: &Token) -> Option<&'static str> {
    if tail.is(pos::PARTICLE) && tail.surface.as_ref() == "と" {
        return Some("하고");
    }
    if tail.is(pos::PARTICLE)
        && tail.surface.as_ref() == "の"
        && input.next_first().is_some_and(|t| {
            semantic_class::has_exact_lemma(t, SemClass::NtailHanashiLemma)
        })
    {
        return Some("그렇다는");
    }
    (tail.surface.as_ref() == "で"
        && (tail.is(pos::PARTICLE) || tail.is_da_aux())
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate))
    .then_some("")
}

fn try_ba_to_tail(p: &NominalTailProbe) -> Option<Proposal> {
    let [ba, tail] = p.rest else { return None };
    if !ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば") {
        return None;
    }
    let word = ba_tail_word(p.input, tail)?;
    Some(Proposal::done_note_to_end(
        p.state,
        p.input,
        ir::cond_condition(word),
        "chain.ba_to_tail",
        "BaToTail",
    ))
}

fn try_te_tail(p: &NominalTailProbe) -> Option<Proposal> {
    if !(p.negative_host || p.plain_host) {
        return None;
    }
    let [te, tail @ ..] = p.rest else { return None };
    if !te.is_te_de()
        || !(p.nai_renyou_host || p.plain_host || te_host_is_predicate(p.state, p.input))
        || !p.input.closes_comma_or_symbol()
    {
        return None;
    }
    let word = match tail {
        [ne]
            if p.negative_host
                && ne.is(pos::FINAL_PARTICLE)
                && ne.has_nai_colloquial_surface() =>
        {
            Some(" 말이야")
        }
        [copula, particle @ ..] => p.copula_word(copula, particle, 1),
        _ => None,
    }?;
    if p.negative_host {
        return p.te_host_done("서", word, "chain.neg_te_tail");
    }
    p.layered_done(Join::Go, "고", word, "chain.te_tail")
}

fn try_te_mo_tail(p: &NominalTailProbe) -> Option<Proposal> {
    if !p.negative_or_plain_te_host() {
        return None;
    }
    let closes = p.input.closes_comma_or_symbol();
    let is_na = |t: &Token| {
        t.is(pos::FINAL_PARTICLE)
            && semantic_class::has_sym(t.surface.sym(), SemClass::NtailNaSurface)
    };
    let word = match p.rest {
        [te, mo, ka]
            if te.is_te_de() && mo.is_surface(pos::BINDING_PARTICLE, "も") && ka.is_surface(pos::FINAL_PARTICLE, "か") && closes =>
        {
            Some(if p.negative_host { " 말이야" } else { " 그러냐" })
        }
        [te, mo, copula, particle @ ..]
            if te.is_te_de() && mo.is_surface(pos::BINDING_PARTICLE, "も") && closes && copula.surface.as_ref() == "だ" =>
        {
            p.copula_word(copula, particle, 2)
        }
        [te, mo, na, tte]
            if p.negative_host
                && te.is_te_de()
                && mo.is_surface(pos::BINDING_PARTICLE, "も")
                && is_na(na)
                && tte.is(pos::PARTICLE)
                && tte.surface.as_ref() == "って" =>
        {
            Some(" 되겠지 하고")
        }
        _ => None,
    }?;
    if p.negative_host {
        return p.te_host_done("도", word, "chain.neg_temo_tail");
    }
    p.layered_done(Join::A, "도", word, "chain.te_mo_tail")
}

fn try_neg_tomo_desu(p: &NominalTailProbe) -> Option<Proposal> {
    if !p.negative_or_plain_te_host() || !p.negative_host {
        return None;
    }
    let [tomo, desu, light @ ..] = p.rest else { return None };
    if !tomo.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも")
        || !desu.is_copula(CopulaForm::Polite)
        || !light.iter().all(|t| t.is(pos::FINAL_PARTICLE))
    {
        return None;
    }
    p.te_host_done("도", "요", "chain.neg_tomo_desu")
}

fn try_te_mo_desu(p: &NominalTailProbe) -> Option<Proposal> {
    let [te, mo, desu, light @ ..] = p.rest else { return None };
    if !(te.is_te_de()
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && desu.is_copula(CopulaForm::Polite)
        && light.iter().all(|t| t.is(pos::FINAL_PARTICLE))
        && te_host_is_predicate(p.state, p.input))
    {
        return None;
    }
    p.te_host_done("도", "요", "chain.te_mo_desu")
}

fn try_te_ka(p: &NominalTailProbe) -> Option<Proposal> {
    let [te, ka, light @ ..] = p.rest else { return None };
    let before_main_clause = light.is_empty() && !p.input.ctx.next.is_final();
    if !(te.is_te_de()
        && (ka.is_lemma(pos::FINAL_PARTICLE, "か") || ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か"))
        && (light.is_empty() || (light.len() == 1 && light[0].is_surface(pos::FINAL_PARTICLE, "よ")))
        && te_host_is_predicate_with(p.state, p.input, UOnbinHost::Included)
        && (before_main_clause || p.input.closes_comma_or_symbol())
        && !p.previous_token().is_some_and(|prev| prev.form.is(JaForm::Volitional)))
    {
        return None;
    }
    let word = if p.input.ctx.next.is_final() || !light.is_empty() { "냐" } else { "인지" };
    p.te_host_done("서", word, "chain.te_ka")
}

fn try_te_toka(p: &NominalTailProbe) -> Option<Proposal> {
    let [te, to, ka] = p.rest else { return None };
    if !(te.is_te_de()
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && te_host_is_predicate(p.state, p.input))
    {
        return None;
    }
    p.te_host_done("서", "라든가", "chain.te_toka")
}

fn try_tari_toka_topic(p: &NominalTailProbe) -> Option<Proposal> {
    let [tari, to, ka, topic] = p.rest else { return None };
    if !(tari.is_lemma(pos::PARTICLE, "たり")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && topic.is(pos::BINDING_PARTICLE)
        && semantic_class::has_sym(topic.surface.sym(), SemClass::MoWaSurface))
    {
        return None;
    }
    let word = if topic.surface.as_ref() == "は" { "거나 하는 건" } else { "거나 하는 것도" };
    p.host_done(p.stem.attach(word), "", "chain.tari_toka_topic")
}

fn after_tari_hedge(tail: &[Token]) -> &[Token] {
    match tail {
        [to, ka, rest @ ..] if to.surface.as_ref() == "と" && ka.surface.as_ref() == "か" => rest,
        _ => tail,
    }
}

fn try_tari_no(p: &NominalTailProbe) -> Option<Proposal> {
    let [tari, hedged @ ..] = p.rest else { return None };
    let [particle] = after_tari_hedge(hedged) else { return None };
    if p.tari_potential()
        || !tari.is_lemma(pos::PARTICLE, "たり")
        || !particle.is_surface(pos::CASE_PARTICLE, "の")
        || !p.input.ctx.next.head_is_nominal
    {
        return None;
    }
    p.host_done(p.stem.attach("거나 하는"), "", "chain.tari_no")
}

fn try_tari_ga(p: &NominalTailProbe) -> Option<Proposal> {
    let [tari, particle] = p.rest else { return None };
    if p.tari_potential()
        || !tari.is_lemma(pos::PARTICLE, "たり")
        || !particle.is_surface(pos::CASE_PARTICLE, "が")
    {
        return None;
    }
    let tail = if p.input.ctx.pair.object_ga() { "거나 하는 걸" } else { "거나 하는 게" };
    p.host_done(p.stem.attach(tail), "", "chain.tari_ga")
}

fn host_te_koso(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [te, koso, tail @ ..] = p.rest else { return None };
    (te.is_te_de()
        && koso.is_surface(pos::BINDING_PARTICLE, "こそ")
        && te_host_is_predicate(p.state, p.input)
        && nominal_tail_head(tail, GuessTail::Any))
    .then(|| (2, format!("{}야 가능한 것", p.stem.a_form())))
}

fn host_tari_to_ka(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [tari, to, ka, tail @ ..] = p.rest else { return None };
    (tari.is_lemma(pos::PARTICLE, "たり")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is(pos::PARTICLE)
        && ka.surface.as_ref() == "か"
        && nominal_tail_head(tail, GuessTail::Any))
    .then(|| (3, p.stem.attach("거나 하는 것")))
}

fn host_tari(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [tari, tail @ ..] = p.rest else { return None };
    (tari.is_lemma(pos::PARTICLE, "たり") && nominal_tail_head(tail, GuessTail::Any))
        .then(|| (1, p.stem.attach("거나 하는 것")))
}

fn host_kara(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [kara, tail @ ..] = p.rest else { return None };
    let reason = kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && nominal_tail_head(tail, GuessTail::NeedsConnective);
    let asked_negation = p.input.ctx.next.is_question_punct()
        && tail
            .iter()
            .position(|t| t.is_nai_adjective() || t.is_masu_mase())
            .is_some_and(|at| !negation_goes_on(&tail[at + 1..]))
        && !tail.iter().any(|t| t.is_copula_volitional() || is_musing_particle(t))
        && !tail.first().is_some_and(|t| t.is_da_aux() && t.surface.as_ref() == "な");
    reason.then(|| {
        if asked_negation {
            (1, format!("{}서 그런 거", p.stem.a_form()))
        } else {
            (1, format!("{} 때문", p.past(&p.stem).attach("기")))
        }
    })
}

fn host_ba_koso(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [ba, koso, tail @ ..] = p.rest else { return None };
    (ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
        && koso.is_surface(pos::BINDING_PARTICLE, "こそ")
        && nominal_tail_head(tail, GuessTail::NeedsConnective)
        && !tail.first().is_some_and(|t| t.is_lemma(pos::FINAL_PARTICLE, "か")))
    .then(|| (2, format!("{} 때문", p.past(&p.stem).attach("기"))))
}

fn host_no_de_wa(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [no, de, second, third, ..] = p.rest else { return None };
    (no.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::TailNominalizer)
        && de.is_de_copula()
        && (second.is_lemma(pos::BINDING_PARTICLE, "は")
            || (semantic_class::has_sym(second.surface.sym(), SemClass::NtailAttaShiSurface)
                && second.is(pos::VERB)
                && third.is_te_de()))
        && !no_dewa_nai_idiom(&p.rest[1..]))
    .then(|| (1, format!("{} 것", realize_adnominal(&p.stem, p.state.tense.effective()))))
}

fn host_te_kara(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [te, kara, tail @ ..] = p.rest else { return None };
    (te.is_te_de()
        && kara.is_surface(pos::PARTICLE, "から")
        && tail.first().is_some_and(|t| t.is(pos::AUX_VERB))
        && nominal_tail_head(tail, GuessTail::Any)
        && !semantic_class::has_sym(tail[0].surface.sym(), SemClass::NtailTeKaraBlockSurface))
    .then(|| (2, p.stem.attach("고 나서")))
}

fn host_te_copula(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [te, tail @ ..] = p.rest else { return None };
    (te.is_te_de()
        && te_host_is_predicate(p.state, p.input)
        && tail.first().is_some_and(|t| {
            semantic_class::has_sym(t.surface.sym(), SemClass::NtailCopulaTailSurface)
        })
        && nominal_tail_head(tail, GuessTail::Any)
        && tail[1..].iter().any(|t| !t.is(pos::FINAL_PARTICLE) || t.surface.as_ref() == "か"))
    .then(|| (1, format!("{}서", p.stem.a_form())))
}

fn host_te_particle(p: &NominalTailProbe) -> Option<(usize, String)> {
    let [te, particle] = p.rest else { return None };
    (te.is_te_de()
        && te_host_is_predicate(p.state, p.input)
        && (particle.is(pos::PARTICLE) || particle.is(pos::AUX_VERB))
        && semantic_class::has_sym(particle.surface.sym(), SemClass::NtailTeParticleSurface))
    .then(|| (1, format!("{}서", p.stem.a_form())))
}

fn try_host_tail(p: &NominalTailProbe) -> Option<Proposal> {
    let (host_len, host) = HOST_ARMS.iter().find_map(|(_, arm)| arm(p))?;
    let rest = p.rest;
    let head = &rest[host_len - 1];
    let inflection = if let [de, shi, te] = &rest[host_len..]
        && de.is_de_copula()
        && shi.surface.as_ref() == "し"
        && te.is_te_de()
    {
        let ending = if p.input.ctx.next.is_final() {
            ir::relation_final(Rel::Sequence)
        } else {
            ir::relation(Rel::Sequence)
        };
        Inflection::plain(ending, "chain.connective_nominal_tail_deshite")
    } else {
        interpret_ja_tail_after_head(head, &rest[host_len..], p.input.ctx.next.quote_next())?
    };
    let mut inflection = inflection;
    if let [ka] = &rest[host_len..]
        && ka.is(pos::PARTICLE)
        && inflection.is_bare_final()
    {
        inflection.ending = FrameEnding::WONDER;
    }
    Some(Proposal::Done(
        Stem::regular(host, PredKind::Copula)
            .with_text_origin_of(&p.state.stem)
            .derived_from(&p.state.stem)
            .marked(PredOp::NominalCopulaHead),
        inflection,
        vec![Note::new(p.state.cursor, p.input.tokens.len(), "ConnectiveNominalTail")],
    ))
}

pub fn connective_tail_stage_proposal(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let probe = NominalTailProbe::new(state, input);
    match function {
        StageFn::ConnectiveTailBaTo => try_ba_to_tail(&probe),
        StageFn::ConnectiveTailTe => try_te_tail(&probe),
        StageFn::ConnectiveTailTeMo => try_te_mo_tail(&probe),
        StageFn::ConnectiveTailNegTomoDesu => try_neg_tomo_desu(&probe),
        StageFn::ConnectiveTailTeMoDesu => try_te_mo_desu(&probe),
        StageFn::ConnectiveTailTeKa => try_te_ka(&probe),
        StageFn::ConnectiveTailTeToka => try_te_toka(&probe),
        StageFn::ConnectiveTailTariTokaTopic => try_tari_toka_topic(&probe),
        StageFn::ConnectiveTailTariNo => try_tari_no(&probe),
        StageFn::ConnectiveTailTariGa => try_tari_ga(&probe),
        StageFn::ConnectiveTailHost => try_host_tail(&probe),
        _ => None,
    }
}

fn nominal_tail_head(tail: &[Token], guess_tail: GuessTail) -> bool {
    let Some(first) = tail.first() else { return false };
    let copula = first.is_da_or_desu_aux();
    match first.surface.as_ref() {
        "か" => first.is(pos::PARTICLE) && first.lemma.as_ref() == "か" && tail[1..].iter().all(|t| t.is(pos::FINAL_PARTICLE)),
        "かしら" => first.is(pos::FINAL_PARTICLE) && tail[1..].iter().all(|t| t.is(pos::FINAL_PARTICLE)),
        "な" => copula && tail.get(1).is_some_and(|no| no.is(pos::NOMINALIZING_PARTICLE)),
        "で" => copula && tail.get(1).is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は")),
        _ if semantic_class::has_sym(first.surface.sym(), SemClass::NtailGuessSurface) => {
            copula
                && (guess_tail == GuessTail::Any
                    || tail.get(1).is_some_and(|conn| conn.is(pos::CONJUNCTIVE_PARTICLE)))
        }
        _ if semantic_class::has_sym(first.surface.sym(), SemClass::NtailCopulaSurface) => {
            copula && !tail.get(1).is_some_and(|to| to.is(pos::PARTICLE) && to.surface.as_ref() == "と")
        }
        _ => false,
    }
}

fn no_dewa_nai_idiom(rest: &[Token]) -> bool {
    let joined = joined_surface(rest);
    semantic_class::has(&joined, SemClass::PcNoDewaNaiIdiom)
        || joined.contains("ないのだろ")
        || rest.get(2).is_some_and(|t| t.surface.starts_with("なかろ"))
}

fn te_host_is_predicate(state: &ChainState, input: &ChainInput<'_>) -> bool {
    te_host_is_predicate_with(state, input, UOnbinHost::Excluded)
}

fn te_host_is_predicate_with(state: &ChainState, input: &ChainInput<'_>, u_onbin: UOnbinHost) -> bool {
    te_host_is_verbal(state, input, u_onbin) && !te_host_is_compound(input)
}

fn te_host_is_compound(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|v| {
        v.is(pos::VERB)
            && match v.lemma.as_ref() {
                _ if semantic_class::has_exact_lemma(v, SemClass::NtailCompoundHostLemma) => {
                    true
                }
                _ if semantic_class::has_exact_lemma(v, SemClass::SuruLemma) => {
                    input.content.len() == 1
                }
                _ if semantic_class::has_exact_lemma(v, SemClass::NtailMochiLemma) => true,
                _ => false,
            }
    })
}

fn te_host_is_verbal(state: &ChainState, input: &ChainInput<'_>, u_onbin: UOnbinHost) -> bool {
    let Some(prev) = state.cursor.checked_sub(1).and_then(|i| input.tokens.get(i)).or(input.content.last())
    else {
        return false;
    };
    let verbal = prev.is(pos::VERB) || prev.is(pos::ADJECTIVE) || prev.is(pos::AUX_VERB) || prev.is(pos::SUFFIX_VERBAL) || prev.is(pos::SUFFIX_ADJECTIVAL);
    let slang = (prev.is_lemma(pos::VERB, "見る") && prev.surface.as_ref() == "み")
        || (prev.is(pos::ADJECTIVE) && prev.form.is(JaForm::Stem));
    verbal && !slang && (u_onbin == UOnbinHost::Included || prev.form.variant != FormVariant::UOnbin)
}
