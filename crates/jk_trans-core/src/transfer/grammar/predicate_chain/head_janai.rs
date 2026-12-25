use std::borrow::Cow;
use crate::token::{CopulaForm, pos};
use crate::transfer::grammar::tail::darou::is_ka_final_lemma_without_wave_mark as is_ka;
use crate::transfer::inflection::declarative_plain_text;
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HeadKind {
    Dake,
    Toka { tari: bool },
    Hodo,
    Dokoro,
    Nanka,
    Kara,
    Ka,
    TteDake,
    TteHodo,
    TatteDake,
    KaraTteDake,
    TeToka,
    Te,
    Nagara,
    FinalQuote(FrameEnding),
}

fn is_de_wa(de: &Token, wa: &Token) -> bool {
    de.is_de_copula_or_case()
        && wa.is_lemma(pos::BINDING_PARTICLE, "は")
}

fn head_shape(rest: &[Token], head_is_verb_terminal: bool) -> Option<(HeadKind, usize)> {
    let is_ja = |t: &Token| {
        t.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(t, SemClass::DaJaLemma)
            && t.has_ja_surface()
    };
    let is_tte = |t: &Token| t.is_surface(pos::ADVERBIAL_PARTICLE, "って");
    let is_hodo = |t: &Token| {
        t.is(pos::ADVERBIAL_PARTICLE)
            && (semantic_class::has_exact_lemma(t, SemClass::DakeKuraiHodoLemma)
                || t.surface.as_ref() == "ぐらい")
    };
    let is_toka = |a: &Token, b: &Token| a.is_surface(pos::CASE_PARTICLE, "と") && b.is_surface(pos::ADVERBIAL_PARTICLE, "か");
    match rest {
        [tari, to, ka, ja, ..]
            if tari.is(pos::ADVERBIAL_PARTICLE)
                && tari.surface.as_ref() == "たり"
                && is_toka(to, ka)
                && is_ja(ja) =>
        {
            Some((HeadKind::Toka { tari: true }, 3))
        }
        [to, ka, ja, ..] if is_toka(to, ka) && is_ja(ja) => Some((HeadKind::Toka { tari: false }, 2)),
        [toka, ja, ..] if toka.is_lemma(pos::ADVERBIAL_PARTICLE, "とか") && is_ja(ja) => {
            Some((HeadKind::Toka { tari: false }, 1))
        }
        [kara, tte, dake, ja, ..]
            if kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
                && is_tte(tte)
                && dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && is_ja(ja) =>
        {
            Some((HeadKind::KaraTteDake, 3))
        }
        [tatte, dake, ja, ..]
            if tatte.is(pos::CONJUNCTIVE_PARTICLE)
                && semantic_class::has_sym(tatte.surface.sym(), SemClass::TatteSurface)
                && dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && is_ja(ja) =>
        {
            Some((HeadKind::TatteDake, 2))
        }
        [no, dake, ja, ..]
            if no.is(pos::PARTICLE)
                && no.surface.as_ref() == "の"
                && dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
                && is_ja(ja) =>
        {
            Some((HeadKind::Dake, 2))
        }
        [te, to, ka, ja, ..] if te.is_te_de() && is_toka(to, ka) && is_ja(ja) => Some((HeadKind::TeToka, 3)),
        [tte, dake, ja, ..]
            if is_tte(tte) && dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && is_ja(ja) =>
        {
            Some((HeadKind::TteDake, 2))
        }
        [tte, hodo, ja, ..] if is_tte(tte) && is_hodo(hodo) && is_ja(ja) => Some((HeadKind::TteHodo, 2)),
        [dake, ja, ..] if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && is_ja(ja) => Some((HeadKind::Dake, 1)),
        [dake, de, wa, ..]
            if dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ") && is_de_wa(de, wa) =>
        {
            Some((HeadKind::Dake, 1))
        }
        [hodo, ja, ..] if is_hodo(hodo) && is_ja(ja) => Some((HeadKind::Hodo, 1)),
        [dokoro, ja, ..] if dokoro.is_lemma(pos::ADVERBIAL_PARTICLE, "どころ") && is_ja(ja) => Some((HeadKind::Dokoro, 1)),
        [nanka, ja, ..] if nanka.is_surface(pos::ADVERBIAL_PARTICLE, "なんか") && is_ja(ja) => Some((HeadKind::Nanka, 1)),
        [kara, ja, ..]
            if kara.surface.as_ref() == "から"
                && (kara.is(pos::CONJUNCTIVE_PARTICLE) || kara.is(pos::CASE_PARTICLE))
                && is_ja(ja) =>
        {
            Some((HeadKind::Kara, 1))
        }
        [ka, ja, ..] if ka.is(pos::PARTICLE) && ka.surface.as_ref() == "か" && is_ja(ja) => Some((HeadKind::Ka, 1)),
        [te, ja, ..] if te.is_te_de() && is_ja(ja) => Some((HeadKind::Te, 1)),
        [nagara, ja, ..] if nagara.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") && is_ja(ja) => Some((HeadKind::Nagara, 1)),
        [part, ja, ..] if part.is(pos::FINAL_PARTICLE) && !part.has_wave_dash() && is_ja(ja) => {
            let mood = match part.lemma.as_ref() {
                "よ" => FrameEnding::ASSERTIVE,
                "な" if head_is_verb_terminal => FrameEnding::PROHIBITIVE,
                _ if semantic_class::has_exact_lemma(part, SemClass::NeNaFinalLemma) => {
                    FrameEnding::EXCLAMATIVE
                }
                "わ" => FrameEnding::ASSERTIVE,
                "か" => FrameEnding::QUESTION,
                _ => return None,
            };
            Some((HeadKind::FinalQuote(mood), 1))
        }
        _ => None,
    }
}

