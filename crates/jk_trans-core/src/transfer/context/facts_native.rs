use super::facts::{
    AtCommaFactReads, ContextEnumNative, ContextSegNative, ContextTokGuard, FactData, FactEnv,
    NanteSkipTargetScanReads, ReadingEnumNatives, ReadingSegNatives, SoftBreakAfterFactReads,
    reading_enum_native, reading_seg_native,
};
use super::symbol_mask::SymbolMask;
use super::*;

const LENGTHENING_CHARS: &str = "ー〜~";
const LIGHT_VERB_LEMMA: &str = "為る";

pub(super) fn token_guard(guard: ContextTokGuard, token: &Token) -> bool {
    match guard {
        ContextTokGuard::FormEndsClause => token.form.function.ends_clause(),
        ContextTokGuard::ClauseBoundary
        | ContextTokGuard::SentenceEnd
        | ContextTokGuard::DativePersonal
        | ContextTokGuard::PersonNoun
        | ContextTokGuard::DirectedObjectNoun
        | ContextTokGuard::RareruConditionMarker
        | ContextTokGuard::RareruMeansDemonstrative
        | ContextTokGuard::RareruColloquialQuote
        | ContextTokGuard::HonoredTitle
        | ContextTokGuard::FirstPersonSubject
        | ContextTokGuard::PersonHead
        | ContextTokGuard::InvitationCue => super::facts_native_u11::token_guard(guard, token),
    }
}

enum ReadingBodies {}

impl ReadingSegNatives for ReadingBodies {
    fn nante_break_crossed_here(reads: &NanteSkipTargetScanReads<'_, '_>, at: usize) -> bool {
        super::facts_native_u9::nante_break_crossed(reads, at)
    }

    fn nante_verb_after_break(reads: &NanteSkipTargetScanReads<'_, '_>, at: usize) -> bool {
        super::facts_native_u9::nante_verb_after_break(reads, at)
    }

    fn soft_break_repeats_head(reads: &SoftBreakAfterFactReads<'_, '_>, at: usize) -> bool {
        super::facts_native_u10::repeats_head_at(reads, at)
    }
}

impl ReadingEnumNatives for ReadingBodies {
    fn tame_role_value(reads: &AtCommaFactReads<'_, '_>, at: usize) -> u8 {
        super::facts_native_u14::tame_role_value(reads, at)
    }
}

pub(super) fn enum_native(native: ContextEnumNative, env: &FactEnv, at: usize) -> u8 {
    reading_enum_native::<ReadingBodies>(native, env, at)
        .unwrap_or_else(|| pure_enum_native(native, env.data(), at))
}

fn pure_enum_native(native: ContextEnumNative, env: &FactData, at: usize) -> u8 {
    match native {
        ContextEnumNative::SoftBreakMoodOf => super::facts_native_u10::enum_native(native, env, at),
        ContextEnumNative::KaChoiceRole => super::ka_choice::enum_native(native, env, at),
        ContextEnumNative::DeMoRoleValue
        | ContextEnumNative::LexRoleValue
        | ContextEnumNative::TooriKindValue
        | ContextEnumNative::DouKaSuruKindValue
        | ContextEnumNative::SonnaKotoKindValue
        | ContextEnumNative::NyanNounKindValue => super::facts_native_u14::enum_native(native, env, at),
        other => super::facts_native_u8::enum_native_u8(other, env, at),
    }
}

pub fn ends_with_nakya_span(tokens: &[Token], function: &NormalizedSpan) -> bool {
    (function.start..function.end).any(|start| {
        let host = start.checked_sub(1).map(|before| &tokens[before]);
        grammar::nakya_nakucha_len(&tokens[start..function.end], host) == Some(function.end - start)
    })
}

fn last_content_lemma_equals_prev_linker_host(env: &FactData, at: usize) -> bool {
    let Some(previous) = at.checked_sub(1).and_then(|before| env.segments.get(before)) else {
        return false;
    };
    let current = &env.segments[at];
    if current.content.is_empty() || previous.content.is_empty() || previous.function.is_empty() {
        return false;
    }
    let linker_host = &env.tokens[previous.function.end - 2];
    env.tokens[current.content.end - 1].lemma.as_ref() == linker_host.lemma.as_ref()
}

fn content_lemma_back<'a>(tokens: &'a [Token], segment: &Bunsetsu, back: usize) -> Option<&'a str> {
    let index = segment.content.end.checked_sub(back + 1)?;
    if index < segment.content.start {
        return None;
    }
    Some(tokens[index].lemma.as_ref())
}

