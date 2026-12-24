use super::*;
use super::super::stages::first_hit;
use jk_trans_rules_ir::generate_schema::{PronounDeCond, QuoteNextCond};

pub mod place;

#[derive(Clone, Copy)]
pub struct PronounDeProbe<'a> {
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
    head_token: &'a Token,
    function_tokens: &'a [Token],
    lemma: &'a str,
    sore_conjunctive: bool,
    sentence_lead: bool,
    after_wa: bool,
    predicate_follows: bool,
    humble: bool,
    request_follows: bool,
    are_concessive: bool,
}

fn is_de(t: &Token) -> bool {
    t.is_surface(pos::CASE_PARTICLE, "で")
}

fn is_ja(t: &Token) -> bool {
    t.is_lemma(pos::CASE_PARTICLE, "で") && t.has_ja_surface()
}

fn is_ja_aux(t: &Token) -> bool {
    (t.is_lemma(pos::AUX_VERB, "じゃ") || t.is_da_aux())
        && t.surface.as_ref() == "じゃ"
}

fn ends_in_imperative(verb_onward: &[Token]) -> bool {
    verb_onward
        .iter()
        .enumerate()
        .take_while(|(offset, t)| {
            *offset == 0 || t.is(pos::AUX_VERB) || t.is_te_de() || t.is(pos::VERB_NON_INDEPENDENT)
        })
        .last()
        .is_some_and(|(_, last)| last.form.is(JaForm::Imperative))
}

fn request_verb_follows(tokens: &[Token], span_end: usize) -> bool {
    let mut at = span_end;
    if tokens.get(at).is_some_and(|t| t.is(pos::COMMA)) {
        at += 1;
    }
    tokens.get(at).is_some_and(|v| {
        v.is(pos::VERB)
            && (semantic_class::has_sym(v.lemma.sym(), SemClass::KurauVerb)
                || ends_in_imperative(&tokens[at..])
                || (tokens.get(at + 1).is_some_and(|t| t.is_te_de())
                    && tokens.get(at + 2).is_none_or(|t| {
                        (is_punctuation(t) && !t.is(pos::COMMA))
                            || semantic_class::has_sym(t.lemma.sym(), SemClass::KudasaruGivingVerb)
                    })))
    })
}

fn concessive_adverb_follows(tokens: &[Token], span_end: usize) -> bool {
    tokens.get(span_end).is_some_and(|t| {
        semantic_class::has_sym(t.surface.sym(), SemClass::DegreeAdverbSurface)
    })
}

impl<'a> PronounDeProbe<'a> {
    fn new(
        tokens: &'a [Token],
        bunsetsu: &'a Bunsetsu,
        dictionary: &'a Dictionary,
        quote_next: QuoteNextContext<'a>,
    ) -> Option<Self> {
        let [head_token] = &tokens[bunsetsu.content.start..bunsetsu.content.end] else {
            return None;
        };
        if !(head_token.is(pos::PRONOUN) || head_token.surface.as_ref() == "ところ") {
            return None;
        }
        let function_tokens = bunsetsu.function(tokens);
        let at_clause_start =
            bunsetsu.content.start == 0 || tokens[bunsetsu.content.start - 1].is(pos::PERIOD);
        let sore_conjunctive = quote_next.is_comma() || (at_clause_start && quote_next.next_is_nominal());
        let sentence_lead =
            bunsetsu.content.start == 0 || is_punctuation(&tokens[bunsetsu.content.start - 1]);
        let after_wa = bunsetsu.span.start > 0
            && tokens[bunsetsu.span.start - 1].is_lemma(pos::BINDING_PARTICLE, "は");
        let predicate_follows = (!clause_ends_after(tokens, bunsetsu) || quote_next.is_comma())
            && !tokens
                .get(bunsetsu.span.end)
                .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::TariruVerb));
        Some(Self {
            tokens,
            bunsetsu,
            dictionary,
            quote_next,
            head_token,
            function_tokens,
            lemma: head_token.lemma.as_ref(),
            sore_conjunctive,
            sentence_lead,
            after_wa,
            predicate_follows,
            humble: head_token.mark.humble_pronoun,
            request_follows: request_verb_follows(tokens, bunsetsu.span.end),
            are_concessive: concessive_adverb_follows(tokens, bunsetsu.span.end),
        })
    }

    fn is_tokoro(&self) -> bool {
        self.head_token.surface.as_ref() == "ところ"
    }

    fn at_sentence_start(&self) -> bool {
        self.bunsetsu.content.start == 0
            || is_punctuation(&self.tokens[self.bunsetsu.content.start - 1])
    }

    fn head_words(&self) -> Vec<NominalWord> {
        translate_content_words(self.dictionary, std::slice::from_ref(self.head_token))
    }
}

