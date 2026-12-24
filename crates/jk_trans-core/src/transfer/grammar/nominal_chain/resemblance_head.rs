use crate::transfer::grammar::adverbial_frame::{
    Governor, GovernorFacts, HostContent, HostForm, YouHead, YouHost, you_ni_host_form,
};
use super::*;
use super::stages::first_hit;

#[derive(Clone, Copy)]
pub struct ResemblanceHeadProbe<'a> {
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
}

pub(super) fn nominal_resemblance(
    _origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> NominalStageStep {
    let probe = ResemblanceHeadProbe { tokens, bunsetsu, dictionary, quote_next };
    first_hit!(|member| member(&probe);
        "RashiiEvidential" => try_rashii_evidential,
        "RashikiAdnominal" => try_rashiki_adnominal,
        "RashiiSuffix" => try_rashii_suffix,
        "ConstructionResemblance" => try_construction_resemblance,
        "MitaiOrphan" => try_mitai_orphan,
        "YouNiShika" => try_you_ni_shika,
        "YouAfterLimitedPredicate" => try_you_after_limited_predicate,
        "YouAfterPredicate" => try_you_after_predicate,
        "UchiNi" => try_uchi_ni,
    )
    .unwrap_or(NominalStageStep::Pass)
}

impl<'a> ResemblanceHeadProbe<'a> {
    fn content(&self) -> &'a [Token] {
        &self.tokens[self.bunsetsu.content.start..self.bunsetsu.content.end]
    }

    fn single_content(&self) -> Option<&'a Token> {
        match self.content() {
            [only] => Some(only),
            _ => None,
        }
    }

    fn joined_noun(&self) -> Option<String> {
        let words = translate_content_words(self.dictionary, self.bunsetsu.content(self.tokens));
        join_nominal_words(&words)
    }

    fn host_reading(&self) -> YouHost {
        self.quote_next
            .host
            .and_then(|host| YouHost::of_host(self.tokens, host))
            .unwrap_or_default()
    }
}

fn plain_verb_reading(host: YouHost) -> YouHost {
    YouHost { content: HostContent::Verb, negative: false, polite: false, ..host }
}

fn decide(chain: NominalChainMatch) -> NominalStageStep {
    NominalStageStep::decided(Some(chain))
}

fn evidential_rashii_stem(
    p: &ResemblanceHeadProbe,
    last: &Token,
    noun: &str,
    past: bool,
) -> RashiiStem {
    let ResemblanceHeadProbe { tokens, bunsetsu, dictionary, .. } = *p;
    let content = bunsetsu.content(tokens);
    let shaped = match content {
        [only]
            if only.is(pos::ADJECTIVAL_NOUN_GENERAL)
                || only.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE) =>
        {
            shaped_adnominal_text(dictionary, only)
        }
        _ => None,
    };
    let head_surface = joined_surface(content);
    if past {
        let copula_past = format!("{}던 것 같", crate::hangul::copula_past_stem(noun));
        RashiiStem::new(format!("{noun}{copula_past}"), RashiiShape::Past)
    } else if last.is_lemma(pos::ADJECTIVAL_NOUN_GENERAL, "嫌") && !bunsetsu.function(tokens).is_empty()
    {
        RashiiStem::new("야하".to_owned(), RashiiShape::Yaha)
    } else if let Some(stem) =
        lexical_rashii_stem(content, noun).filter(|_| !concludes_modified_noun(tokens, bunsetsu))
    {
        let prefix = match content {
            [init @ .., _] if !init.is_empty() => {
                join_nominal_words(&translate_content_words(dictionary, init))
                    .map(|p| format!("{p} "))
                    .unwrap_or_default()
            }
            _ => String::new(),
        };
        if matches!(stem.shape, RashiiShape::Dap { .. }) {
            stem
        } else {
            RashiiStem::new(format!("{prefix}{}", stem.text), stem.shape)
        }
    } else if let Some(clause) = honorific_host_clause(content) {
        RashiiStem::new(format!("{clause} 같"), RashiiShape::ShapedAdnominal)
    } else if let Some(adnominal) = shaped {
        RashiiStem::new(format!("{adnominal} 것 같"), RashiiShape::ShapedAdnominal)
    } else if is_person_name_title_or_pronoun_head(
        content,
        bunsetsu.span.start.checked_sub(1).map(|i| &tokens[i]),
    ) && !has_person_subject_before(tokens, bunsetsu.span.start, &head_surface)
    {
        RashiiStem::dap(noun)
    } else {
        RashiiStem::inferential(noun)
    }
}

fn concludes_modified_noun(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let is_modified = bunsetsu.span.start.checked_sub(1).is_some_and(|at| {
        let before = &tokens[at];
        before.is_surface(pos::CASE_PARTICLE, "の")
            || (before.is_da_aux() && before.form.is_plain(JaForm::Adnominal))
    });
    is_modified
        && matches!(bunsetsu.function(tokens), [rashii, ..] if rashii.form.is_plain(JaForm::Terminal))
}

