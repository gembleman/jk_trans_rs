use super::*;
use crate::noun_class::{self, NounClass};
use crate::time_e_rate::{self, ParticleContext};

const NON_TIME_COMPANION_CLASSES: [NounClass; 4] =
    [NounClass::Place, NounClass::Setting, NounClass::Abstract, NounClass::Quantity];

fn head_classes(previous: Option<&Token>, head: &Token) -> &'static [NounClass] {
    let own = noun_class::token_noun_classes_after(previous, head);
    if own.is_empty() {
        noun_class::noun_classes(head.lemma_base(), head.pos.as_str())
    } else {
        own
    }
}

fn is_time_head(previous: Option<&Token>, head: &Token) -> bool {
    !head.is(pos::NOUN_COMMON_COUNTER_CAPABLE) && has_time_as_first_class(previous, head)
}

fn has_time_as_first_class(previous: Option<&Token>, head: &Token) -> bool {
    let classes = head_classes(previous, head);
    classes.first() == Some(&NounClass::Time)
        && !classes.iter().any(|class| NON_TIME_COMPANION_CLASSES.contains(class))
}

fn is_suffixed_time_compound(previous: Option<&Token>, head: &Token) -> bool {
    head.is(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE)
        && previous.is_some_and(|first| {
            noun_class::compound_noun_classes(first, head).first() == Some(&NounClass::Time)
        })
}

fn is_time_like_korean(chain: &NominalChainMatch) -> bool {
    chain
        .words
        .last()
        .is_some_and(|word| semantic_class::has(&word.korean, SemClass::TimeLikeNounKorean))
}

fn joined_korean(chain: &NominalChainMatch) -> String {
    join_nominal_words(&chain.words).unwrap_or_default()
}

fn ends_in_time_word(chain: &NominalChainMatch) -> bool {
    semantic_class::ends_with_class(&joined_korean(chain), SemClass::TimeEndingKorean)
}

fn particle_context(chain: &NominalChainMatch) -> Option<ParticleContext> {
    match chain.particles.as_slice() {
        [] => Some(ParticleContext::Bare),
        [ParticleKind::Topic] => Some(ParticleContext::Topic),
        [ParticleKind::Additive] => Some(ParticleContext::Also),
        _ => None,
    }
}

fn refuses_e(chain: &NominalChainMatch, head: &Token) -> bool {
    particle_context(chain).is_some_and(|context| {
        let by_ja = (chain.words.len() == 1 && head.is(pos::NOUN))
            .then(|| time_e_rate::takes_e_by_ja(head.lemma_base(), context))
            .flatten();
        by_ja.or_else(|| time_e_rate::takes_e(&joined_korean(chain), context)) == Some(false)
    })
}

fn corpus_takes_e_in_particle(chain: &NominalChainMatch, head: &Token) -> bool {
    let context = match chain.particles.as_slice() {
        [ParticleKind::Topic] => ParticleContext::Topic,
        [ParticleKind::Additive] => ParticleContext::Also,
        _ => return false,
    };
    chain.words.len() == 1
        && time_e_rate::takes_e_by_ja(head.lemma_base(), context) == Some(true)
}

fn has_time_class(previous: Option<&Token>, head: &Token) -> bool {
    head_classes(previous, head).contains(&NounClass::Time)
}

fn particle_always_takes_e(
    previous: Option<&Token>,
    head: &Token,
    context: ParticleContext,
) -> bool {
    has_time_class(previous, head)
        && time_e_rate::always_takes_e_by_ja(head.lemma_base(), context)
}

fn is_duration_in_korean(chain: &NominalChainMatch) -> bool {
    semantic_class::ends_with_class(&joined_korean(chain), SemClass::DurationTimeKorean)
}

fn is_kanji_variant_of_lemma(head: &Token) -> bool {
    head.surface.as_str() != head.lemma_base() && head.surface.chars().all(is_kanji_char)
}