pub(in crate::transfer::grammar::nominal_chain) fn nominal_pronoun_de(
    _origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> NominalStageStep {
    if let Some(chain) = formal_noun_de_fixed(tokens, bunsetsu, dictionary) {
        return NominalStageStep::decided(Some(chain));
    }
    let Some(probe) = PronounDeProbe::new(tokens, bunsetsu, dictionary, quote_next) else {
        return NominalStageStep::Pass;
    };
    first_hit!(|member| member(&probe);
        "FixedKorean" => try_fixed_korean,
        "SourceCopula" => try_source_copula,
        "TokorodeExplanation" => try_tokorode_explanation,
        "TokorodeDe" => try_tokorode_de,
        "TokoroJaLocative" => try_tokoro_ja_locative,
        "Nandaka" => try_nandaka,
    )
    .flatten()
    .map_or(NominalStageStep::Pass, |chain| NominalStageStep::decided(Some(chain)))
}

fn table_korean(p: &PronounDeProbe, tail: &[Token]) -> Option<&'static str> {
    crate::case_frame::lookup_pronoun_de(
        p.head_token,
        tail,
        |cond| pronoun_de_fact(p, cond),
        |cond| quote_next_fact(&p.quote_next, cond),
    )
}

fn source_copula_follows(p: &PronounDeProbe) -> bool {
    matches!(p.function_tokens, [kara, ..] if kara.is_surface(pos::CASE_PARTICLE, "から"))
        && super::super::head::copula_follows(p.tokens, p.bunsetsu.content.end + 1)
}

fn try_source_copula(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    if !source_copula_follows(p) {
        return None;
    }
    let korean = table_korean(p, &p.function_tokens[..1])?;
    let inflection = parse_copula_chain(
        p.tokens,
        p.bunsetsu.content.end + 1,
        p.bunsetsu,
        p.quote_next,
        false,
        false,
    )?;
    Some(NominalChainMatch {
        words: vec![NominalWord::plain(korean, "lex.pronoun_de")],
        tail: NominalTail::Copula(inflection),
        rule_id: "lex.pronoun_de",
        ..Default::default()
    })
}

fn try_fixed_korean(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    let korean = table_korean(p, p.function_tokens)
        .map(str::to_owned)
        .or_else(|| place_korean(p))?;
    Some(NominalChainMatch::fixed(korean, "lex.pronoun_de").with_effect(ChainEffect::PronounDe))
}

fn place_korean(p: &PronounDeProbe) -> Option<String> {
    let place = place::place_of(p.head_token)?;
    let locative = crate::hangul::josa(place.korean, "에서", "서");
    let suffix = crate::case_frame::lookup_place_de_tail(
        locative,
        place.series,
        p.function_tokens,
        |cond| quote_next_fact(&p.quote_next, cond),
    )?;
    Some([place.korean, locative, suffix].concat())
}

