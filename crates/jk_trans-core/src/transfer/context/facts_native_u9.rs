use super::facts::{ContextSegNative, FactData, NanteSkipTargetScanReads};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::boundary::TokenCue;

const OMOU_TARA_SCAN_SEGMENTS: usize = 16;

pub fn is_quote_break(tokens: &[Token], origins: Origins, segment: &Bunsetsu) -> bool {
    segment.kind == BunsetsuKind::Symbol && origins.segment_cue(tokens, segment, TokenCue::QuoteBreak)
}

pub fn is_consumed_blank(tokens: &[Token], origins: Origins, segment: &Bunsetsu) -> bool {
    origins.segment_cue(tokens, segment, TokenCue::MovedBlank)
}

pub fn to_without_cue(tokens: &[Token], segments: &[Bunsetsu], next_index: usize) -> bool {
    next_index
        .checked_sub(1)
        .map(|prev| &segments[prev])
        .is_some_and(|prev| {
            prev.kind == BunsetsuKind::Predicate
                && !prev.span.is_empty()
                && grammar::predicate_chain::is_to_particle(&tokens[prev.span.end - 1])
                && !grammar::predicate_chain::quote_cue_before_to(&tokens[prev.span.start..prev.span.end])
        })
}

pub fn to_after_passive(tokens: &[Token], segments: &[Bunsetsu], next_index: usize) -> bool {
    next_index
        .checked_sub(1)
        .map(|prev| &segments[prev])
        .is_some_and(|prev| {
            !prev.span.is_empty()
                && prev.span.end >= prev.span.start + 2
                && tokens[prev.span.end - 2].is_passive_aux()
                && prev.span.end >= prev.span.start + 3
                && tokens[prev.span.end - 3].lemma.as_ref() == "言う"
        })
}

pub fn nante_verb_segment(
    tokens: &[Token],
    segments: &[Bunsetsu],
    next_index: usize,
    skip: usize,
    segment: &Bunsetsu,
) -> bool {
    let content = segment.content(tokens);
    let function = segment.function(tokens);
    content.first().is_some_and(|head| head.is(pos::VERB)
    && !semantic_class::has_exact_lemma(head, SemClass::Ctxu9FeelVerbLemma)
    && (!function.is_empty()
        || head.form.is(JaForm::Terminal)
        || head.form.is(JaForm::Adnominal)))
    && !function.iter().any(|token| token.is(pos::SUFFIX)
        || token.surface.as_ref() == "より")
    && !segments.get(skip + 1).is_some_and(|next| {
        next.kind == BunsetsuKind::Nominal
            && next.content(tokens).first().is_some_and(|head| {
                semantic_class::has_exact_lemma(head, SemClass::Ctxu9BoundNounLemma)
                    || (function.is_empty()
                        && semantic_class::has_sym(head.surface.sym(), SemClass::SiblingNoun))
            })
    })
    && !(content.first().is_some_and(|head| head.is_say_verb())
        && matches!(function, [te] if te.is_te_de())
        && segments[next_index..skip].iter().any(|adverb| {
            adverb.kind == BunsetsuKind::Adverbial
                && adverb.content(tokens).first().is_some_and(|head| {
                    semantic_class::has_exact_lemma(head, SemClass::Ctxu9ClearAdverbLemma)
                })
        }))
    && !(content.first().is_some_and(|head| head.is_lemma(pos::VERB, "考える"))
        && function.last().is_some_and(|token| {
            semantic_class::has_sym(token.surface.sym(), SemClass::Ctxu9KangaeruTailSurface)
        }))
}

pub fn omou_tara_discovery(
    tokens: &[Token],
    segments: &[Bunsetsu],
    next_index: usize,
    symbols: &[SymbolMask],
) -> bool {
    let scanned = segments.iter().zip(symbols).skip(next_index + 1).take(OMOU_TARA_SCAN_SEGMENTS);
    for (segment, mask) in scanned {
        if mask.intersects(SymbolMask::HAS_SENTENCE_END) {
            return true;
        }
        let span = &tokens[segment.span.start..segment.span.end];
        let rejected = with_joined_surface(span, |text| text.contains("大間違"))
            || span.iter().any(|token| {
                token.form.is(JaForm::Imperative)
                    || semantic_class::has_exact_lemma(token, SemClass::Ctxu9HonorificLemma)
            });
        if rejected {
            return false;
        }
    }
    true
}

fn content_first<'a>(env: &FactData<'a>, segment: &Bunsetsu) -> Option<&'a Token> {
    (!segment.content.is_empty())
        .then(|| &env.tokens[segment.content.start])
        .or_else(|| event_stand_in(env.origins, segment))
}

fn wonder_skippable(env: &FactData, segment: &Bunsetsu, at: usize) -> bool {
    !segment.span.is_empty()
        && match segment.kind {
            BunsetsuKind::Symbol => !env.symbols[at].intersects(SymbolMask::SENTENCE_END_OR_DOT),
            BunsetsuKind::Nominal => {
                segment.function(env.tokens).is_empty()
                    && env.tokens[segment.span.start..segment.span.end]
                        .iter()
                        .all(|view| view.surface.chars().all(|c| c.is_ascii_alphabetic()))
            }
            _ => false,
        }
}