fn content_lemma_equals_prev_content(env: &FactData, at: usize) -> bool {
    at.checked_sub(1).is_some_and(|before| content_lemma_repeats(env, before, at))
}

pub fn affirmed_lemma_repeat(env: &FactData, previous_at: usize, at: usize) -> bool {
    content_lemma_repeats(env, previous_at, at)
        && env.segments.get(at).is_some_and(|follower| {
            !crate::transfer::grammar::predicate_chain::segment_has_negation(&env.tokens[follower.span.start..follower.span.end])
        })
}

pub fn content_lemma_repeats(env: &FactData, previous_at: usize, at: usize) -> bool {
    let (Some(previous), Some(current)) = (env.segments.get(previous_at), env.segments.get(at)) else {
        return false;
    };
    if previous.kind != BunsetsuKind::Predicate || current.kind != BunsetsuKind::Predicate {
        return false;
    }
    let tokens = env.tokens;
    let (Some(prev_last), Some(cur_last)) =
        (content_lemma_back(tokens, previous, 0), content_lemma_back(tokens, current, 0))
    else {
        return false;
    };
    if prev_last != cur_last {
        return false;
    }
    if cur_last != LIGHT_VERB_LEMMA {
        return true;
    }
    let cur_before = content_lemma_back(tokens, current, 1);
    cur_before.is_none() || content_lemma_back(tokens, previous, 1) == cur_before
}

fn closing_bracket_only(env: &FactData, segment: &Bunsetsu, at: usize) -> bool {
    is_event_bracket_boundary(env.origins, segment, true)
        .unwrap_or_else(|| {
            !segment.span.is_empty() && env.symbols[at].contains(SymbolMask::ONLY_CLOSING_BRACKETS)
        })
}

fn bracket_boundary(env: &FactData, segment: &Bunsetsu, at: usize) -> bool {
    is_event_bracket_boundary(env.origins, segment, false)
        .unwrap_or_else(|| !segment.span.is_empty() && env.symbols[at].contains(SymbolMask::ONLY_BRACKETS))
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactEnv, at: usize) -> bool {
    reading_seg_native::<ReadingBodies>(native, env, at)
        .unwrap_or_else(|| pure_segment_native(native, env.data(), at))
}