fn try_rashii_evidential(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, quote_next, .. } = *p;
    if let Some((rest_start, past)) = rashii_rest_start(tokens, bunsetsu)
        && let Some(last) = bunsetsu.content(tokens).last()
        && (last.is(pos::NOUN)
            || last.is(pos::PRONOUN)
            || last.is(pos::SUFFIX_NOMINAL)
            || last.is(pos::ADJECTIVAL_NOUN_GENERAL))
        && let Some(noun) = p.joined_noun()
    {
        let stem = evidential_rashii_stem(p, last, &noun, past);
        return NominalStageStep::decided(interpret_rashii(
            tokens, bunsetsu, stem, rest_start, quote_next,
        ));
    }
    NominalStageStep::Pass
}

fn try_rashiki_adnominal(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, .. } = *p;
    if let [rashiki] = bunsetsu.function(tokens)
        && rashiki.surface.as_ref() == "らしき"
        && let Some(last) = bunsetsu.content(tokens).last()
        && (rashiki.is_lemma(pos::AUX_VERB, "らしい")
            || (rashiki.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい") && last.is(pos::SUFFIX_NOMINAL)))
        && (last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::SUFFIX_NOMINAL))
        && let Some(noun) = p.joined_noun()
    {
        return decide(NominalChainMatch::fixed(
            format!("{noun}인 듯한"),
            "chain.rashiki_adnominal",
        ));
    }
    NominalStageStep::Pass
}

fn try_rashii_suffix(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, .. } = *p;
    if let [suffix] = bunsetsu.function(tokens)
        && (suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい")
            || suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "たらしい"))
        && let Some(last) = bunsetsu.content(tokens).last()
        && (last.is(pos::NOUN)
            || last.is(pos::PRONOUN)
            || last.is(pos::SUFFIX_NOMINAL)
            || (suffix.lemma.as_ref() == "らしい" && last.is(pos::SYMBOL_CHARACTER))
            || last.is_lemma(pos::ADJECTIVAL_NOUN_GENERAL, "嫌")
            || (suffix.lemma.as_ref() == "たらしい" && last.is(pos::ADJECTIVAL_NOUN)))
        && let Some(ending) = match suffix.form {
            CForm::ADNOMINAL_GENERAL => Some(FrameEnding::ADNOMINAL),
            CForm::TERMINAL_GENERAL => Some(FrameEnding::DECLARATIVE),
            CForm::CONTINUATIVE_GENERAL => Some(FrameEnding::ADVERBIAL),
            CForm::VOLITIONAL_GENERAL => Some(FrameEnding::GUESS_FINAL),
            CForm::IMPERATIVE_GENERAL => Some(FrameEnding::IMPERATIVE),
            _ => None,
        }
        && let Some(noun) = p.joined_noun()
    {
        let stem = if suffix.lemma.as_ref() == "たらしい" {
            match tarashii_stem(last, &noun) {
                Some(stem) => stem,
                None => return NominalStageStep::Decide(None),
            }
        } else {
            match last.lemma.as_ref() {
                "嫌" => "야하".to_owned(),
                "女性" => format!("{noun}스럽"),
                _ => suffix_rashii_stem(bunsetsu.content(tokens), &noun),
            }
        };
        return decide(NominalChainMatch::predicate(
            Stem::lexical(stem, PredKind::Descriptive),
            Inflection::plain(ending, "chain.rashii_suffix"),
            "chain.rashii_suffix",
        ));
    }
    NominalStageStep::Pass
}

fn try_construction_resemblance(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, dictionary, quote_next } = *p;
    match bunsetsu.own_op() {
        Some(ConstructionOp::Resemblance { kind: ResemblanceKind::NoYou }) => {
            NominalStageStep::decided(interpret_resemblance_no(
                tokens, bunsetsu, dictionary, quote_next,
            ))
        }
        Some(ConstructionOp::Resemblance { kind: ResemblanceKind::Mitai }) => {
            NominalStageStep::decided(interpret_resemblance_mitai(
                tokens, bunsetsu, dictionary, quote_next,
            ))
        }
        _ => NominalStageStep::Pass,
    }
}

fn try_mitai_orphan(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, quote_next, .. } = *p;
    let follows_te = bunsetsu.content.start > 0
        && tokens[bunsetsu.content.start - 1].is_surface(pos::CONJUNCTIVE_PARTICLE, "て");
    if let Some(only) = p.single_content()
        && only.is_mitai_stem()
        && !follows_te
    {
        return NominalStageStep::decided(interpret_resemblance_orphan(tokens, bunsetsu, quote_next));
    }
    NominalStageStep::Pass
}

