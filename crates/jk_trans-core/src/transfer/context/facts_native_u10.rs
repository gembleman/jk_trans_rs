use super::facts::{
    BoolFact, ContextEnumNative, ContextSegNative, EnumFact, FactData, FactEnv, LazyFacts, SegFact,
    SoftBreakAfterFactReads, encode_soft_break_mood_of,
};
use super::symbol_mask::SymbolMask;
use super::*;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use crate::transfer::context::punct::ELLIPSIS_MARKS;

const ELLIPSIS_OR_DOT_CHARS: [char; 4] = ['…', '‥', '⋯', '.'];

pub fn is_ellipsis_segment<'a>(tokens: &'a [Token], origins: Origins<'a>, segment: &Bunsetsu) -> bool {
    if segment.kind != BunsetsuKind::Symbol {
        return false;
    }
    let mut surfaces = symbol_surfaces(tokens, origins, segment);
    surfaces.clone().next().is_some()
        && surfaces.all(|surface| surface.chars().all(|c| ELLIPSIS_OR_DOT_CHARS.contains(&c)))
}

pub fn is_ellipsis_run(tokens: &[Token], ellipsis_run: &[Bunsetsu]) -> bool {
    !ellipsis_run.is_empty()
        && (ellipsis_run.len() >= 2
            || tokens[ellipsis_run[0].span.start..ellipsis_run[0].span.end]
                .iter()
                .any(|token| token.surface.chars().any(|c| ELLIPSIS_MARKS.contains(&c))))
}

fn follows_ellipsis_run(env: &FactData, at: usize) -> bool {
    let mut start = at;
    while start > 0 && is_ellipsis_segment(env.tokens, env.origins, &env.segments[start - 1]) {
        start -= 1;
    }
    is_ellipsis_run(env.tokens, &env.segments[start..at])
}

pub fn sentence_segments<'a>(env: &FactData<'a>, run_end: usize) -> &'a [Bunsetsu] {
    let not_sentence_end = |mask: &&SymbolMask| !mask.intersects(SymbolMask::HAS_SENTENCE_END);
    let length = env.symbols[run_end..].iter().take_while(not_sentence_end).count();
    &env.segments[run_end..run_end + length]
}

pub fn soft_break_repeats_head(
    tokens: &[Token],
    segments: &[Bunsetsu],
    next_index: usize,
    sentence_segments: &[Bunsetsu],
) -> bool {
    let head_lemma = next_index
        .checked_sub(1)
        .and_then(|current| segments.get(current))
        .and_then(|current| (!current.content.is_empty()).then(|| &tokens[current.content.end - 1]))
        .filter(|head| head.is(pos::ADJECTIVE) || head.is(pos::ADJECTIVAL_NOUN) || head.is(pos::VERB))
        .filter(|head| {
            !semantic_class::has_untagged(&head.lemma, SemClass::SoftBreakRepeatExcludedVerb)
        })
        .map(|head| head.lemma.as_ref());
    head_lemma.is_some_and(|lemma| {
        sentence_segments.iter().any(|segment| {
            segment.kind != BunsetsuKind::Symbol
                && tokens[segment.span.start..segment.span.end].iter().any(|view| {
                    view.lemma.as_ref() == lemma
                        && (view.is(pos::VERB) || view.is(pos::ADJECTIVE) || view.is(pos::ADJECTIVAL_NOUN))
                })
        })
    })
}

pub fn soft_break_requests(after: &Bunsetsu, after_tokens: &[Token]) -> bool {
    let giving = after_tokens
        .iter()
        .any(|view| semantic_class::has_text(view.lemma.text(), SemClass::SoftBreakGivingVerb));
    after.kind == BunsetsuKind::Predicate
        && !giving
        && (after_tokens.iter().any(|view| view.form.is(JaForm::Imperative))
            || after_tokens
                .iter()
                .rposition(|view| view.is(pos::CONJUNCTIVE_PARTICLE) && semantic_class::has_sym(view.surface.sym(), SemClass::TeDeSurface))
                .is_some_and(|te| {
                    let tail = &after_tokens[te + 1..];
                    !tail.is_empty()
                        && tail
                            .iter()
                            .all(|view| {
                                view.is(pos::FINAL_PARTICLE)
                                    && semantic_class::has(
                                        view.surface.as_ref(),
                                        SemClass::SoftBreakRequestParticle,
                                    )
                            })
                }))
}

pub fn soft_break_vocative(
    tokens: &[Token],
    segments: &[Bunsetsu],
    run_end: usize,
    after: &Bunsetsu,
    after_tokens: &[Token],
) -> bool {
    after.function.is_empty()
        && ((after.kind == BunsetsuKind::Nominal && is_vocative(tokens, after))
            || (after_tokens.len() == 1
                && after_tokens[0].is(pos::VERB_GENERAL)
                && after_tokens[0].form.is(JaForm::Continuative)))
        && segments
            .get(run_end + 1)
            .is_some_and(|segment| segment.kind == BunsetsuKind::Symbol && is_comma_span(tokens, &segment.span))
}

