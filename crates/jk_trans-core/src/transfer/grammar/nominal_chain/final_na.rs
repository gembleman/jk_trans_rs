use super::*;

const FINAL_NA_RULE: &str = "chain.final_na_exclamation";

#[derive(Clone, Copy, PartialEq, Eq)]
enum FinalNaReading {
    Exclamation,
    AfterDeictic,
    SentenceParticle,
    Unsettled,
}

fn is_bare_adnominal_na(function: &[Token]) -> bool {
    matches!(
        function,
        [na] if na.is_da_aux() && na.form.is_plain(JaForm::Adnominal)
    )
}

fn is_ellipsis(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && semantic_class::has_sym(token.surface.sym(), SemClass::EllipsisPeriodMark)
}

fn token_after<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    tokens.get(bunsetsu.span.end)
}

fn ends_at_clause_edge(next: Option<&Token>) -> bool {
    next.is_none_or(|token| {
        token.is(pos::PERIOD) || token.is(pos::BRACKET_CLOSE) || is_ellipsis(token)
    })
}

fn token_before<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    bunsetsu.span.start.checked_sub(1).map(|index| &tokens[index])
}

fn final_na_reading(tokens: &[Token], bunsetsu: &Bunsetsu, head: &Token) -> FinalNaReading {
    let before = token_before(tokens, bunsetsu);
    let after_genitive = before.is_some_and(|token| token.is(pos::CASE_PARTICLE));
    let shaped_head = head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::ADJECTIVAL_CAPABLE);
    if head.is(pos::AUX_STEM) || head.is(pos::SUFFIX) {
        FinalNaReading::Unsettled
    } else if before.is_some_and(Token::is_deictic_adnominal_lemma) {
        FinalNaReading::AfterDeictic
    } else if shaped_head && !after_genitive {
        FinalNaReading::Exclamation
    } else {
        FinalNaReading::SentenceParticle
    }
}

fn bare_adjective_stem(dictionary: &Dictionary, content: &[Token]) -> Option<Stem> {
    let [only] = content else {
        return None;
    };
    shaped_adjective_stem(dictionary, only)
}

fn is_plain_affirmative_present(inflection: &Inflection) -> bool {
    inflection.polarity == Polarity::Affirmative
        && inflection.tense == Tense::NonPast
        && inflection.ending.same_shape(FrameEnding::ADNOMINAL)
}

pub fn settle_final_na(
    chain: &mut NominalChainMatch,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) {
    let content = bunsetsu.content(tokens);
    let Some(head) = content.last() else {
        return;
    };
    if !is_bare_adnominal_na(bunsetsu.function(tokens))
        || !quote_next.is_final()
        || !ends_at_clause_edge(token_after(tokens, bunsetsu))
        || quote_next.sentence.wh_before
        || quote_next.is_question_punct()
        || quote_next.punct.punct_run_has_question
    {
        return;
    }
    let reading = final_na_reading(tokens, bunsetsu, head);
    let trailing_off = token_after(tokens, bunsetsu).is_some_and(is_ellipsis);
    let adverb_before = token_before(tokens, bunsetsu)
        .is_some_and(|token| token.is(pos::ADVERB) || token.is(pos::ADVERBIAL_PARTICLE));
    let adjective_ending = if trailing_off || adverb_before {
        FrameEnding::ADNOMINAL
    } else {
        FrameEnding::EXCLAMATIVE
    };
    match &mut chain.tail {
        NominalTail::Copula(inflection) if is_plain_affirmative_present(inflection) => {
            match reading {
                FinalNaReading::SentenceParticle if !trailing_off => {
                    inflection.replace_ending(FrameEnding::ASSERTIVE);
                }
                FinalNaReading::SentenceParticle | FinalNaReading::Unsettled => {}
                FinalNaReading::AfterDeictic => inflection.replace_ending(FrameEnding::NANTE),
                FinalNaReading::Exclamation => {
                    if let Some(stem) = bare_adjective_stem(dictionary, content) {
                        let adjective = Inflection::plain(adjective_ending, FINAL_NA_RULE);
                        *chain = NominalChainMatch::predicate(stem, adjective, FINAL_NA_RULE);
                    } else {
                        inflection.replace_ending(FrameEnding::NANTE);
                    }
                }
            }
        }
        NominalTail::Predicate(stem, inflection)
            if is_plain_affirmative_present(inflection)
                && stem.kind == PredKind::Descriptive
                && reading == FinalNaReading::Exclamation =>
        {
            inflection.replace_ending(adjective_ending);
        }
        _ => {}
    }
}
