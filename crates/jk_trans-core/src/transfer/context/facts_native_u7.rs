use super::ahead;
use super::facts::{BoolFact, BoolScan, ContextSegNative, FactData, FactEnv, SegScan};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::semantic_class::{self, SemClass};
use crate::token::joined_surface;
use jk_trans_rules_ir::generate_schema::FrameCond;
use crate::transfer::grammar::predicate_chain::{
    copula_negation_at, segment_has_negation, segment_negated, unreminded_span,
};

const FRAME_RUN_SEGMENTS: usize = 1;
const KOTO_FREQUENCY_CLASS: usize = 0;
const KOTO_NEG_ADVERB_CLASS: usize = 1;
const FORCED_MANNER_CLASS: usize = 2;
const KOTO_OFTEN_CLASS: usize = 3;

fn class_hit(env: &FactData, at: usize, class: usize) -> bool {
    let segment = &env.segments[at];
    if !matches!(segment.kind, BunsetsuKind::Nominal | BunsetsuKind::Adverbial) {
        return false;
    }
    let span = &env.tokens[segment.span.start..segment.span.end];
    let hits = match span {
        [only] => ahead::class_hits(span, only.surface.sym()),
        _ => {
            let text = joined_surface(span);
            ahead::class_hits(span, crate::symbols::symbol_of(&text))
        }
    };
    hits[class]
}

fn destination_particle_function(tokens: &[Token], segment: &Bunsetsu) -> bool {
    matches!(
        bunsetsu::span_tokens(tokens, &segment.function),
        [particle]
            if particle.is_surface(pos::CASE_PARTICLE, "に")
                || particle.is_surface(pos::CASE_PARTICLE, "へ")
                || particle.is_surface(pos::ADVERBIAL_PARTICLE, "まで")
    )
}

fn destination_pass_function(tokens: &[Token], segment: &Bunsetsu) -> bool {
    match bunsetsu::span_tokens(tokens, &segment.function) {
        [] => true,
        [particle] => particle.is_surface(pos::CASE_PARTICLE, "の"),
        _ => false,
    }
}

fn receiver_blocking_particle(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).first().is_some_and(|t| {
        t.is(pos::CASE_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::NiKaraCaseSurface)
            || semantic_class::has_sym(t.surface.sym(), SemClass::NiWaGaMoSurface)
    })
}

fn independent_demonstrative_or_adnominal(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.rule_id == SegRule::DemonstrativeIu
        || segment.content(tokens).first().is_some_and(|token| token.is(pos::ADNOMINAL))
}

fn predicate_is_intransitive_event(tokens: &[Token], segment: &Bunsetsu) -> bool {
    !ahead::predicate_is_move_verb(tokens, segment)
        && segment
            .content(tokens)
            .iter()
            .find(|token| token.is(pos::VERB))
            .is_some_and(|verb| crate::verb_transitivity::is_intransitive_verb(verb.lemma_base()))
}

fn span_has_token(tokens: &[Token], segment: &Bunsetsu, is_cue: impl Fn(&Token) -> bool) -> bool {
    tokens[segment.span.start..segment.span.end].iter().any(is_cue)
}

fn directive_noun_phrase_symbolic(env: &FactData, at: usize) -> bool {
    ahead::opens_noun_phrase(env.tokens, env.segments, at)
        && ahead::is_symbolic_nominal(env.tokens, &env.segments[at + 1])
}

fn head_is_relative_predicate(env: &FactData, at: usize) -> bool {
    env.kakari.head(at).is_some_and(|head| {
        let segment = &env.segments[head];
        segment.kind == BunsetsuKind::Predicate && ahead::last_inflected_is_adnominal(env.tokens, segment)
    })
}

fn segment_has_plain_negation(whole: &[Token]) -> bool {
    let span = unreminded_span(whole);
    span.iter().enumerate().any(|(at, token)| {
        segment_has_negation(std::slice::from_ref(token)) && !nai_de_at(span, at)
    })
}

fn nai_de_at(span: &[Token], at: usize) -> bool {
    span[at].is_lemma(pos::AUX_VERB, "ない")
        && span[at].form.is_plain(JaForm::Terminal)
        && span.get(at + 1).is_some_and(|de| de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で"))
}

fn is_result_marker(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::ResultHeadVerb)
}

fn segment_potential_negated(span: &[Token]) -> bool {
    segment_negated(span) && span.iter().any(Token::marks_potential)
}

