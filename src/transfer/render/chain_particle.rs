use super::*;
use grammar::nominal_chain::{FromSense, KoJosaSlot, ParticleKind};
use crate::semantic_class::{self, SemClass};
use crate::transfer::speech::SpeechStyle;
use jk_trans_lexicon::ko_gloss::is_predicate_gloss;
use std::borrow::Cow;

type Realized = (usize, Cow<'static, str>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NounEnd {
    Geo,
    Other,
}

impl NounEnd {
    pub(super) fn of_word(korean: &str, separated_from_previous: bool) -> Self {
        if korean.ends_with(GEO_PHRASE_END) || (separated_from_previous && korean == GEO_NOUN) {
            Self::Geo
        } else {
            Self::Other
        }
    }

    fn after_particle(self, kind: ParticleKind, noun: &str, realized: &Realized) -> Self {
        match kind {
            _ if realized.0 == 0 && realized.1.is_empty() => self,
            ParticleKind::LIKE_THING => Self::Geo,
            ParticleKind::NominalizerNo if noun != HE_NOUN => Self::Geo,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ChainHead {
    Ordinary,
    Interrogative,
    AdjectivalNoun,
}

impl ChainHead {
    pub(super) fn of_node(tokens: &[Token]) -> Self {
        let end = tokens.iter().position(|token| token.is(pos::PARTICLE)).unwrap_or(tokens.len());
        let content = &tokens[..end];
        if content.iter().any(grammar::is_interrogative_word) {
            Self::Interrogative
        } else if content.last().is_some_and(|token| token.is(pos::ADJECTIVAL_NOUN)) {
            Self::AdjectivalNoun
        } else {
            Self::Ordinary
        }
    }
}

const HONORED_TITLE_END: char = '님';
const PLAIN_TITLES: [&str; 2] = ["나님", "따님"];
const CHAIN_GROWTH_RESERVE: usize = 24;
const DATIVE_PARTICLE: &str = "에";
const PLACE_PARTICLE: &str = "에서";
const PLACE_DATIVES: [&str; 3] = [DATIVE_PARTICLE, "에는", "에도"];
const GLOSS_FINAL_PARTICLES: [&str; 5] = [PLACE_PARTICLE, "에게", "으로", "부터", "까지"];

fn geo_particle_fusion(kind: ParticleKind) -> Option<&'static str> {
    match kind {
        ParticleKind::Topic => Some("건"),
        ParticleKind::Subject | ParticleKind::Complement => Some("게"),
        ParticleKind::Object => Some("걸"),
        _ => None,
    }
}

fn absorbs_preceding_case(kind: ParticleKind) -> bool {
    matches!(kind, ParticleKind::Only | ParticleKind::Merely | ParticleKind::OnlyNegative)
}

fn is_final_delimiter(neighbor: Option<&ParticleKind>) -> bool {
    neighbor.is_some_and(|particle| particle.josa_slot() == KoJosaSlot::FinalDelimiter)
}

fn is_absorbed_by_delimiter(
    kind: ParticleKind,
    previous: Option<&ParticleKind>,
    following: Option<&ParticleKind>,
    head: ChainHead,
) -> bool {
    kind.josa_slot() == KoJosaSlot::FinalCase
        && ((head != ChainHead::Interrogative && is_final_delimiter(previous))
            || is_final_delimiter(following)
            || following.copied().is_some_and(absorbs_preceding_case))
}

fn is_nominal_host(token: &Token) -> bool {
    (token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::SUFFIX_NOMINAL)
        || token.is(pos::SYMBOL_CHARACTER))
        && !token.is(pos::AUX_STEM)
}

fn follows_parallel_item(tokens: &[Token], node_start: usize) -> bool {
    let Some([host, to]) = node_start.checked_sub(2).and_then(|from| tokens.get(from..node_start))
    else {
        return false;
    };
    to.is_surface(pos::CASE_PARTICLE, "と") && is_nominal_host(host)
}

pub(super) fn particles_after_parallel_item<'a>(
    tokens: &[Token],
    node_start: usize,
    particles: &'a [ParticleKind],
) -> Cow<'a, [ParticleKind]> {
    if !follows_parallel_item(tokens, node_start) {
        return Cow::Borrowed(particles);
    }
    match particles {
        [ParticleKind::Comitative, rest @ ..] if !rest.is_empty() => Cow::Borrowed(rest),
        [ParticleKind::TopicWith, rest @ ..] => {
            Cow::Owned(std::iter::once(ParticleKind::Topic).chain(rest.iter().copied()).collect())
        }
        _ => Cow::Borrowed(particles),
    }
}