const PRESENT_STATE_TIME_KOREAN: &str = "요즘";
const DURING_KOREAN: char = '중';

fn is_during_span(content: &[Token]) -> bool {
    matches!(content, [.., span, during]
        if during.lemma_base() == "中"
            && &*during.kana == "チュウ"
            && (span.is(pos::SURU_CAPABLE) || span.is(pos::ADVERBIAL_CAPABLE)))
}

pub(super) fn names_a_time(content: &[Token]) -> bool {
    let Some((head, before)) = content.split_last() else {
        return false;
    };
    is_during_span(content) || has_time_as_first_class(before.last(), head)
}

pub struct TimeTopicHead {
    pub is_action: bool,
    pub is_state: bool,
    pub is_present: bool,
    pub keeps_bare: bool,
}

fn is_present_state_time_noun(head: &Token) -> bool {
    semantic_class::has_sym(head.lemma.sym(), SemClass::PresentStateTimeNoun)
}

fn is_fused_into_kamo(chain: &NominalChainMatch) -> bool {
    chain.words.iter().any(|word| matches!(word.derived, Some(DerivedForm::KamoFused { .. })))
}

pub fn apply_time_topic_adverbial(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    chain: &mut NominalChainMatch,
    predicate: TimeTopicHead,
) {
    let head_is_action = predicate.is_action;
    if chain.tail != NominalTail::None
        || is_fused_into_kamo(chain)
        || chain.words.iter().any(|word| word.unknown)
    {
        return;
    }
    let Some(head) = bunsetsu.content(tokens).last() else {
        return;
    };
    if head.is(pos::NOUN)
        && is_present_state_time_noun(head)
        && chain.words.len() == 1
        && matches!(chain.particles.as_slice(), [ParticleKind::Topic])
    {
        if predicate.is_present {
            chain.words[0].set_text(PRESENT_STATE_TIME_KOREAN);
        } else {
            chain.particles = vec![ParticleKind::TopicIn];
        }
        return;
    }
    if is_during_span(bunsetsu.content(tokens)) && joined_korean(chain).ends_with(DURING_KOREAN) {
        match chain.particles.as_slice() {
            [ParticleKind::Topic] => chain.particles = vec![ParticleKind::TopicIn],
            [ParticleKind::Additive] => chain.particles = vec![ParticleKind::AlsoIn],
            _ => {}
        }
        return;
    }
    let content = bunsetsu.content(tokens);
    let previous = content.len().checked_sub(2).and_then(|at| content.get(at));
    if !(head.is(pos::NOUN) || is_suffixed_time_compound(previous, head))
        || refuses_e(chain, head)
        || ends_in_time_word(chain)
        || is_duration_in_korean(chain) {
        return;
    }
    let honorific_prefixed = content.iter().any(|token| token.is_go_prefix());
    let head_takes_e = head_is_action
        || (predicate.is_state && corpus_takes_e_in_particle(chain, head));
    let time_head = is_time_head(previous, head)
        && head_takes_e
        && !honorific_prefixed
        && !is_kanji_variant_of_lemma(head);
    let takes_e_whatever_follows = chain.words.len() == 1
        && !honorific_prefixed
        && !is_kanji_variant_of_lemma(head)
        && particle_context(chain)
            .filter(|context| !matches!(context, ParticleContext::Bare))
            .is_some_and(|context| particle_always_takes_e(previous, head, context));
    let time_like = is_time_like_korean(chain) || takes_e_whatever_follows;
    match chain.particles.as_slice() {
        [ParticleKind::Topic] if time_head || time_like => chain.particles = vec![ParticleKind::TopicIn],
        [ParticleKind::Additive] if time_head || time_like => chain.particles = vec![ParticleKind::AlsoIn],
        [] if time_head && !predicate.keeps_bare => {
            chain.particles = vec![ParticleKind::Dative { personal: false }];
        }
        _ => {}
    }
}
