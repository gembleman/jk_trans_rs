use crate::noun_facet;
use crate::transfer::idiom_value::{Idiom, KeyKind, idiom_value};
use super::*;

static DAKE_ETC_STAGES: [(&str, Stage); 19] = [
    ("only_declarative", only_declarative),
    ("only_as_much", only_as_much),
    ("sae_only", sae_only),
    ("as_much_as", as_much_as),
    ("only_as_much_of", only_as_much_of),
    ("only_adnominal", only_adnominal),
    ("only_quote", only_quote),
    ("shika_negation", shika_negation),
    ("dake_noun_clause", dake_noun_clause),
    ("only_if", only_if),
    ("only_with_ja", only_with_ja),
    ("only_with_topic", only_with_topic),
    ("only_with_also", only_with_also),
    ("only_than", only_than),
    ("than", than),
    ("nado", nado),
    ("ka_question", ka_question),
    ("tame", super::super::tame::adnominal_tail_tame),
    ("tame_purpose", adnominal_tail_tame_purpose),
];

tail_stage!(pub fn adnominal_tail_dake_etc(input, state, rest) {
    run_stages(&DAKE_ETC_STAGES, input, state, rest)
});

tail_stage!(fn only_declarative(input, _state, rest) {
    if let [only] = rest
        && only.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && input.closes_or_comma()
    {
        return TailStep::claim(1, ir::only_mood(FrameEnding::DECLARATIVE));
    }
    TailStep::Pass
});

tail_stage!(fn only_as_much(input, _state, rest) {
    if let [only] = rest
        && only.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && !input.ctx.next.is_final()
        && !input.ctx.next.is_comma()
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
    {
        return TailStep::claim(1, ir::ONLY_AS_MUCH);
    }
    TailStep::Pass
});

fn is_continuative_verbal(token: &Token) -> bool {
    (token.is(pos::VERB) || token.is(pos::AUX_VERB)) && token.form.is(JaForm::Continuative)
}

tail_stage!(fn sae_only(input, state, rest) {
    let host_end = last_token_before(input, state.cursor);
    if let [sae] = rest
        && sae.is_lemma(pos::ADVERBIAL_PARTICLE, "さえ")
        && host_end.is_some_and(is_continuative_verbal)
        && input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.ctx.next.content_first_token.is_some_and(|t| t.lemma.as_ref() == "為る")
    {
        return TailStep::claim(1, ir::SAE_ONLY);
    }
    TailStep::Pass
});

tail_stage!(fn as_much_as(_input, _state, rest) {
    if let [a, tail @ ..] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && match tail {
            [ni] => ni.is_surface(pos::CASE_PARTICLE, "に"),
            [aru, te] => {
                aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
                    && aru.surface.as_ref() == "あっ"
                    && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")
            }
            _ => false,
        }
    {
        return TailStep::claim(1 + tail.len(), ir::AS_MUCH_AS);
    }
    TailStep::Pass
});

const RESOURCE_FACET: &str = "resource";

fn names_resource(head: &Token) -> bool {
    let facets = noun_facet::facet_ids(std::iter::once(RESOURCE_FACET));
    noun_facet::token_has_noun_facet(head, 0, &facets)
}

fn is_ha_or_mo(particle: &Token) -> bool {
    particle.is_lemma(pos::BINDING_PARTICLE, "は") || particle.is_lemma(pos::BINDING_PARTICLE, "も")
}

fn is_koto_before_topic(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(|head| head.is_koto_noun())
        && input.next_function_first().is_some_and(is_ha_or_mo)
}

fn reads_as_measure(input: &ChainInput<'_>) -> bool {
    input.next_first().is_some_and(names_resource) || is_koto_before_topic(input)
}

tail_stage!(fn only_as_much_of(input, _state, rest) {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is_surface(pos::CASE_PARTICLE, "の")
        && input.ctx.next.head_is_nominal
        && reads_as_measure(input)
    {
        return TailStep::claim(2, ir::ONLY_AS_MUCH_OF);
    }
    TailStep::Pass
});