fn segment_verbal_negated(tokens: &[Token], segment: &Bunsetsu) -> bool {
    let span = &tokens[segment.span.start..segment.span.end];
    let before_copula = &span[..copula_negation_at(span).unwrap_or(span.len())];
    let main_nai = before_copula.len() == span.len()
        && segment.content(tokens).first().is_some_and(|head| head.is_lemma_untagged(pos::ADJECTIVE, "無い"));
    let aux_negation = before_copula.iter().any(|token| {
        token.is_lemma(pos::AUX_VERB, "ない")
            || token.is_lemma(pos::AUX_VERB, "ぬ")
            || token.is_lemma(pos::AUX_VERB, "ず")
            || token.is_masu_mase()
    });
    let obligation = grammar::predicate_chain::has_obligation_negation(span);
    (main_nai || aux_negation) && !obligation
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let (tokens, segments) = (env.tokens, env.segments);
    let segment = &segments[at];
    match native {
        ContextSegNative::SymbolSentenceEnd => env.symbols[at].intersects(SymbolMask::HAS_SENTENCE_END),
        ContextSegNative::SymbolTerminalPunct => is_terminal_punctuation_span(tokens, &segment.span),
        ContextSegNative::SymbolVacant => env.origins.segment_span_cue(tokens, segment, TokenCue::Vacant),
        ContextSegNative::SayVerbContent => quote_verb_licenses_tte(segment.content(tokens)),
        ContextSegNative::NegativeFeelingContent => segment_has_negative_feeling(tokens, segment),
        ContextSegNative::YoruDependsHead => segment
            .content(tokens)
            .first()
            .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::YoruDepends)),
        ContextSegNative::TokaSegment => segment_has_toka(tokens, segment),
        ContextSegNative::SpanHasPassiveAux => ahead::has_passive_aux(tokens, &segment.span),
        ContextSegNative::FunctionHasCopula => ahead::ends_in_copula(tokens, segment),
        ContextSegNative::SkippableFunction => ahead::has_skippable_function(tokens, segment),
        ContextSegNative::DemonstrativeOrAdnominal => independent_demonstrative_or_adnominal(tokens, segment),
        ContextSegNative::PredicateIsMoveVerb => ahead::predicate_is_move_verb(tokens, segment),
        ContextSegNative::DestinationParticleFunction => destination_particle_function(tokens, segment),
        ContextSegNative::DestinationPassFunction => destination_pass_function(tokens, segment),
        ContextSegNative::ClassHitKotoFrequency => class_hit(env, at, KOTO_FREQUENCY_CLASS),
        ContextSegNative::ClassHitKotoNegAdverb => class_hit(env, at, KOTO_NEG_ADVERB_CLASS),
        ContextSegNative::ClassHitKotoOften => class_hit(env, at, KOTO_OFTEN_CLASS),
        ContextSegNative::ClassHitForcedManner => class_hit(env, at, FORCED_MANNER_CLASS),
        ContextSegNative::AdjectiveAdverbialPredicate => ahead::is_adjective_adverbial_predicate(tokens, segment),
        ContextSegNative::ReceiverBlockingParticle => receiver_blocking_particle(tokens, segment),
        ContextSegNative::TeMorauReceiverPredicate => ahead::te_morau_receiver_predicate(env, at),
        ContextSegNative::MorauListenerPredicate => ahead::morau_listener_predicate(tokens, segment),
        ContextSegNative::DirectiveQuoteParticleAfterComma => {
            ahead::quote_particle_follows_comma(tokens, segments, at)
        }
        ContextSegNative::DirectiveQuoteClosed => {
            ahead::closes_quote(tokens, segment) || ahead::quote_follows_after_marks(tokens, segments, at)
        }
        ContextSegNative::DirectiveNounPhraseSymbolic => directive_noun_phrase_symbolic(env, at),
        ContextSegNative::ClauseFinal => ahead::closes_clause(env, at),
        ContextSegNative::DirectiveClause => ahead::is_directive_clause(tokens, segment),
        ContextSegNative::SpanHasHabitAdverb => span_has_token(tokens, segment, |token| {
            semantic_class::has_sym(token.surface.sym(), SemClass::HabitAdverb)
        }),
        ContextSegNative::SpanHasEventCueAdverb => span_has_token(tokens, segment, |token| {
            semantic_class::has_sym(token.surface.sym(), SemClass::EventCueAdverb)
        }),
        ContextSegNative::SpanHasPlanNoun => span_has_token(tokens, segment, |token| {
            semantic_class::has_sym(token.lemma.sym(), SemClass::IntentHeadNoun)
        }),
        ContextSegNative::LastInflectedIsAdnominal => ahead::last_inflected_is_adnominal(tokens, segment),
        ContextSegNative::FunctionIsLoneQuoteParticle => {
            matches!(segment.function(tokens), [particle] if particle.is_quote_particle())
        }
        ContextSegNative::SegmentNegated => segment_negated(&tokens[segment.span.start..segment.span.end]),
        ContextSegNative::SegmentHasNegation => segment_has_negation(&tokens[segment.span.start..segment.span.end]),
        ContextSegNative::SegmentHasPlainNegation => {
            segment_has_plain_negation(&tokens[segment.span.start..segment.span.end])
        }
        ContextSegNative::SegmentPotentialNegated => {
            segment_potential_negated(&tokens[segment.span.start..segment.span.end])
        }
        ContextSegNative::SegmentVerbalNegated => segment_verbal_negated(tokens, segment),
        ContextSegNative::HeadIsRelativePredicate => head_is_relative_predicate(env, at),
        ContextSegNative::ActionVerbPredicate => ahead::is_action_verb_predicate(tokens, segment),
        ContextSegNative::PastPredicate => ahead::is_past_predicate(tokens, segment),
        ContextSegNative::SegmentHasResult => {
            tokens[segment.span.start..segment.span.end].iter().any(is_result_marker)
        }
        ContextSegNative::SegmentGovernsSource => {
            let content = segment.content(tokens);
            grammar::content_governs_source(content.first(), content.get(1))
        }
        ContextSegNative::AdnominalTypeSegment => dependency::is_adnominal_type(tokens, segment),
        _ => unreachable!("segment native outside the u7 group"),
    }
}