fn tensed(stem: &Stem, tense: Tense) -> Stem {
    if tense == Tense::Past { stem.past() } else { stem.clone() }
}

fn head_noun_phrase(kind: HeadKind, stem: &Stem, tense: Tense) -> Option<String> {
    Some(match kind {
        HeadKind::Dake => format!("{} 것만", realize_adnominal(stem, tense)),
        HeadKind::Toka { tari } => {
            if tari {
                format!("{} 하는 것", stem.attach("거나"))
            } else {
                format!("{}거나 하는 것", quotative_declarative_plain(stem, tense))
            }
        }
        HeadKind::Hodo => format!("{} 정도", tensed(stem, tense).attach_eu("ㄹ")),
        HeadKind::Dokoro => {
            if tense != Tense::Past && stem.kind == PredKind::Action {
                format!("{} 때", stem.attach_eu("ㄹ"))
            } else {
                format!("{} 정도", realize_adnominal(stem, tense))
            }
        }
        HeadKind::Nanka => format!("{} 것 같은 것", realize_adnominal(stem, tense)),
        HeadKind::Kara => format!("{} 때문", tensed(stem, tense).attach("기")),
        HeadKind::Ka => crate::transfer::generate::embedded_question_text(stem, tense, false),
        HeadKind::TteDake => format!("{}는 것만", quotative_declarative_plain(stem, tense)),
        HeadKind::TatteDake => format!("{}는 것만", quotative_declarative_plain(stem, Tense::Past)),
        HeadKind::KaraTteDake => format!("{}는 이유만", quotative_declarative_plain(stem, tense)),
        HeadKind::TeToka => format!("{}서 하는 것", stem.a_form()),
        HeadKind::TteHodo => format!("{}고 할 정도", quotative_declarative_plain(stem, tense)),
        HeadKind::Te => format!("{}서", stem.a_form()),
        HeadKind::Nagara => stem.attach_eu("으면서"),
        HeadKind::FinalQuote(mood) => {
            let inflection = Inflection::plain(mood, "chain.head_janai_quote").with_tense(tense);
            let text = crate::transfer::inflection::realize(stem, &inflection, crate::transfer::inflection::Register::Casual)?;
            format!("'{text}'")
        }
    })
}

#[derive(Clone, Copy)]
enum HeadParticle {
    Subject,
    Topic,
    Also,
}

impl HeadParticle {
    fn attach(self, noun: &str) -> String {
        let josa = match self {
            HeadParticle::Subject => crate::hangul::josa(noun, "이", "가"),
            HeadParticle::Topic => crate::hangul::josa(noun, "은", "는"),
            HeadParticle::Also => "도",
        };
        format!("{noun}{josa}")
    }
}

#[derive(Clone, Copy)]
enum KaraNot {
    Final { polite: bool },
    Wonder { polite: bool },
    And,
}