tail_stage!(fn only_adnominal(input, _state, rest) {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is_surface(pos::CASE_PARTICLE, "の")
        && (input.ctx.next.head_is_nominal || input.ctx.next.is_comma())
    {
        return TailStep::claim(2, ir::ONLY_ADNOMINAL);
    }
    TailStep::Pass
});

tail_stage!(fn only_quote(input, _state, rest) {
    if let [a, to] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && input.ctx.next.quote.licenses_tte_quote()
    {
        return TailStep::claim(2, ir::ONLY_QUOTE);
    }
    TailStep::Pass
});

tail_stage!(fn shika_negation(input, _state, rest) {
    if input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
        && input.ctx.next.follow.function_has_negation()
    {
        let tail = match rest {
            [shika] if shika.is_lemma(pos::ADVERBIAL_PARTICLE, "しか") => Some("것밖에"),
            [kurai, shika]
                if kurai.is(pos::ADVERBIAL_PARTICLE)
                    && (semantic_class::has_exact_lemma(kurai, SemClass::DakeKuraiHodoLemma)
                        || kurai.surface.as_ref() == "ぐらい")
                    && shika.is_lemma(pos::ADVERBIAL_PARTICLE, "しか") =>
            {
                Some("정도밖에")
            }
            _ => None,
        };
        if let Some(tail) = tail {
            let ending = if rest
                .first()
                .is_some_and(|head| head.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど"))
            {
                ir::degree_exclusive()
            } else {
                ir::noun_clause_tail(tail)
            };
            return TailStep::claim(rest.len(), ending);
        }
    }
    TailStep::Pass
});

tail_stage!(fn dake_noun_clause(input, _state, rest) {
    if let [a, p] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
    {
        let next_is_aru = input.ctx.next.content_first_token.is_some_and(|t| t.lemma.as_ref() == "有る");
        let tail = if p.is_surface(pos::CASE_PARTICLE, "が") {
            Some("것만이")
        } else if p.is_lemma(pos::BINDING_PARTICLE, "は") && !next_is_aru {
            Some("것만은")
        } else if p.is_lemma(pos::ADVERBIAL_PARTICLE, "しか") {
            Some("것밖에")
        } else {
            None
        };
        if let Some(tail) = tail {
            return TailStep::claim(2, ir::noun_clause_tail(tail));
        }
    }
    TailStep::Pass
});

tail_stage!(fn only_if(_input, _state, rest) {
    if let [a, nara] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && nara.is_da_aux()
        && nara.form.is_plain(JaForm::Conditional)
    {
        return TailStep::claim(2, ir::ONLY_IF);
    }
    TailStep::Pass
});

tail_stage!(fn only_with_ja(input, _state, rest) {
    if let [a, b] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && (b.is_da_aux() || b.is_lemma(pos::CASE_PARTICLE, "で"))
        && b.has_ja_surface()
        && !input.ctx.next.content_first_token.is_some_and(|next| next.lemma_untagged() == "無い")
    {
        return TailStep::claim(2, ir::ONLY_WITH_TOPIC);
    }
    TailStep::Pass
});

tail_stage!(fn only_with_topic(_input, _state, rest) {
    if let [a, b, wa] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is_de_copula_or_case()
        && wa.is_lemma(pos::BINDING_PARTICLE, "は")
    {
        return TailStep::claim(3, ir::ONLY_WITH_TOPIC);
    }
    TailStep::Pass
});

tail_stage!(fn only_with_also(_input, _state, rest) {
    if let [a, b, c] = rest
        && a.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && b.is_de_copula_or_case()
        && c.is_surface(pos::BINDING_PARTICLE, "も")
    {
        return TailStep::claim(3, ir::ONLY_WITH_ALSO);
    }
    TailStep::Pass
});

tail_stage!(fn only_than(_input, _state, rest) {
    if let [dake, yori, tail @ ..] = rest
        && dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")
        && yori.is_surface(pos::CASE_PARTICLE, "より")
        && let Some(particle) = match tail {
            [] => Some(""),
            [p] if p.is_lemma(pos::BINDING_PARTICLE, "は") => Some("는"),
            [p] if p.is_surface(pos::BINDING_PARTICLE, "も") => Some("도"),
            _ => None,
        }
    {
        return TailStep::claim(2 + tail.len(), ir::only_than(particle));
    }
    TailStep::Pass
});

tail_stage!(fn than(input, state, rest) {
    if let [yori, tail @ ..] = rest
        && yori.is_lemma(pos::CASE_PARTICLE, "より")
        && (tail.is_empty()
            || matches!(
                tail,
                [p] if semantic_class::has_sym(p.surface.sym(), SemClass::MoWaSurface)
                    && p.is(pos::BINDING_PARTICLE)
            ))
    {
        let nominalized = state.cursor == 0
            && input.head_cform().is_some_and(CForm::is_stem_continuative);
        if matches!(tail, [p] if p.is_lemma(pos::BINDING_PARTICLE, "は"))
            && if state.cursor > 0 {
                input.tokens[state.cursor - 1].lemma.as_ref() == "言う"
            } else {
                input.content.last().is_some_and(|t| t.lemma.as_ref() == "言う")
            }
        {
            return TailStep::Pass;
        }
        let also = match tail {
            [p] => idiom_value(Idiom::YoriAlso, KeyKind::Surface, p.surface.as_ref())
                .map_or("", |row| row.korean),
            _ => "",
        };
        let kind = ir::than(also, nominalized);
        return TailStep::claim(1 + tail.len(), kind);
    }
    TailStep::Pass
});

fn nado_particle(input: &ChainInput<'_>, tail: &[Token]) -> Option<&'static str> {
    match tail {
        [] => Some(""),
        [p] if p.is_surface(pos::CASE_PARTICLE, "の") && input.ctx.next.head_is_nominal => Some("의"),
        [p] if p.is(pos::PARTICLE) => {
            idiom_value(Idiom::Nado, KeyKind::Surface, p.surface.as_ref()).map(|row| row.korean)
        }
        _ => None,
    }
}

tail_stage!(fn nado(input, _state, rest) {
    if let [nado, tail @ ..] = rest
        && nado.is_lemma(pos::ADVERBIAL_PARTICLE, "など")
    {
        if let Some(suffix) = nado_particle(input, tail) {
            return TailStep::claim(1 + tail.len(), ir::etc(suffix));
        }
    }
    TailStep::Pass
});

tail_stage!(fn ka_question(input, _state, rest) {
    if let [ka, tail @ ..] = rest
        && ka.is_lemma(pos::ADVERBIAL_PARTICLE, "か")
        && !ka.has_wave_dash()
    {
        let consumed = 1 + tail.len();
        match tail {
            [ni] if ni.is_surface(pos::CASE_PARTICLE, "に") => {
                return TailStep::claim(consumed, super::super::stage_hooks_l5c::indirect_dative_ending(input));
            }
            [nado, after @ ..]
                if nado.is_lemma(pos::ADVERBIAL_PARTICLE, "など")
                    && let Some(suffix) = nado_particle(input, after) =>
            {
                return TailStep::claim(consumed, ir::question_etc(suffix));
            }
            [nado, da]
                if nado.is_lemma(pos::ADVERBIAL_PARTICLE, "など")
                    && da.is(pos::AUX_VERB)
                    && da.has_bare_copula_spelling() =>
            {
                let polite = da.has_desu_lemma();
                return TailStep::claim_polite(consumed, ir::QUESTION_ETC_FINAL, polite);
            }
            _ => {}
        }
    }
    TailStep::Pass
});