pub(super) fn nante_break_crossed(reads: &NanteSkipTargetScanReads, at: usize) -> bool {
    let skip = reads.nante_skip_target(at).unwrap_or(reads.segments.len());
    reads.segments[at..skip].iter().any(|segment| {
        is_quote_break(reads.tokens, reads.origins, segment)
            && !reads.origins.segment_span_cue(reads.tokens, segment, TokenCue::Vacant)
    })
}

pub(super) fn nante_verb_after_break(reads: &NanteSkipTargetScanReads, at: usize) -> bool {
    let (tokens, segments) = (reads.tokens, reads.segments);
    let verb_at = |skip: usize| nante_verb_segment(tokens, segments, at, skip, &segments[skip]);
    reads.nante_skip_target(at).is_some_and(verb_at)
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let (tokens, segments, origins) = (env.tokens, env.segments, env.origins);
    let segment = &segments[at];
    let (content, function) = (segment.content(tokens), segment.function(tokens));
    match native {
        ContextSegNative::QuoteBreakSegment => is_quote_break(tokens, origins, segment),
        ContextSegNative::QuoteReportVerbHead => content.first().is_some_and(|verb| {
            verb.is(pos::VERB)
                && semantic_class::has_exact_lemma(verb, SemClass::Ctxu9QuoteReportVerbLemma)
        }),
        ContextSegNative::ConsumedBlankSegment => is_consumed_blank(tokens, origins, segment),
        ContextSegNative::StutterSegment => {
            segment.kind == BunsetsuKind::Symbol && origins.segment_cue(tokens, segment, TokenCue::Stutter)
        }
        ContextSegNative::EffectiveNominalSegment => segment.content_kind == BunsetsuKind::Nominal,
        ContextSegNative::EffectivePredicateSegment => segment.content_kind == BunsetsuKind::Predicate,
        ContextSegNative::ToWithoutCueBefore => to_without_cue(tokens, segments, at),
        ContextSegNative::ToAfterPassiveBefore => to_after_passive(tokens, segments, at),
        ContextSegNative::TteVerbLicensed => quote_verb_licenses_tte(content),
        ContextSegNative::TteVerbNeedsCue => grammar::predicate_chain::quote_verb_needs_cue(content),
        ContextSegNative::ContentFirstLemmaUntaggedKiku => {
            content.first().is_some_and(|verb| verb.lemma_untagged() == "聞く")
        }
        ContextSegNative::NominalCopulaVerbLicensed => {
            grammar::predicate_chain::quote_verb_licenses_nominal_copula(content, function)
        }
        ContextSegNative::NanteQuoteContent => grammar::predicate_chain::nante_quote_verb_content(content),
        ContextSegNative::NanteAskContent => grammar::predicate_chain::nante_ask_verb_content(content),
        ContextSegNative::NanteThoughtHead => {
            content.first().is_some_and(grammar::predicate_chain::nante_thought_verb)
        }
        ContextSegNative::NanteFunctionNegation => grammar::predicate_chain::function_has_negation(function),
        ContextSegNative::FunctionHasPotential => grammar::predicate_chain::function_has_potential(function),
        ContextSegNative::WonderSkippable => wonder_skippable(env, segment, at),
        ContextSegNative::WonderFollowHead => content
            .first()
            .is_some_and(|verb| semantic_class::has_sym(verb.lemma.untagged_sym(), SemClass::WonderFollow)),
        ContextSegNative::OmouTaraDiscoveryScan => omou_tara_discovery(tokens, segments, at, env.symbols),
        ContextSegNative::WhPronounHead => content_first(env, segment)
            .is_some_and(|token| {
                semantic_class::has_text(&token.surface, SemClass::WhPronounHeadSurface)
            }),
        ContextSegNative::FunctionFirstIsDarou => {
            function.first().is_some_and(Token::is_copula_volitional)
        }
        ContextSegNative::ContentFirstIsKukuruKamaeru => content_first(env, segment)
            .is_some_and(|token| {
                semantic_class::has_text(token.lemma.text(), SemClass::KukuruKamaeruVerb)
            }),
        ContextSegNative::ContentFirstQuoteVerbDarou => content_first(env, segment)
            .is_some_and(|token| semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbDarou)),
        ContextSegNative::ContentFirstLemmaIsSay => {
            content_first(env, segment).is_some_and(|token| token.lemma.as_ref() == "言う")
        }
        ContextSegNative::DarouGuessCueHere => {
            grammar::darou_cue(tokens, segment.span.end) == Some(grammar::GuessCue::Prediction)
        }
        ContextSegNative::DarouAssessmentCueHere => {
            grammar::darou_cue(tokens, segment.span.end) == Some(grammar::GuessCue::Assessment)
        }
        ContextSegNative::GuessAdverbBeforeEnd => grammar::guess_adverb_before_end(tokens, segment.span.end),
        _ => unreachable!("not a u9 native"),
    }
}