fn kara_not_shape(tail: &[Token]) -> Option<KaraNot> {
    let is_ja = |t: &Token| t.is_ja_contracted();
    let is_nai = Token::is_nai_adjective;
    let is_ne_na = |t: &Token| t.is_final_particle_of(SemClass::NeNaFinalLemma);
    if let [ja, nai, ka, more @ ..] = tail
        && is_ja(ja)
        && is_nai(nai)
        && (ka.is_lemma(pos::FINAL_PARTICLE, "か") || ka.is_lemma(pos::FINAL_PARTICLE, "かしら"))
        && (more.is_empty() || matches!(more, [na] if na.is_lemma(pos::FINAL_PARTICLE, "な")))
    {
        return Some(KaraNot::Wonder { polite: false });
    }
    let after_ja = match tail {
        [ja, r @ ..] if is_ja(ja) => Some(r),
        [de, wa, r @ ..]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && wa.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            Some(r)
        }
        _ => None,
    };
    if let Some([nai, darou, ka, more @ ..]) = after_ja
        && is_nai(nai)
        && darou.is_copula_volitional()
        && ka.is_lemma(pos::FINAL_PARTICLE, "か")
        && (more.is_empty() || matches!(more, [x] if is_ne_na(x)))
    {
        return Some(KaraNot::Wonder { polite: darou.has_desu_lemma() });
    }
    if let [ja, nai, rest @ ..] = tail
        && is_ja(ja)
        && is_nai(nai)
        && (nai.form.is(JaForm::Terminal) || nai.form.is(JaForm::Adnominal))
    {
        let is_no = |t: &Token| {
            (t.is_lemma(pos::FINAL_PARTICLE, "の") || t.is_lemma(pos::NOMINALIZING_PARTICLE, "の")) && !t.has_wave_dash()
        };
        let is_desu = |t: &Token| t.is_copula(CopulaForm::Polite);
        let polite = match rest {
            [] => Some(false),
            [t] if is_no(t)
                || t.is_plain_final_particle(SemClass::JanaiYoZoZeWaSaLemma) =>
            {
                Some(false)
            }
            [t] if is_desu(t) => Some(true),
            [d, k] if is_desu(d) && is_ka(k) => Some(true),
            [n, k] if is_no(n) && is_ka(k) => Some(false),
            _ => None,
        };
        if let Some(polite) = polite {
            return Some(KaraNot::Final { polite });
        }
    }
    if let [ja, nai, te] = tail
        && is_ja(ja)
        && is_nai(nai)
        && nai.form.is_plain(JaForm::Continuative)
        && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
    {
        return Some(KaraNot::And);
    }
    None
}

fn is_nai_lemma(token: &Token) -> bool {
    token.is(pos::ADJECTIVE) && token.lemma_untagged() == "無い"
}

fn is_nai_plain(token: &Token) -> bool {
    is_nai_lemma(token) && token.form.is_dictionary_form()
}

fn is_nai_linking(token: &Token) -> bool {
    is_nai_lemma(token) && token.form.is_stem_continuative()
}

fn is_nai_before_past(token: &Token) -> bool {
    is_nai_lemma(token) && token.form == CForm::CONTINUATIVE_SOKUONBIN
}