#[derive(Clone, Copy)]
pub(super) struct ChainTail<'a> {
    pub(super) sound: &'a str,
    pub(super) noun: &'a str,
}

impl<'a> ChainTail<'a> {
    fn split(joined: &'a str, protected: usize) -> Self {
        Self { sound: joined, noun: &joined[protected..] }
    }
}

fn carried_by_gloss(noun: &str, particle: &str) -> usize {
    if noun.ends_with(PLACE_PARTICLE) && PLACE_DATIVES.contains(&particle) {
        return DATIVE_PARTICLE.len();
    }
    GLOSS_FINAL_PARTICLES
        .into_iter()
        .find(|closing| noun.ends_with(closing) && particle.starts_with(closing))
        .map_or(0, str::len)
}

const JUDGMENT_AFTER_PREDICATE: &str = "고는";
const JUDGMENT_AFTER_COPULA: &str = "라고는";
const COPULA_GLOSS_END: &str = "이다";
const PREDICATE_GLOSS_END: &str = "다";

fn judgment_quote(gloss: &str) -> Realized {
    if gloss.ends_with(COPULA_GLOSS_END) {
        (PREDICATE_GLOSS_END.len(), Cow::Borrowed(JUDGMENT_AFTER_COPULA))
    } else {
        (0, Cow::Borrowed(JUDGMENT_AFTER_PREDICATE))
    }
}

fn quotes_a_judgment(particle: ParticleKind) -> bool {
    matches!(
        particle,
        ParticleKind::TopicQuote | ParticleKind::Enumerate { with_coda: "이라고는", .. }
    )
}

pub(super) fn fold_chain_particles(
    joined: &mut TrackedText,
    protected: usize,
    mut noun_end: NounEnd,
    particles: &[ParticleKind],
    head: ChainHead,
    speech: SpeechStyle,
) {
    for (index, particle) in particles.iter().enumerate() {
        let previous = index.checked_sub(1).and_then(|before| particles.get(before));
        if is_absorbed_by_delimiter(*particle, previous, particles.get(index + 1), head) {
            continue;
        }
        let tail = ChainTail::split(joined.as_str(), protected);
        let genitive_follows = particles[index + 1..].contains(&ParticleKind::Genitive);
        let style = if genitive_follows { SpeechStyle::Other } else { speech };
        let realized = if head == ChainHead::AdjectivalNoun
            && quotes_a_judgment(*particle)
            && is_predicate_gloss(tail.sound)
        {
            judgment_quote(tail.sound)
        } else {
            render_chain_particle(*particle, tail, noun_end, style)
        };
        noun_end = noun_end.after_particle(*particle, tail.noun, &realized);
        let (strip, suffix) = realized;
        let carried = if index == 0 && strip == 0 {
            carried_by_gloss(tail.noun, &suffix)
        } else {
            0
        };
        joined.replace_tail(strip, &suffix[carried..], Producer::ParticleStrip);
    }
}

pub(super) fn fold_chain_particles_after(
    lead: &str,
    noun: TrackedText,
    noun_end: NounEnd,
    particles: &[ParticleKind],
    head: ChainHead,
    speech: SpeechStyle,
) -> TrackedText {
    let mut joined = noun.empty_like(lead.len() + noun.len() + CHAIN_GROWTH_RESERVE);
    joined.push_str(lead);
    joined.append_tracked(noun);
    fold_chain_particles(&mut joined, lead.len(), noun_end, particles, head, speech);
    joined.drain_front(lead.len(), Producer::NumeralDrain);
    joined
}

fn honored_dative(kind: ParticleKind, noun: &str) -> Option<&'static str> {
    let last_word = noun.rsplit(' ').next()?;
    if !last_word.ends_with(HONORED_TITLE_END) || PLAIN_TITLES.contains(&last_word) {
        return None;
    }
    match kind {
        ParticleKind::Dative { personal: true } | ParticleKind::LikeText("한테") => Some("께"),
        ParticleKind::TopicInPerson | ParticleKind::LikeText("한테는") => Some("께는"),
        ParticleKind::AlsoInPerson | ParticleKind::LikeText("한테도") => Some("께도"),
        _ => None,
    }
}