fn pronoun_de_fact(p: &PronounDeProbe, cond: PronounDeCond) -> bool {
    match cond {
        PronounDeCond::Humble => p.humble,
        PronounDeCond::RequestFollows => p.request_follows,
        PronounDeCond::AreConcessive => p.are_concessive,
        PronounDeCond::PredicateFollows => p.predicate_follows,
        PronounDeCond::AfterWa => p.after_wa,
        PronounDeCond::SentenceLead => p.sentence_lead,
        PronounDeCond::SoreConjunctive => p.sore_conjunctive,
        PronounDeCond::CopulaFollows => source_copula_follows(p),
        PronounDeCond::ClauseEndsAfter => clause_ends_after(p.tokens, p.bunsetsu),
        PronounDeCond::NonSymbolFollows => p
            .tokens
            .get(p.bunsetsu.span.end..)
            .is_some_and(|rest| rest.iter().any(|t| !t.is(pos::SUPPLEMENTARY_SYMBOL))),
    }
}

fn quote_next_fact(quote_next: &QuoteNextContext<'_>, cond: QuoteNextCond) -> bool {
    match cond {
        QuoteNextCond::IsComma => quote_next.is_comma(),
        QuoteNextCond::HeadIsNominal => quote_next.head_is_nominal,
        QuoteNextCond::NextIsNominal => quote_next.next_is_nominal(),
        QuoteNextCond::NextIsEvaluative => quote_next.next_is_evaluative(),
        QuoteNextCond::IsFinal => quote_next.is_final(),
        QuoteNextCond::EndsBare => quote_next.ends_bare(),
    }
}

fn try_tokorode_explanation(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    if p.is_tokoro()
        && let [de, na, ..] = p.function_tokens
        && is_de(de)
        && na.is_da_aux()
        && na.form.is_plain(JaForm::Adnominal)
        && p.at_sentence_start()
        && let Some(inflection) = parse_copula_chain(
            p.tokens,
            p.bunsetsu.content.end + 1,
            p.bunsetsu,
            p.quote_next,
            false,
            false,
        )
    {
        return Some(NominalChainMatch {
            words: vec![NominalWord::plain("그런데 말", "lex.tokorode")],
            tail: NominalTail::Copula(inflection),
            rule_id: "chain.tokorode_explanation",
            ..Default::default()
        });
    }
    None
}

fn try_tokorode_de(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    if p.is_tokoro()
        && let [de] = p.function_tokens
        && is_de(de)
    {
        if p.at_sentence_start() {
            return Some(NominalChainMatch::fixed("그런데", "lex.tokorode"));
        }
        if tokoro_locative_context(p.tokens, p.bunsetsu) {
            return Some(NominalChainMatch {
                words: p.head_words(),
                particles: vec![ParticleKind::Locative],
                rule_id: "chain.tokoro_de_locative",
                ..Default::default()
            });
        }
    }
    None
}

fn try_tokoro_ja_locative(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    if p.is_tokoro()
        && (matches!(p.function_tokens, [ja] if is_ja(ja) || is_ja_aux(ja))
            || matches!(p.function_tokens, [de, ha] if is_de(de) && ha.is_ha_particle()))
        && tokoro_locative_context(p.tokens, p.bunsetsu)
    {
        return Some(NominalChainMatch {
            words: p.head_words(),
            particles: vec![ParticleKind::TopicAt],
            rule_id: "chain.tokoro_ja_locative",
            ..Default::default()
        });
    }
    None
}

fn nandaka_blocked(p: &PronounDeProbe, rest: &[Token]) -> bool {
    let start = p.bunsetsu.content.start;
    let after_da_ka = start >= 2
        && p.tokens[start - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "か")
        && p.tokens[start - 2].is_da_aux();
    let before_know = rest.is_empty()
        && p.tokens.get(p.bunsetsu.function.end).is_some_and(|t| {
            t.is(pos::VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::UnderstandKnowVerb)
        });
    after_da_ka || before_know
}

fn try_nandaka(p: &PronounDeProbe) -> Option<NominalChainMatch> {
    if p.lemma == "何"
        && let [da, ka, rest @ ..] = p.function_tokens
        && da.is_da_aux()
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && (rest.is_empty() || matches!(rest, [ne] if ne.is_surface(pos::FINAL_PARTICLE, "ね")))
        && !nandaka_blocked(p, rest)
    {
        return Some(NominalChainMatch::fixed("왠지", "lex.nandaka"));
    }
    None
}