fn idiom_negation(neg: &[Token]) -> Option<(bool, bool, Option<FrameEnding>)> {
    let (past, mut polite, mut rest): (bool, bool, &[Token]) = match neg {
        [nai, ta, rest @ ..] if is_nai_before_past(nai) && ta.is_ta_aux() => (true, false, rest),
        [nai, desu, rest @ ..]
            if is_nai_plain(nai) && desu.is_copula(CopulaForm::Polite) =>
        {
            (false, true, rest)
        }
        [nai, rest @ ..] if is_nai_plain(nai) => (false, false, rest),
        [nai] if is_nai_linking(nai) => return Some((false, false, Some(ir::AND_REPLACE))),
        [nai, te] if is_nai_linking(nai) && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") => {
            return Some((false, false, Some(ir::AND_REPLACE)));
        }
        [ari, mase, n, rest @ ..]
            if ari.is(pos::VERB)
                && ari.lemma.as_ref() == "有る"
                && mase.is_masu_mase()
                && n.is(pos::AUX_VERB)
                && n.surface.as_ref() == "ん" =>
        {
            match rest {
                [desh, ta, more @ ..]
                    if desh.is(pos::AUX_VERB) && desh.surface.as_ref() == "でし" && ta.is_ta_aux() =>
                {
                    (true, true, more)
                }
                _ => (false, true, rest),
            }
        }
        _ => return None,
    };
    let mut nominalized = false;
    if let [no, more @ ..] = rest
        && no.is(pos::PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::TailNominalizer)
    {
        nominalized = true;
        rest = more;
        if let [cop, more @ ..] = rest
            && cop.is(pos::AUX_VERB)
            && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuSurface)
        {
            polite |= cop.has_desu_lemma();
            rest = more;
        }
    }
    if finals_or_empty(rest) {
        return Some((past, polite, None));
    }
    let (conn, head_len) = conj_tail_head(rest)?;
    if !(rest.len() == head_len || trailing_final_particles_only(&rest[head_len..])) {
        return None;
    }
    let conn = if ir::is_relation(conn, Rel::Background) {
        if nominalized { conn } else { ir::relation(Rel::Concessive) }
    } else if ir::is_relation(conn, Rel::Reason) || ir::is_relation(conn, Rel::And) {
        conn
    } else {
        return None;
    };
    Some((past, polite, Some(conn)))
}

fn idiom_head_stem<'s>(state: &'s ChainState, input: &ChainInput<'_>) -> Cow<'s, Stem> {
    let past = state.tense.effective() == Tense::Past;
    let mut base = Cow::Borrowed(&state.stem);
    if let Some(say) = input.ctx.prev.quote_say {
        if let Some(stem) = say.role_stem(&state.stem, past) {
            base = Cow::Owned(stem);
        } else if past && say.past_say_shape(&state.stem).is_some() {
            base = Cow::Owned(Stem::new("하", PredKind::Action));
        }
    }
    if state.polarity == Polarity::Negative {
        Cow::Owned(negate_stem_layered(&base))
    } else {
        base
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum DegreeHead {
    Dokoro,
    Kurai,
    Hodo,
}

fn degree_head(head: &Token) -> Option<DegreeHead> {
    if head.is_lemma(pos::ADVERBIAL_PARTICLE, "どころ") {
        Some(DegreeHead::Dokoro)
    } else if head.is_lemma(pos::ADVERBIAL_PARTICLE, "くらい") {
        Some(DegreeHead::Kurai)
    } else if head.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど") {
        Some(DegreeHead::Hodo)
    } else {
        None
    }
}

fn idiom_done(
    state: &ChainState,
    input: &ChainInput<'_>,
    text: String,
    inflection: Inflection,
) -> Proposal {
    Proposal::Done(
        Stem::regular(text, PredKind::Copula)
            .with_text_origin_of(&state.stem)
            .derived_from(&state.stem)
            .marked(PredOp::NominalCopulaHead),
        Inflection {
            ending: inflection.ending.with_copula_body(CopulaBody::Particled),
            ..inflection
        },
        vec![Note::new(state.cursor, input.tokens.len(), "HeadIdiomTail")],
    )
}

pub fn head_idiom_tail(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let rest = &input.tokens[state.cursor..];
    let [head, tail @ ..] = rest else { return None };
    if head.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") {
        return dake_idiom(state, input, tail);
    }
    if head.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") {
        return kara_idiom(state, input, tail);
    }
    degree_idiom(state, input, head, tail)
}

fn dake_idiom(state: &ChainState, input: &ChainInput<'_>, tail: &[Token]) -> Option<Proposal> {
    let [ja, nai] = tail else { return None };
    let only_but_also = ja.is_da_aux()
        && semantic_class::has_sym(ja.surface.sym(), SemClass::DeJaSurface)
        && nai.is_nai_adjective();
    only_but_also.then(|| {
        Proposal::Done(
            state.stem.clone(),
            state.inflection(ir::ONLY_BUT_ALSO, "chain.head_idiom_dake").with_polite(state.polite),
            vec![Note::new(state.cursor, input.tokens.len(), "HeadIdiomTail")],
        )
    })
}

fn because_noun(stem: &Stem, tense: Tense) -> String {
    format!("{} 때문", tensed(stem, tense).attach("기"))
}

