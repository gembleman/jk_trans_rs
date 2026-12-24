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
    if head.is(pos::NOUN_COMMON_COUNTER_CAPABLE) {
        return false;
    }
    let classes = head_classes(previous, head);
    classes.first() == Some(&NounClass::Time)
        && !classes.iter().any(|class| NON_TIME_COMPANION_CLASSES.contains(class))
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
        let by_ja = (chain.words.len() == 1)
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

pub struct TimeTopicHead {
    pub is_action: bool,
    pub is_state: bool,
    pub is_present: bool,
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
    if !head.is(pos::NOUN) || refuses_e(chain, head)
        || ends_in_time_word(chain)
        || is_duration_in_korean(chain) {
        return;
    }
    let content = bunsetsu.content(tokens);
    let previous = content.len().checked_sub(2).and_then(|at| content.get(at));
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
        [] if time_head => chain.particles = vec![ParticleKind::Dative { personal: false }],
        _ => {}
    }
}