fn takes_formal_dative(noun: &str) -> bool {
    noun.rsplit(' ').next().is_some_and(|last| semantic_class::has(last, SemClass::FormalDativeNoun))
}

fn from_realized(sense: FromSense, tail: ChainTail, topic: &str) -> Realized {
    let (strip, text) = match sense {
        FromSense::Side => side_suffix(tail.noun, topic),
        _ => (0, from_suffix(sense, tail.sound, topic)),
    };
    (strip, Cow::Owned(text))
}

fn render_chain_particle(
    kind: ParticleKind,
    tail: ChainTail,
    noun_end: NounEnd,
    speech: SpeechStyle,
) -> Realized {
    let ChainTail { sound, noun } = tail;
    if noun_end == NounEnd::Geo
        && let Some(fused) = geo_particle_fusion(kind)
    {
        return (GEO_NOUN.len(), Cow::Borrowed(fused));
    }
    if let Some(honored) = honored_dative(kind, noun) {
        return (0, Cow::Borrowed(honored));
    }
    use grammar::nominal_chain::ParticleKind as K;
    let plain = |text: &'static str| -> Realized { (0, Cow::Borrowed(text)) };
    let owned = |text: String| -> Realized { (0, Cow::Owned(text)) };
    let sized = |strip: usize, text: &'static str| -> Realized { (strip, Cow::Borrowed(text)) };
    let lift = |(strip, text): (usize, String)| -> Realized { (strip, Cow::Owned(text)) };
    match kind {
        K::Topic => plain(hangul::josa(sound, "은", "는")),
        K::Subject | K::Complement => contract_pronoun(noun, "가")
            .map(lift)
            .or_else(|| noun.ends_with(WHO_NOUN).then(|| sized("구".len(), "가")))
            .unwrap_or_else(|| plain(hangul::josa(sound, "이", "가"))),
        K::Object if noun == "뭐" => sized(noun.len(), "뭘"),
        K::Object => plain(hangul::josa(sound, "을", "를")),
        K::Dative { personal: true } if takes_formal_dative(noun) => plain("에게"),
        K::Dative { personal: true } => plain("한테"),
        K::Dative { personal: false } => plain("에"),
        K::Locative => plain("에서"),
        K::Genitive => lift(genitive_suffix(noun)),
        K::Comitative => {
            let (with_coda, without_coda) = speech.with_josa();
            plain(hangul::josa(sound, with_coda, without_coda))
        }
        K::Additive => plain("도"),
        K::QuantityKa => plain(""),
        K::IndirectQuestion => plain("인지"),
        K::Instrumental if noun == "뭐" => sized(noun.len(), "뭘로"),
        K::Direction | K::Instrumental | K::Adverbial => plain(hangul::josa_ro(sound)),
        K::From(sense) => from_realized(sense, tail, ""),
        K::FromCame(sense) => owned(format!("{} 온", from_suffix(sense, sound, ""))),
        K::Until | K::UntilBy => plain("까지"),
        K::Comparative => plain("보다"),
        K::Andetc | K::OrSome => plain(hangul::josa(sound, "이나", "나")),
        K::Etc => plain(" 등"),
        K::Only | K::Merely => plain("만"),
        K::OnlyNegative => plain("밖에"),
        K::Each => plain("씩"),
        K::About if noun == "좀" => sized(noun.len(), "조금쯤"),
        K::About if noun == "조금" => plain("쯤"),
        K::About => plain(" 정도"),
        K::AboutDemonstrative => lift(demonstrative_degree(noun)),
        K::QuoteTopic => plain(hangul::josa(sound, "은", "는")),
        K::OrSomething => plain(hangul::josa(sound, "이라든가", "라든가")),
        K::Enumerate { with_coda, without_coda } => {
            plain(hangul::josa(sound, with_coda, without_coda))
        }
        K::QuoteYara(rest) => {
            owned(format!("{}{rest}", hangul::josa(sound, "이라는", "라는")))
        }
        K::IndefiniteWho => lift(indefinite_who_suffix(tail)),
        K::TopicIn => plain("에는"),
        K::TopicAt => plain("에서는"),
        K::AlsoAt => plain("에서도"),
        K::AlsoIn => plain("에도"),
        K::TopicInPerson if takes_formal_dative(noun) => plain("에게는"),
        K::TopicInPerson => plain("한테는"),
        K::AlsoInPerson if takes_formal_dative(noun) => plain("에게도"),
        K::AlsoInPerson => plain("한테도"),
        K::TopicWith => {
            let (with_coda, without_coda) = speech.with_topic_josa();
            plain(hangul::josa(sound, with_coda, without_coda))
        }
        K::TopicQuote => plain(hangul::josa(sound, "이라고는", "라고는")),
        K::TopicFrom(sense) => from_realized(sense, tail, "는"),
        K::AlsoFrom(sense) => from_realized(sense, tail, "도"),
        K::FromEven(sense) => from_realized(sense, tail, "라도"),
        K::NominalizerNo if noun == HE_NOUN => plain("의 것"),
        K::NominalizerNo => contract_pronoun(noun, GEO_PHRASE_END)
            .map(lift)
            .unwrap_or_else(|| plain(GEO_PHRASE_END)),
        K::NominalizerNoAdnominal => plain(" 것"),
        K::WhyIdiom => sized(noun.len(), "왜"),
        K::Compound { suffix, passive } => {
            owned(render_compound_suffix(suffix, passive, sound))
        }
        K::QuoteAsNominal => plain(hangul::josa(sound, "이라는", "라는")),
        K::QuoteTopicEmphatic => owned(format!("{} 정말", hangul::josa(sound, "은", "는"))),
        K::Nante => plain(" 같은 건"),
        K::NanteQuote => plain(hangul::josa(sound, "이라고", "라고")),
        K::QuoteAdjective if noun.ends_with('다') => plain("고"),
        K::QuoteAdjective => plain(hangul::josa(sound, "이라고", "라고")),
        K::NanteQuoteTopic =>plain(hangul::josa(sound, "이라고는", "라고는")),
        K::NanteWonder => plain(hangul::josa(sound, "이라니", "라니")),
        K::Nanka => plain(" 같은 건"),
        K::AsPersonal => owned(format!("{}서는", hangul::josa_ro(sound))),
        K::AsGeneral => owned(format!("{}는", hangul::josa_ro(sound))),
        K::Emphasis => plain(hangul::josa(sound, "이야말로", "야말로")),
        K::NotToMention => plain(hangul::josa(sound, "은커녕", "는커녕")),
        K::EvenCopula => plain(hangul::josa(sound, "이라도", "라도")),
        K::GladBecause => plain(hangul::josa(sound, "이라서 다행", "라서 다행")),
        K::AlsoBe => plain("이기도"),
        K::ChoiceCopula => plain(hangul::josa(sound, "이든", "든")),
        K::LikeText(text) => plain(text),
        K::FinalMaliya => plain(" 말이야"),
        K::CopulaOnly { past, shaped } => {
            let adjective = shaped
                .then(|| crate::conjugate::Stem::from_dictionary_form(noun, crate::conjugate::PredKind::Descriptive))
                .flatten();
            if let Some(stem) = adjective {
                let text = if past { stem.past().attach_eu("ㄹ 뿐") } else { stem.attach_eu("ㄹ 뿐") };
                (noun.len(), Cow::Owned(text))
            } else if past {
                plain(hangul::josa(sound, "이었을 뿐", "였을 뿐"))
            } else {
                plain("일 뿐")
            }
        }
        K::CopulaAsMuch { past, shaped, topic } => {
            let topic_suffix = if topic { "은" } else { "" };
            let adjective = shaped
                .then(|| crate::conjugate::Stem::from_dictionary_form(noun, crate::conjugate::PredKind::Descriptive))
                .flatten();
            if let Some(stem) = adjective {
                let text = if past {
                    stem.past().attach("던")
                } else {
                    stem.attach_eu("ㄴ")
                };
                (noun.len(), Cow::Owned(format!("{text} 만큼{topic_suffix}")))
            } else if past {
                let text = format!("{} 만큼{topic_suffix}", hangul::josa(sound, "이었던", "였던"));
                owned(text)
            } else {
                owned(format!("인 만큼{topic_suffix}"))
            }
        }
        K::WantedAmount => sized(noun.len(), "원하는 만큼"),
        K::AsIfQuote => plain(hangul::josa(sound, "이라는 듯이", "라는 듯이")),
        K::QuoteDegree => owned(format!("{} 정도", hangul::josa(sound, "이라고 할", "라고 할"))),
        K::QuoteDegreeAdverbial => owned(format!("{} 만큼", hangul::josa(sound, "이라고 할", "라고 할"))),
        K::QuoteOnlyThat => owned(format!("{} 것만", hangul::josa(sound, "이라는", "라는"))),
    }
}