fn kara_noun(kind: &KaraNot, stem: &Stem, tense: Tense) -> String {
    match kind {
        KaraNot::Final { .. } => because_noun(stem, tense),
        KaraNot::Wonder { .. } | KaraNot::And if tense == Tense::Past => because_noun(stem, tense),
        KaraNot::Wonder { .. } | KaraNot::And => format!("{}서", stem.a_form()),
    }
}

fn kara_is_asked(kind: &KaraNot, tail: &[Token], input: &ChainInput<'_>) -> bool {
    let muses = tail.iter().any(is_musing_particle);
    let guesses = tail.iter().any(Token::is_copula_volitional);
    input.ctx.next.is_question_punct() && !matches!(kind, KaraNot::And) && !muses && !guesses
}

fn kara_idiom(state: &ChainState, input: &ChainInput<'_>, tail: &[Token]) -> Option<Proposal> {
    let stem = idiom_head_stem(state, input);
    let kind = kara_not_shape(tail)?;
    if kara_is_asked(&kind, tail, input) {
        let polite = match kind {
            KaraNot::Final { polite } | KaraNot::Wonder { polite } => state.polite || polite,
            KaraNot::And => state.polite,
        };
        let inflection = Inflection::plain(FrameEnding::DECLARATIVE, "chain.head_idiom_kara")
            .with_polarity(Polarity::Negative)
            .with_polite(polite);
        return Some(idiom_done(state, input, format!("{}서 그런 거", stem.a_form()), inflection));
    }
    let noun = kara_noun(&kind, &stem, state.tense.effective());
    let (ending, polite) = match kind {
        KaraNot::Final { polite } => (FrameEnding::DECLARATIVE, state.polite || polite),
        KaraNot::Wonder { polite } => (FrameEnding::WONDER, state.polite || polite),
        KaraNot::And => (ir::AND_REPLACE, state.polite),
    };
    let ending = close_and_replace(ending, input);
    let inflection = Inflection::plain(ending, "chain.head_idiom_kara")
        .with_polarity(Polarity::Negative)
        .with_polite(polite);
    Some(idiom_done(state, input, HeadParticle::Subject.attach(&noun), inflection))
}

fn is_strict_ja(token: &Token) -> bool {
    token.is(pos::AUX_VERB) && token.lemma.as_ref() == "だ" && token.surface.as_ref() == "じゃ"
}

fn kurai_noun(stem: &Stem, tense: Tense) -> String {
    format!("{} 정도", tensed(stem, tense).attach_eu("ㄹ"))
}

fn kurai_condition_idiom(
    state: &ChainState,
    input: &ChainInput<'_>,
    tail: &[Token],
    stem: &Stem,
) -> Option<Proposal> {
    let loose_ja = |t: &Token| t.is_ja_copula_or_case();
    let is_to = |t: &Token| {
        t.surface.as_ref() == "と" && (t.is(pos::CONJUNCTIVE_PARTICLE) || t.is(pos::CASE_PARTICLE))
    };
    let not_cond = match tail {
        [ja, nai, to] => loose_ja(ja) && is_nai_plain(nai) && is_to(to),
        [de, wa, nai, to] => {
            de.is_de_copula_or_case() && wa.is_ha_particle() && is_nai_plain(nai) && is_to(to)
        }
        _ => false,
    };
    if !not_cond {
        return None;
    }
    let noun = kurai_noun(stem, state.tense.effective());
    let inflection = Inflection::plain(ir::relation(Rel::Condition), "chain.head_idiom_kurai")
        .with_polarity(Polarity::Negative)
        .with_polite(state.polite);
    Some(idiom_done(state, input, HeadParticle::Subject.attach(&noun), inflection))
}

fn degree_noun(degree: DegreeHead, stem: &Stem, tense: Tense) -> String {
    match degree {
        DegreeHead::Dokoro if tense != Tense::Past && stem.kind == PredKind::Action => {
            format!("{} 때", stem.attach_eu("ㄹ"))
        }
        DegreeHead::Dokoro => format!("{} 정도", realize_adnominal(stem, tense)),
        DegreeHead::Kurai => kurai_noun(stem, tense),
        DegreeHead::Hodo if tense == Tense::Past => {
            format!("{} 만큼", realize_adnominal(stem, tense))
        }
        DegreeHead::Hodo => format!("{} 정도", stem.attach_eu("ㄹ")),
    }
}

fn degree_particle(degree: DegreeHead, also: bool) -> HeadParticle {
    if degree == DegreeHead::Dokoro {
        HeadParticle::Subject
    } else if also {
        HeadParticle::Also
    } else {
        HeadParticle::Topic
    }
}