fn pure_segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let segment = &env.segments[at];
    let (tokens, mask) = (env.tokens, env.symbols[at]);
    match native {
        ContextSegNative::IsMoClosedPredicate => bunsetsu::is_mo_closed_predicate(tokens, segment),
        ContextSegNative::FunctionEndsNakya => ends_with_nakya_span(tokens, &segment.function),
        ContextSegNative::SpanHasVolitionalForm => tokens[segment.span.start..segment.span.end]
            .iter()
            .any(|token| token.form.is(JaForm::Volitional)),
        ContextSegNative::LastContentLemmaEqualsPrevLinkerHost => {
            last_content_lemma_equals_prev_linker_host(env, at)
        }
        ContextSegNative::ContentLemmaEqualsPrevContent => {
            content_lemma_equals_prev_content(env, at)
        }
        ContextSegNative::AffirmedLemmaRepeatFollows => affirmed_lemma_repeat(env, at, at + 1),
        ContextSegNative::SymbolHasAsciiQuestion => mask.intersects(SymbolMask::HAS_QUESTION),
        ContextSegNative::SymbolCommaSpan => is_comma_span(tokens, &segment.span),
        ContextSegNative::SymbolClosingBracketOnly => closing_bracket_only(env, segment, at),
        ContextSegNative::SymbolHasExclaim => mask.intersects(SymbolMask::HAS_EXCLAIM),
        ContextSegNative::SymbolHasEmphasis => mask.intersects(SymbolMask::HAS_EMPHASIS),
        ContextSegNative::SymbolHasIdeographicPeriod => mask.intersects(SymbolMask::HAS_IDEOGRAPHIC_PERIOD),
        ContextSegNative::SymbolBracketBoundary => bracket_boundary(env, segment, at),
        ContextSegNative::SymbolLengthened => {
            env.origins.symbol_surface(tokens, segment).chars().all(|c| LENGTHENING_CHARS.contains(c))
        }
        ContextSegNative::RuleIsRenyouNoun => segment.rule_id == SegRule::RenyouNoun,
        ContextSegNative::SegmentHasEvent => segment.event().is_some(),
        ContextSegNative::RepeatedPredicateFollows => env
            .segments
            .get(at + 1)
            .is_some_and(|first| is_repeated_predicate(tokens, segment, first)),
        ContextSegNative::CommaTeYo => sentence_final_by(tokens, env.segments, at, comma_te_yo),
        ContextSegNative::CommaTeNe => sentence_final_by(tokens, env.segments, at, comma_te_ne),
        ContextSegNative::CommaVocativeNominal => sentence_final_by(tokens, env.segments, at, comma_vocative_nominal),
        ContextSegNative::FinalParticleBeforeNominal => {
            sentence_final_by(tokens, env.segments, at, final_particle_before_nominal)
        }
        ContextSegNative::TeBeforeVocative => sentence_final_by(tokens, env.segments, at, te_before_vocative),
        ContextSegNative::TeParticleNewClause => sentence_final_by(tokens, env.segments, at, te_particle_new_clause),
        ContextSegNative::FinalBeforeTerminalPunctuation => {
            sentence_final_by(tokens, env.segments, at, final_before_terminal_punctuation)
        }
        ContextSegNative::FirstTokenIsInterrogative => {
            tokens.get(segment.span.start).is_some_and(grammar::is_interrogative_word)
        }
        native @ (
            ContextSegNative::SymbolSentenceEnd
            | ContextSegNative::SymbolTerminalPunct
            | ContextSegNative::SymbolVacant
            | ContextSegNative::SayVerbContent
            | ContextSegNative::NegativeFeelingContent
            | ContextSegNative::YoruDependsHead
            | ContextSegNative::TokaSegment
            | ContextSegNative::SpanHasPassiveAux
            | ContextSegNative::FunctionHasCopula
            | ContextSegNative::SkippableFunction
            | ContextSegNative::DemonstrativeOrAdnominal
            | ContextSegNative::PredicateIsMoveVerb
            | ContextSegNative::DestinationParticleFunction
            | ContextSegNative::DestinationPassFunction
            | ContextSegNative::ClassHitKotoFrequency
            | ContextSegNative::ClassHitKotoNegAdverb
            | ContextSegNative::ClassHitKotoOften
            | ContextSegNative::ClassHitForcedManner
            | ContextSegNative::AdjectiveAdverbialPredicate
            | ContextSegNative::ReceiverBlockingParticle
            | ContextSegNative::TeMorauReceiverPredicate
            | ContextSegNative::MorauListenerPredicate
            | ContextSegNative::DirectiveQuoteParticleAfterComma
            | ContextSegNative::DirectiveQuoteClosed
            | ContextSegNative::DirectiveNounPhraseSymbolic
            | ContextSegNative::ClauseFinal
            | ContextSegNative::DirectiveClause
            | ContextSegNative::SpanHasHabitAdverb
            | ContextSegNative::SpanHasEventCueAdverb
            | ContextSegNative::SpanHasPlanNoun
            | ContextSegNative::LastInflectedIsAdnominal
            | ContextSegNative::FunctionIsLoneQuoteParticle
            | ContextSegNative::SegmentNegated
            | ContextSegNative::SegmentHasNegation
            | ContextSegNative::SegmentHasPlainNegation
            | ContextSegNative::SegmentPotentialNegated
            | ContextSegNative::SegmentVerbalNegated
            | ContextSegNative::HeadIsRelativePredicate
            | ContextSegNative::ActionVerbPredicate
            | ContextSegNative::PastPredicate
            | ContextSegNative::SegmentHasResult
            | ContextSegNative::SegmentGovernsSource
            | ContextSegNative::AdnominalTypeSegment
        ) => super::facts_native_u7::segment_native(native, env, at),
        ContextSegNative::TeMorauSkipsAdjectiveAdverbial => super::facts_native_u8::te_morau_skips_adjective_adverbial(env, at),
        ContextSegNative::TeMorauPredicateOk => super::facts_native_u8::te_morau_predicate_ok(env, at),
        ContextSegNative::TeHoshiiRecipientVerb => super::facts_native_u8::te_hoshii_recipient_verb(env, at),
        ContextSegNative::TeMorauCausativeFunction => super::facts_native_u8::te_morau_causative_function(env, at),
        ContextSegNative::TeMorauReceiveVerb => super::facts_native_u8::te_morau_receive_verb(env, at),
        ContextSegNative::ContentFirstIsYokattaAdjective
        | ContextSegNative::ContentFirstIsIuVerb
        | ContextSegNative::ContentFirstIsBakariThinkingVerb
        | ContextSegNative::ContentFirstIsFrequencyVerb
        | ContextSegNative::FunctionHasMasuIrrealis
        | ContextSegNative::SpanStartsWithQuoteParticle
        | ContextSegNative::SpanStartsWithComma
        | ContextSegNative::KotoNaiAfterNante
        | ContextSegNative::FunctionHasTeGiveBenefactive
        | ContextSegNative::TeAgeruWanted
        | ContextSegNative::KimatteruProgressive
        | ContextSegNative::KaraOrderLead
        | ContextSegNative::NyanTailSegment
        | ContextSegNative::QuotePredicativeBefore
        | ContextSegNative::IsHouBunsetsu
        | ContextSegNative::ObjectGaRole
        | ContextSegNative::ReportedKotoRole
        | ContextSegNative::GaNoSubjectRole
        | ContextSegNative::DropGenitiveRole
        | ContextSegNative::TopicContrastDeRole
        | ContextSegNative::TooriHeadRole => super::facts_native_u6::segment_native(native, env, at),
        ContextSegNative::BelittleAgentWalk
        | ContextSegNative::ThingMarkedSentenceWalk
        | ContextSegNative::AgentThenObjectWalk
        | ContextSegNative::AchievementWalk
        | ContextSegNative::AfterBaWalk
        | ContextSegNative::ViewObjectWalk
        | ContextSegNative::MeiwakuBeforeWalk
        | ContextSegNative::FirstPersonSubjectWalk => super::facts_native_u11::segment_native(native, env, at),
        ContextSegNative::UntilKotoFound => super::facts_native_u14::segment_native(native, env, at),
        ContextSegNative::KaPairEmbedded
        | ContextSegNative::KaPairChoiceQuestion
        | ContextSegNative::KaPairDeliberation
        | ContextSegNative::KaPairAssertion => super::ka_choice::segment_native(native, env, at),
        ContextSegNative::InvocationWindows => super::facts_native_u12::invocation_windows(env),
        ContextSegNative::FeelingMarkLine => super::facts_native_u12::feeling_mark_line(env),
        ContextSegNative::IsEllipsisSegment
        | ContextSegNative::FollowsEllipsisRun
        | ContextSegNative::WaveSymbolWithRoom
        | ContextSegNative::HostOrphanNo
        | ContextSegNative::HostOrphanBare
        | ContextSegNative::HostOrphanPolite
        | ContextSegNative::HostOrphanCopula
        | ContextSegNative::SymbolOnlySoftBreak
        | ContextSegNative::SymbolHasCommaMask
        | ContextSegNative::SoftBreakRequests
        | ContextSegNative::SoftBreakVocative => super::facts_native_u10::segment_native(native, env, at),
        ContextSegNative::PolarWordInSpan
        | ContextSegNative::DemoDegreeWordInSpan
        | ContextSegNative::OrphanNoFollowsHere
        | ContextSegNative::OrphanNoChainHere
        | ContextSegNative::EndsPoliteTerminal
        | ContextSegNative::RuleOrphanFunction
        | ContextSegNative::NameSymbolFollows => super::facts_native_u13::segment_native(native, env, at),
        native @ (
            ContextSegNative::QuoteBreakSegment
            | ContextSegNative::QuoteReportVerbHead
            | ContextSegNative::ConsumedBlankSegment
            | ContextSegNative::StutterSegment
            | ContextSegNative::EffectiveNominalSegment
            | ContextSegNative::EffectivePredicateSegment
            | ContextSegNative::ToWithoutCueBefore
            | ContextSegNative::ToAfterPassiveBefore
            | ContextSegNative::TteVerbLicensed
            | ContextSegNative::TteVerbNeedsCue
            | ContextSegNative::ContentFirstLemmaUntaggedKiku
            | ContextSegNative::NominalCopulaVerbLicensed
            | ContextSegNative::NanteQuoteContent
            | ContextSegNative::NanteAskContent
            | ContextSegNative::NanteThoughtHead
            | ContextSegNative::NanteFunctionNegation
            | ContextSegNative::FunctionHasPotential
            | ContextSegNative::WonderSkippable
            | ContextSegNative::WonderFollowHead
            | ContextSegNative::OmouTaraDiscoveryScan
            | ContextSegNative::WhPronounHead
            | ContextSegNative::FunctionFirstIsDarou
            | ContextSegNative::ContentFirstIsKukuruKamaeru
            | ContextSegNative::ContentFirstQuoteVerbDarou
            | ContextSegNative::ContentFirstLemmaIsSay
            | ContextSegNative::DarouGuessCueHere
            | ContextSegNative::DarouAssessmentCueHere
            | ContextSegNative::GuessAdverbBeforeEnd
        ) => super::facts_native_u9::segment_native(native, env, at),
        native => super::facts_native_u5::segment_native(native, env, at),
    }
}
