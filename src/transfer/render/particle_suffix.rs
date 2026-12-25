use super::*;

const THING_NOUN: &str = "것";
pub(super) const WHO_NOUN: &str = "누구";
pub(super) const HE_NOUN: &str = "그";
pub(super) const GEO_NOUN: &str = "거";
const SIDE_NOUN: &str = " 쪽";
pub(super) const GEO_PHRASE_END: &str = " 거";

pub(super) fn from_suffix(
    sense: grammar::nominal_chain::FromSense,
    previous: &str,
    topic: &str,
) -> String {
    use grammar::nominal_chain::FromSense as S;
    match sense {
        S::Time => format!("부터{topic}"),
        S::Person | S::Agent => format!("한테서{topic}"),
        S::PersonSource => format!("{}부터{topic}", hangul::josa_ro(previous)),
        S::Place | S::Side => format!("에서{topic}"),
        S::PlaceShort => format!("서{topic}"),
        S::Material => format!("{}{topic}", hangul::josa_ro(previous)),
    }
}

pub(super) fn render_compound_suffix(
    suffix: CompoundSuffix,
    passive: bool,
    previous: &str,
) -> String {
    let lead = match suffix.lead {
        CompoundSuffixLead::Bare => "",
        CompoundSuffixLead::JosaRo => hangul::josa_ro(previous),
        CompoundSuffixLead::JosaEul => hangul::josa(previous, "을", "를"),
    };
    let text = suffix.passive_text.filter(|_| passive).unwrap_or(suffix.text);
    format!("{lead}{text}{}", suffix.focus.unwrap_or_default())
}

pub(super) fn demonstrative_degree(noun: &str) -> (usize, String) {
    let thing_suffix = if noun.ends_with(THING_NOUN) { THING_NOUN.len() } else { 0 };
    (thing_suffix, " 정도".to_owned())
}

pub(super) fn genitive_suffix(noun: &str) -> (usize, String) {
    match contract_pronoun(noun, "") {
        Some(contracted) => contracted,
        None if noun == WHO_NOUN => (0, String::new()),
        None => (0, "의".to_owned()),
    }
}

pub(super) fn side_suffix(noun: &str, topic: &str) -> (usize, String) {
    let side = format!("{SIDE_NOUN}에서{topic}");
    contract_pronoun(noun, &side).unwrap_or((0, side))
}

pub(super) fn contract_pronoun(noun: &str, suffix: &str) -> Option<(usize, String)> {
    let contracted = hangul::contracted_pronoun(noun)?;
    Some((noun.len(), format!("{contracted}{suffix}")))
}

const WHICH_THING: &str = "어느 것";
const ANY_ONE_OF: &str = "어느 하나";

pub(super) fn indefinite_who_suffix(tail: ChainTail) -> (usize, String) {
    let ChainTail { sound, noun } = tail;
    if let Some(lead) = noun.strip_suffix(WHICH_THING) {
        return (noun.len(), format!("{lead}{ANY_ONE_OF}"));
    }
    if hangul::has_coda(sound) {
        return (noun.len(), format!("{noun}인가"));
    }
    (noun.len(), format!("{}가", hangul::set_last_jong(noun, hangul::jong::N)))
}