fn degree_idiom(
    state: &ChainState,
    input: &ChainInput<'_>,
    head: &Token,
    tail: &[Token],
) -> Option<Proposal> {
    let degree = degree_head(head)?;
    if tail.is_empty() {
        return None;
    }
    if input.ctx.prev.previous_is_same_verb_with_ba() && degree != DegreeHead::Kurai {
        return None;
    }
    let stem = idiom_head_stem(state, input);
    if degree == DegreeHead::Kurai
        && let Some(condition) = kurai_condition_idiom(state, input, tail, &stem)
    {
        return Some(condition);
    }
    let (neg, also) = match tail {
        [ja, r @ ..] if is_strict_ja(ja) => (r, false),
        [de, wa, r @ ..] if de.is_de_copula_or_case() && wa.is_ha_particle() => (r, false),
        [de, mo, r @ ..]
            if degree != DegreeHead::Dokoro
                && de.is_de_copula_or_case()
                && mo.is_surface(pos::BINDING_PARTICLE, "も") =>
        {
            (r, true)
        }
        _ => return None,
    };
    let (past, polite, conn) = idiom_negation(neg)?;
    let noun = degree_noun(degree, &stem, state.tense.effective());
    let ending = match conn {
        None => FrameEnding::ASSERTIVE,
        Some(conn) if degree != DegreeHead::Dokoro && conn.same_shape(ir::AND_REPLACE) => {
            close_and_replace(ir::relation(Rel::And), input)
        }
        Some(conn) => close_and_replace(conn, input),
    };
    let inflection = Inflection::plain(ending, "chain.head_idiom_degree")
        .with_tense(if past { Tense::Past } else { Tense::NonPast })
        .with_polarity(Polarity::Negative)
        .with_polite(state.polite || polite);
    Some(idiom_done(state, input, degree_particle(degree, also).attach(&noun), inflection))
}

fn close_and_replace(ending: FrameEnding, input: &ChainInput<'_>) -> FrameEnding {
    let next = &input.ctx.next;
    let quote_next = next.quote_next();
    let links = ending.same_shape(ir::AND_REPLACE) || ending.same_shape(ir::relation(Rel::And));
    if ending.same_shape(ir::AND_REPLACE) && next.is_question_punct() {
        FrameEnding::QUESTION
    } else if links && quote_next.next_is_naru() && !quote_next.next_naru_negated() {
        FrameEnding::ADVERBIAL
    } else {
        ending
    }
}

fn toka_phrase_stem(state: &ChainState, input: &ChainInput<'_>, head_len: usize) -> Proposal {
    let after = &input.tokens[state.cursor + head_len..];
    if !after.first().is_some_and(|ja| ja.surface.as_ref() == "じゃ") {
        return Proposal::NoMatch;
    }
    let Some((ending, _, _)) = explanation_tail_ending(after, &input.ctx.next, &input.ctx.next.quote) else {
        return Proposal::NoMatch;
    };
    let Some(parts) = ir::not_that_parts(ending).filter(|parts| !parts.formal) else {
        return Proposal::NoMatch;
    };
    let layer =
        Layer::phrase(Join::Quote { past: state.tense.effective() == Tense::Past }, "거나 하", PredKind::Action);
    let stem = Stem::layered(&state.baked_stem(), layer);
    Proposal::Done(
        stem,
        state
            .inflection(ir::not_that(false, parts.tail, parts.bare_noun), "chain.toka_phrase_stem")
            .with_tense(Tense::Past)
            .with_polarity(Polarity::Affirmative),
        vec![Note::new(state.cursor, input.tokens.len(), "HeadTokaPhraseStem")],
    )
}

pub fn head_toka_phrase_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let rest = &input.tokens[state.cursor..];
    let (kind, head_len) = head_shape(rest, state.cursor == 0 && input.head_is_verb_terminal())?;
    if !matches!(kind, HeadKind::Toka { .. }) {
        return None;
    }
    match toka_phrase_stem(state, input, head_len) {
        Proposal::NoMatch => None,
        claimed => Some(claimed),
    }
}

struct JaTailShape<'i> {
    kind: HeadKind,
    head_len: usize,
    neg_at: usize,
    tail: &'i [Token],
}