fn try_you_after_limited_predicate(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, quote_next, .. } = *p;
    let stands_alone = p.single_content().is_some_and(|only| {
        only.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様") && only.surface.as_ref() == "よう"
    });
    let limited_predicate = matches!(
        &tokens[..bunsetsu.content.start],
        [.., host, limit, no]
            if no.is_surface(pos::CASE_PARTICLE, "の")
                && limit.is(pos::ADVERBIAL_PARTICLE)
                && matches!(limit.lemma_base(), "だけ" | "のみ" | "ばかり")
                && host.ends_predicate_clause()
    );
    if stands_alone && limited_predicate {
        return NominalStageStep::decided(interpret_resemblance_orphan(tokens, bunsetsu, quote_next));
    }
    NominalStageStep::Pass
}

fn try_you_ni_shika(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, .. } = *p;
    if let Some(only) = p.single_content()
        && only.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
        && only.surface.as_ref() == "よう"
        && bunsetsu.content.start > 0
        && matches!(
            bunsetsu.function(tokens),
            [ni, shika]
                if ni.is_da_aux()
                    && ni.form == CForm::CONTINUATIVE_NI
                    && shika.is_surface(pos::ADVERBIAL_PARTICLE, "しか")
        )
        && tokens.get(bunsetsu.span.end).is_some_and(|verb| {
            verb.has_perceive_lemma() || verb.lemma.as_ref() == "取れる"
        })
    {
        return decide(NominalChainMatch::fixed("것으로밖에", "chain.you_ni_shika"));
    }
    NominalStageStep::Pass
}

fn orphan_you_ni_host_form(p: &ResemblanceHeadProbe, host: YouHost) -> Option<HostForm> {
    let perceives = p.tokens.get(p.bunsetsu.span.end).is_some_and(Token::has_perceive_lemma);
    let governor = Governor::reading(&p.quote_next, GovernorFacts { perceives, ..Default::default() });
    you_ni_host_form(plain_verb_reading(host), governor, YouHead::SEPARATE_NI)
}

fn try_you_after_predicate(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, quote_next, .. } = *p;
    if let Some(only) = p.single_content()
        && only.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "様")
        && only.surface.as_ref() == "よう"
        && bunsetsu.content.start > 0
        && let previous = &tokens[bunsetsu.content.start - 1]
        && previous.ends_predicate_clause()
    {
        let host = p.host_reading();
        let after_ta = host.past;
        let adverbial_ni = matches!(
            bunsetsu.function(tokens),
            [ni, ..] if ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI
        );
        let closes_sentence = tokens
            .get(bunsetsu.span.end)
            .is_none_or(|next| next.is_sentence_break_mark() || next.is(pos::BRACKET_CLOSE));
        let bare_purpose = bunsetsu.function(tokens).is_empty() && !closes_sentence;
        let keeps_stem = if adverbial_ni {
            orphan_you_ni_host_form(p, host) != Some(HostForm::Adnominal)
        } else {
            !after_ta && bare_purpose
        };
        if keeps_stem {
            return NominalStageStep::Pass;
        }
        let past_shaped_tail = after_ta
            && (matches!(
                bunsetsu.function(tokens),
                [na, no, ..]
                    if na.is_da_aux()
                        && na.form.is_plain(JaForm::Adnominal)
                        && no.is(pos::NOMINALIZING_PARTICLE)
            ) || matches!(
                bunsetsu.function(tokens),
                [desu] if desu.is_copula(CopulaForm::Polite)
            ));
        let orphan = interpret_resemblance_orphan(tokens, bunsetsu, quote_next);
        if past_shaped_tail || orphan.is_some() {
            return NominalStageStep::decided(orphan);
        }
    }
    NominalStageStep::Pass
}

fn uchi_ni_text(tokens: &[Token], bunsetsu: &Bunsetsu, previous: &Token) -> &'static str {
    if previous.is(pos::ADJECTIVE) {
        return "때";
    }
    if !previous.is_lemma(pos::AUX_VERB, "ない") {
        return "동안에";
    }
    let verb = bunsetsu.content.start.checked_sub(2).map(|at| &tokens[at]);
    if verb.is_some_and(|verb| {
        verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::KnowledgeShiruVerb)
    }) {
        "사이에"
    } else {
        "전에"
    }
}

fn try_uchi_ni(p: &ResemblanceHeadProbe) -> NominalStageStep {
    let ResemblanceHeadProbe { tokens, bunsetsu, .. } = *p;
    if bunsetsu.content.start > 0
        && let Some(only_content) = p.single_content()
        && only_content.is_lemma(pos::NOUN, "内")
        && let [ni] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && let previous = &tokens[bunsetsu.content.start - 1]
        && (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
        && previous.form.is_plain(JaForm::Adnominal)
    {
        let text = uchi_ni_text(tokens, bunsetsu, previous);
        return decide(NominalChainMatch::fixed(text, "lex.uchi_ni"));
    }
    NominalStageStep::Pass
}