pub(super) fn repeats_head_at(reads: &SoftBreakAfterFactReads, at: usize) -> bool {
    reads.soft_break_after(at).is_some_and(|run_end| {
        soft_break_repeats_head(reads.tokens, reads.segments, at, sentence_segments(reads, run_end))
    })
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let segment = &env.segments[at];
    let (tokens, origins) = (env.tokens, env.origins);
    let span_tokens = &tokens[segment.span.start..segment.span.end];
    match native {
        ContextSegNative::IsEllipsisSegment => is_ellipsis_segment(tokens, origins, segment),
        ContextSegNative::FollowsEllipsisRun => follows_ellipsis_run(env, at),
        ContextSegNative::WaveSymbolWithRoom => {
            at >= 1
                && segment.kind == BunsetsuKind::Symbol
                && origins.segment_cue(tokens, segment, TokenCue::WaveMark)
        }
        ContextSegNative::HostOrphanNo => orphan_no_chain_host(tokens, segment),
        ContextSegNative::HostOrphanBare => orphan_bare_host(tokens, segment),
        ContextSegNative::HostOrphanPolite => orphan_host_polite(tokens, segment),
        ContextSegNative::HostOrphanCopula => orphan_copula_host(tokens, segment),
        ContextSegNative::SymbolOnlySoftBreak => env.symbols[at].contains(SymbolMask::ONLY_SOFT_BREAK),
        ContextSegNative::SymbolHasCommaMask => env.symbols[at].intersects(SymbolMask::HAS_PLAIN_COMMA),
        ContextSegNative::SoftBreakRequests => soft_break_requests(segment, span_tokens),
        ContextSegNative::SoftBreakVocative => soft_break_vocative(tokens, env.segments, at, segment, span_tokens),
        _ => unreachable!("segment native outside the u10 set"),
    }
}

pub(super) fn enum_native(native: ContextEnumNative, env: &FactData, at: usize) -> u8 {
    match native {
        ContextEnumNative::SoftBreakMoodOf => {
            encode_soft_break_mood_of(soft_break::classify_after_break(env.tokens, sentence_segments(env, at)))
        }
        _ => unreachable!("enum native outside the u10 set"),
    }
}

impl LazyFacts<'_> {
    pub fn comma_previous(&self) -> Option<grammar::CommaPrevious> {
        let env = self.env()?;
        self.get_seg(SegFact::COMMA_PREV_TARGET).map(|target| grammar::CommaPrevious {
            kind: env.segments[target].kind,
            plain_noun: self.get(BoolFact::COMMA_PREV_PLAIN_NOUN),
            orphan_no_host: self.get(BoolFact::COMMA_PREV_ORPHAN_NO_HOST),
            orphan_bare_host: self.get(BoolFact::COMMA_PREV_ORPHAN_BARE_HOST),
            polite_host: self.get(BoolFact::COMMA_PREV_POLITE_HOST),
            copula_host: self.get(BoolFact::COMMA_PREV_COPULA_HOST),
            nominal_host: self.get(BoolFact::COMMA_PREV_NOMINAL_HOST),
            predicate_like: self.get(BoolFact::COMMA_PREV_PREDICATE_LIKE),
            adnominal_word: self.get(BoolFact::COMMA_PREV_ADNOMINAL_WORD),
            case_host: self.get(BoolFact::COMMA_PREV_CASE_HOST),
        })
    }
}

impl grammar::NeighborContext<'_> {
    pub fn comma_previous(&self) -> Option<grammar::CommaPrevious> {
        self.prev.lazy.comma_previous()
    }
}

impl<'a> grammar::NextContext<'a> {
    pub fn is_single_request(&self) -> bool {
        self.lazy.env_and_index().is_some_and(|(env, index)| {
            index + 1 < env.segments.len()
                && soft_break::is_single_request(env.tokens, sentence_segments(&env, index + 1))
        })
    }

    pub fn after_soft_break(&self) -> Option<grammar::AfterSoftBreak<'a>> {
        let env = self.lazy.env()?;
        let after = self.lazy.get_seg(SegFact::SOFT_BREAK_AFTER);
        let last_token_present = after.is_some_and(|after| env.segments[after].span.end > 0);
        after.filter(|_| last_token_present).map(|after| grammar::AfterSoftBreak { lazy: self.lazy, after })
    }

    pub fn genitive_chain_predicate(&self) -> Option<&'a Token> {
        let env = self.lazy.env()?;
        let target = self.lazy.get_seg(SegFact::GENITIVE_CHAIN_TARGET);
        target.and_then(|target| bunsetsu_content_first_token(env.tokens, &env.segments[target]))
    }
}

impl<'a> grammar::AfterSoftBreak<'a> {
    fn segment(&self) -> (FactEnv<'a>, &'a Bunsetsu) {
        let env = self.lazy.env().expect("after soft break view has an environment");
        (env, &env.segments[self.after])
    }

    pub fn mood(&self) -> grammar::AfterBreakMood {
        self.lazy.get_enum(EnumFact::SOFT_BREAK_MOOD)
    }

    pub fn kind(&self) -> BunsetsuKind {
        self.segment().1.kind
    }

    pub fn function_first_token(&self) -> Option<&'a Token> {
        let (env, after) = self.segment();
        (!after.function.is_empty()).then(|| &env.tokens[after.function.start])
    }

    pub fn last_token(&self) -> Option<&'a Token> {
        let (env, after) = self.segment();
        env.tokens.get(after.span.end.checked_sub(1)?)
    }

    pub fn content_first_token(&self) -> Option<&'a Token> {
        let (env, after) = self.segment();
        bunsetsu_content_first_token(env.tokens, after)
    }
}