fn ja_tail_shape<'i>(state: &ChainState, input: &ChainInput<'i>) -> Option<JaTailShape<'i>> {
    let rest = &input.tokens[state.cursor..];
    let (kind, head_len) = head_shape(rest, state.cursor == 0 && input.head_is_verb_terminal())?;
    let tail = &rest[head_len..];
    let neg_at = if matches!(tail, [de, wa, ..] if is_de_wa(de, wa)) { 2 } else { 1 };
    Some(JaTailShape { kind, head_len, neg_at, tail })
}

pub fn ja_tail_has_shape(state: &ChainState, input: &ChainInput<'_>) -> bool {
    ja_tail_shape(state, input).is_some()
}

pub fn ja_tail_negative_follows(state: &ChainState, input: &ChainInput<'_>) -> bool {
    ja_tail_shape(state, input).is_some_and(|shape| {
        shape.tail.get(shape.neg_at).is_some_and(|t| {
            (t.is(pos::ADJECTIVE) && t.lemma_untagged() == "無い")
                || (t.is(pos::VERB) && t.lemma.as_ref() == "有る")
                || t.surface.as_ref() == "ない"
        })
    })
}

pub fn ja_tail_ends_nakatta(state: &ChainState, input: &ChainInput<'_>) -> bool {
    ja_tail_shape(state, input)
        .is_some_and(|shape| shape.tail.last().is_some_and(is_nai_before_past))
}

pub fn ja_tail_nai_naru_negated(state: &ChainState, input: &ChainInput<'_>) -> bool {
    ja_tail_shape(state, input).is_some_and(|shape| {
        matches!(shape.tail, [_, nai] if nai.form.is_plain(JaForm::Continuative))
            && input.ctx.next.quote_next().next_naru_negated()
    })
}

pub fn ja_tail_dake_ka_question(state: &ChainState, input: &ChainInput<'_>) -> bool {
    ja_tail_shape(state, input).is_some_and(|shape| {
        let Some(after_neg) = shape.tail.get(shape.neg_at..) else {
            return false;
        };
        shape.kind == HeadKind::Dake
            && input.ctx.next.is_final()
            && matches!(after_neg, [_nai] | [_nai, _] | [_nai, _, _])
            && after_neg[1..].iter().any(|t| t.is(pos::FINAL_PARTICLE) && t.lemma.as_ref() == "か")
    })
}

fn ja_tail_inflection(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let JaTailShape { kind, head_len, neg_at, tail } = ja_tail_shape(state, input)?;
    let rest = &input.tokens[state.cursor..];
    let head = rest.get(head_len.saturating_sub(1))?;
    let mut tail_tokens = tail.to_vec();
    if neg_at == 2 {
        de_as_da(&mut tail_tokens[0]);
    }
    let mut inflection = interpret_ja_tail_after_head(head, &tail_tokens, input.ctx.next.quote_next())?;
    inflection.replace_ending(close_and_replace(inflection.ending, input));
    if matches!(kind, HeadKind::Toka { .. }) {
        let past_marker = tail.iter().any(|t| {
            semantic_class::has_sym(t.surface.sym(), SemClass::JanaiPastMarkerSurface)
        });
        if !past_marker {
            inflection.tense = Tense::NonPast;
        }
        if inflection.ending.same_shape(FrameEnding::HEARSAY) {
            inflection.replace_ending(ir::insistent(QuoteMood::Declarative));
        }
    }
    let dake_de_wa_aru = kind == HeadKind::Dake
        && inflection.polarity == Polarity::Affirmative
        && inflection.ending.typed.copula_body == Some(CopulaBody::Concessive);
    if inflection.polarity != Polarity::Negative && !dake_de_wa_aru {
        return None;
    }
    head_noun_phrase(kind, &state.baked_stem(), state.tense.effective())?;
    Some(inflection)
}

pub fn is_musing_particle(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "な") || token.is_lemma(pos::FINAL_PARTICLE, "かしら")
}

pub fn negation_goes_on(rest: &[Token]) -> bool {
    rest.iter().any(|t| t.is(pos::CONJUNCTIVE_PARTICLE) || t.is_enumeration_to() || t.is_nai_adjective())
}

fn is_explaining_na(token: &Token) -> bool {
    token.is_da_aux() && token.surface.as_ref() == "な"
}

