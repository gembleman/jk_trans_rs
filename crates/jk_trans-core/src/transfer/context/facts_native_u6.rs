use super::facts::{ContextSegNative, FactData};
use super::*;
use crate::semantic_class::{self, SemClass};

fn content_first<'a>(env: &FactData<'a>, segment: &Bunsetsu) -> Option<&'a Token> {
    (!segment.content.is_empty())
        .then(|| &env.tokens[segment.content.start])
        .or_else(|| event_stand_in(env.origins, segment))
}

fn content_first_is(env: &FactData, segment: &Bunsetsu, test: impl FnOnce(&Token) -> bool) -> bool {
    content_first(env, segment).is_some_and(test)
}

fn is_yokatta_adjective(token: &Token) -> bool {
    token.is(pos::ADJECTIVE)
        && token.lemma_untagged() == "良い"
        && semantic_class::has_text(&token.surface, SemClass::YokattaStemSurface)
}

fn is_frequency_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_text(token.lemma.text(), SemClass::FrequencyVerb)
}

fn koto_nai_after_nante(tokens: &[Token], segment: &Bunsetsu) -> bool {
    nante_koto_nai(tokens, segment.span.start).is_some() && nante_before_koto(tokens, segment.span.start).is_some()
}

fn function_has_te_give_benefactive(function: &[Token]) -> bool {
    function.windows(2).any(|pair| pair[0].is_te_de() && pair[1].is_give_benefactive_aux())
}

fn is_case_de_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).iter().any(|token| token.is_surface(pos::CASE_PARTICLE, "で"))
}

fn is_topic_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    segment.function(tokens).last().is_some_and(|token| token.is_lemma(pos::BINDING_PARTICLE, "は"))
}

fn is_copular_segment(tokens: &[Token], segment: &Bunsetsu) -> bool {
    tokens[segment.span.start..segment.span.end].iter().any(Token::is_da_or_desu_aux)
}

fn topic_contrast_de(env: &FactData, at: usize) -> bool {
    let (tokens, segments) = (env.tokens, env.segments);
    let segment = &segments[at];
    let [de] = segment.function(tokens) else {
        return false;
    };
    let comma_follows = tokens.get(segment.span.end).is_some_and(|token| token.is(pos::COMMA));
    let Some(head) = env.kakari.head(at) else {
        return false;
    };
    let shares_head = |index: usize| env.kakari.head(index) == Some(head);
    let topic_before = (0..at).any(|index| shares_head(index) && is_topic_segment(tokens, &segments[index]));
    let topic_after = (at + 1..head).any(|index| shares_head(index) && is_topic_segment(tokens, &segments[index]));
    let other_de = (at + 1..head).any(|index| is_case_de_segment(tokens, &segments[index]));
    de.is_surface(pos::CASE_PARTICLE, "で")
        && comma_follows
        && is_copular_segment(tokens, &segments[head])
        && topic_before
        && topic_after
        && !other_de
}

pub(super) fn segment_native(native: ContextSegNative, env: &FactData, at: usize) -> bool {
    let segment = &env.segments[at];
    let (tokens, segments) = (env.tokens, env.segments);
    match native {
        ContextSegNative::ContentFirstIsYokattaAdjective => content_first_is(env, segment, is_yokatta_adjective),
        ContextSegNative::ContentFirstIsIuVerb => {
            content_first_is(env, segment, |token| token.is_say_verb())
        }
        ContextSegNative::ContentFirstIsBakariThinkingVerb => {
            content_first_is(env, segment, grammar::predicate_chain::is_bakari_thinking_verb)
        }
        ContextSegNative::ContentFirstIsFrequencyVerb => content_first_is(env, segment, is_frequency_verb),
        ContextSegNative::FunctionHasMasuIrrealis => segment.function(tokens).iter().any(Token::is_masu_irrealis),
        ContextSegNative::SpanStartsWithQuoteParticle => {
            tokens.get(segment.span.start).is_some_and(Token::is_quote_particle)
        }
        ContextSegNative::SpanStartsWithComma => tokens.get(segment.span.start).is_some_and(|token| token.is(pos::COMMA)),
        ContextSegNative::KotoNaiAfterNante => koto_nai_after_nante(tokens, segment),
        ContextSegNative::FunctionHasTeGiveBenefactive => function_has_te_give_benefactive(segment.function(tokens)),
        ContextSegNative::TeAgeruWanted => crate::case_frame::wants_te_ageru(),
        ContextSegNative::KimatteruProgressive => bunsetsu_is_kimatteru_progressive(tokens, segments, at),
        ContextSegNative::KaraOrderLead => kara_order_before(tokens, segments, at),
        ContextSegNative::NyanTailSegment => nyan_tail_at(tokens, segments, at),
        ContextSegNative::QuotePredicativeBefore => quote_predicative_before(tokens, segments, at),
        ContextSegNative::IsHouBunsetsu => grammar::nominal_chain::is_hou_bunsetsu(tokens, segment),
        ContextSegNative::ObjectGaRole => grammar::nominal_chain::object_ga_role(tokens, segments, at),
        ContextSegNative::ReportedKotoRole => grammar::nominal_chain::reported_koto_role(tokens, segments, at),
        ContextSegNative::GaNoSubjectRole => grammar::nominal_chain::ga_no_subject_role(tokens, segments, at),
        ContextSegNative::DropGenitiveRole => {
            env.genitive_drops.drops_role(tokens, segments, at)
        }
        ContextSegNative::TopicContrastDeRole => topic_contrast_de(env, at),
        ContextSegNative::TooriHeadRole => grammar::nominal_chain::toori_head(tokens, segments, at),
        _ => unreachable!("not a u6 native"),
    }
}