impl grammar::NextContext<'_> {
    pub fn te_head_is_predicate(&self) -> bool {
        !self.is_closing_bracket_only() && self.lazy.scan(BoolScan::TE_HEAD_IS_PREDICATE)
    }

    pub fn attempt_breaks_ahead(&self) -> bool {
        self.lazy.get(BoolFact::ATTEMPT_OUTCOME_COMPLETIVE)
            || self.attempt_outcome_is_intransitive_event()
    }

    fn attempt_outcome_is_intransitive_event(&self) -> bool {
        let Some(env) = self.lazy.env() else {
            return false;
        };
        self.lazy
            .scan_target(SegScan::ATTEMPT_OUTCOME)
            .and_then(|at| env.segments.get(at))
            .is_some_and(|segment| predicate_is_intransitive_event(env.tokens, segment))
    }
}

pub fn merge_frame_cond(env: &TreeFreeEnv, cond: FrameCond, host: usize) -> bool {
    match cond {
        FrameCond::DegreeCueBefore => {
            scan_back_over_line(&env.fact_env(), BoolScan::DEGREE_CUE_BEFORE, host)
        }
        FrameCond::ConditionCueBefore => {
            scan_back_over_line(&env.fact_env(), BoolScan::CONDITION_CUE_IN_SENTENCE, host)
        }
        FrameCond::SituationCueBefore => {
            scan_back_over_line(&env.fact_env(), BoolScan::SITUATION_CUE_IN_SENTENCE, host)
        }
        FrameCond::ProvisoCueBefore => {
            scan_back_over_line(&env.fact_env(), BoolScan::PROVISO_CUE_IN_SENTENCE, host)
        }
        FrameCond::YaraPairBefore => scan_back_over_line(&env.fact_env(), BoolScan::YARA_PAIR_BEFORE, host),
        FrameCond::YaraPairAhead => env.fact_env().scan(BoolScan::YARA_PAIR_AHEAD, host),
        FrameCond::SameLemmaFollows => {
            facts_native::affirmed_lemma_repeat(&env.fact_env(), host, host + FRAME_RUN_SEGMENTS + 1)
        }
        FrameCond::OriginHead | FrameCond::TokoroModified => false,
    }
}

fn scan_back_over_line(env: &FactEnv, scan: BoolScan, host: usize) -> bool {
    let Some(run) = env.origins.preceding() else {
        return env.scan(scan, host);
    };
    let Some(line) = run.through_host(env.segments, host) else {
        return env.scan(scan, host);
    };
    let flags = tree_free_line_flags(line.tokens, &line.segments);
    flags.env(line.tokens, line.origins, &line.segments).scan(scan, line.host)
}

impl grammar::PreviousCues<'_> {
    pub fn frame_cond(&self, cond: FrameCond) -> bool {
        match cond {
            FrameCond::OriginHead => self.lazy.get(BoolFact::ORIGIN_HEAD),
            FrameCond::TokoroModified => self.lazy.scan(BoolScan::TOKORO_MODIFIED),
            FrameCond::DegreeCueBefore => self.lazy.scan(BoolScan::DEGREE_CUE_BEFORE),
            FrameCond::ConditionCueBefore => self.lazy.scan(BoolScan::CONDITION_CUE_IN_SENTENCE),
            FrameCond::SituationCueBefore => self.lazy.scan(BoolScan::SITUATION_CUE_IN_SENTENCE),
            FrameCond::ProvisoCueBefore => self.lazy.scan(BoolScan::PROVISO_CUE_IN_SENTENCE),
            FrameCond::YaraPairBefore => self.lazy.scan(BoolScan::YARA_PAIR_BEFORE),
            FrameCond::YaraPairAhead => self.lazy.scan(BoolScan::YARA_PAIR_AHEAD),
            FrameCond::SameLemmaFollows => self.lazy.get(BoolFact::SAME_LEMMA_FOLLOWS),
        }
    }
}