fn asks_reason(shape: &JaTailShape<'_>, input: &ChainInput<'_>) -> bool {
    let muses = shape.tail.iter().any(is_musing_particle);
    let guesses = shape.tail.iter().any(Token::is_copula_volitional);
    let explains = shape.tail.iter().any(is_explaining_na);
    let goes_on = shape.tail.get(shape.neg_at + 1..).is_some_and(negation_goes_on);
    let asked = input.ctx.next.is_question_punct() && !muses && !guesses && !explains && !goes_on;
    shape.kind == HeadKind::Kara && asked
}

fn ja_tail_phrase_stem(state: &ChainState, input: &ChainInput<'_>, base: &Stem) -> Stem {
    ja_tail_shape(state, input)
        .and_then(|shape| {
            if asks_reason(&shape, input) {
                Some(format!("{}서 그런 거", base.a_form()))
            } else {
                head_noun_phrase(shape.kind, base, state.tense.effective())
            }
        })
        .map_or_else(|| base.clone(), |noun| nominal_copula_head(noun, base))
}

fn nominal_copula_head(text: String, base: &Stem) -> Stem {
    Stem::regular(text, PredKind::Copula)
        .with_text_origin_of(base)
        .derived_from(base)
        .marked(PredOp::NominalCopulaHead)
}

pub fn de_as_da(token: &mut Token) {
    token.pos = pos!("助動詞");
    token.lemma = "だ".into();
    token.conjugation_type = ctype!("助動詞-ダ");
    token.form = CForm::CONTINUATIVE_GENERAL;
}

pub fn ja_tail_general(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let inflection = ja_tail_inflection(state, input)?;
    let stem = ja_tail_phrase_stem(state, input, &state.baked_stem());
    Some(Proposal::done_inflected_to_end(stem, inflection, state, input, "HeadNominalJaTail"))
}

pub fn ta_toka_tail(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let cursor = state.cursor;
    let (Some(head), Some(tail)) = (input.tokens.get(cursor + 1), input.tokens.get(cursor + 2..)) else {
        return Proposal::NoMatch;
    };
    let mut tail_tokens = tail.to_vec();
    if let Some(de) = tail_tokens.first_mut().filter(|first| first.is(pos::PARTICLE)) {
        de_as_da(de);
    }
    let Some(inflection) = interpret_ja_tail_after_head(head, &tail_tokens, input.ctx.next.quote_next()) else {
        return Proposal::NoMatch;
    };
    let base = state.baked_stem();
    let quoted = declarative_plain_text(&state.tensed(&base), state.tense.effective());
    let stem = nominal_copula_head(format!("{quoted}든가 하는 것"), &base);
    Proposal::done_inflected_to_end(stem, inflection, state, input, "TaTokaTail")
}

const TTE_KA_TAIL_LEN: usize = 1;

pub fn ta_tte_ka(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let tokens = input.tokens;
    debug_assert!(matches!(tokens.len().checked_sub(state.cursor), Some(2 | 3)));
    let (Some(head), Some(tail_start)) = (tokens.get(state.cursor), tokens.len().checked_sub(TTE_KA_TAIL_LEN)) else {
        return Proposal::NoMatch;
    };
    let Some(inflection) = interpret_ja_tail_after_head(head, &tokens[tail_start..], input.ctx.next.quote_next())
    else {
        return Proposal::NoMatch;
    };
    let base = state.baked_stem();
    let quoted = declarative_plain_text(&base.past(), Tense::Past);
    let stem = nominal_copula_head(format!("{quoted}는 것"), &base);
    Proposal::done_inflected_to_end(stem, inflection, state, input, "TaTteKa")
}

pub fn verb_ja_tail(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let tokens = input.tokens;
    let previous = state.cursor.checked_sub(1).and_then(|index| tokens.get(index));
    let (Some(head), Some(tail)) = (previous.or_else(|| input.content.last()), tokens.get(state.cursor..)) else {
        return Proposal::NoMatch;
    };
    let Some(inflection) = interpret_ja_tail_after_head(head, tail, input.ctx.next.quote_next()) else {
        return Proposal::NoMatch;
    };
    let base = state.baked_stem();
    let stem = nominal_copula_head(format!("{} 것", realize_adnominal(&base, state.tense.effective())), &base);
    Proposal::done_inflected_to_end(stem, inflection, state, input, "VerbJaTail")
}
