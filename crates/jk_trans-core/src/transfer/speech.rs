use std::borrow::Cow;

use crate::conjugate::{LexAux, NegKind, Negator, PredKind, PredOp, Stem};
use crate::hangul::Syllable;
use crate::ko_gloss::KoHead;
use crate::korean_verb;
use crate::layer::{CausativeForm, LayerOp};
use crate::transfer::inflection::negate_stem;
use jk_trans_lexicon::negation_site::{NegationSite, negation_site};

const AN_LONG_NEGATION: &str = "지 않";
const MOT_LONG_NEGATION: &str = "지 못하";
const WITH_JOSA: (&str, &str) = ("과", "와");
const CONTRACTED_LIGHT_INFINITIVES: [(char, char); 2] = [('해', '하'), ('돼', '되')];
const INFINITIVE_ENDINGS: [char; 3] = ['어', '아', '여'];
const LIGHT_VERB_INITIALS: [char; 6] = ['되', '돼', '하', '해', '받', '시'];
const OWN_NEGATIVE_VERBS: [&str; 2] = ["알", "말"];
const CONSONANT_ONLY_STEMS: [&str; 3] = ["갖", "딛", "서툴"];

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SpeechStyle {
    PlainDialogue,
    #[default]
    Other,
}

impl SpeechStyle {
    pub fn with_josa(self) -> (&'static str, &'static str) {
        match self {
            Self::PlainDialogue => ("이랑", "랑"),
            Self::Other => WITH_JOSA,
        }
    }

    pub fn with_topic_josa(self) -> (&'static str, &'static str) {
        match self {
            Self::PlainDialogue => ("이랑은", "랑은"),
            Self::Other => ("과는", "와는"),
        }
    }

    pub fn restyled_josa(self, pair: (&'static str, &'static str)) -> (&'static str, &'static str) {
        if pair == WITH_JOSA { self.with_josa() } else { pair }
    }

    pub fn restyled_ending(self, text: String) -> String {
        if self != Self::PlainDialogue {
            return text;
        }
        for (formal, hangul_final) in [(WITH_JOSA.0, true), (WITH_JOSA.1, false)] {
            if let Some(noun) = text.strip_suffix(formal)
                && crate::hangul::has_coda(noun) == hangul_final
            {
                let (with_coda, without_coda) = self.with_josa();
                let josa = crate::hangul::josa(noun, with_coda, without_coda);
                return format!("{noun}{josa}");
            }
        }
        text
    }

    pub fn short_negation(self, stem: &Stem) -> Option<Stem> {
        if self != Self::PlainDialogue || stem.focus.is_some() {
            return None;
        }
        let negator = stem.negator();
        let long_negation = match negator {
            Negator::An => AN_LONG_NEGATION,
            Negator::Mot => MOT_LONG_NEGATION,
        };
        if !negate_stem(stem).text.ends_with(long_negation) {
            return None;
        }
        let root = stem.layer_data().map_or(stem, |data| &*data.root);
        let verbal = root.kind == PredKind::Action
            && !root.korean_adjective
            && matches!(stem.kind, PredKind::Action | PredKind::Existence);
        if !verbal || !stem.layer_slice().iter().all(|layer| keeps_verb_scope(layer.op)) {
            return None;
        }
        let layered_light = layered_light_site(&root.text, &stem.text);
        let (at, negated) = match layered_light {
            Some(NegationSite::Long) => return None,
            Some(NegationSite::Inside { noun_len }) => {
                (verb_word_start(&root.text) + noun_len, format!(" {} ", negator.short_word()))
            }
            _ => negator_site(&root.text, negator)?,
        };
        let verb_start = root.text.get(..at)?;
        let same_verb = layered_light.is_some()
            || initial_at(&stem.text, at) == initial_at(&root.text, at);
        if !stem.text.starts_with(verb_start) || !same_verb {
            return None;
        }
        let mut verb = stem.clone();
        match causative_light_verb_start(&stem.text, at).filter(|_| negator == Negator::Mot) {
            Some(light_verb) => verb.text.insert_str(light_verb, "못 "),
            None => verb.text.insert_str(at, &negated),
        }
        let marked = verb.clone().marked_on(&verb, PredOp::Negate(NegKind::Ji));
        Some(marked)
    }
}

fn causative_light_verb_start(text: &str, at: usize) -> Option<usize> {
    let (caused, light) = text.get(at..)?.split_once(' ')?;
    (caused.ends_with('게') && light.starts_with(LIGHT_VERB_INITIALS))
        .then_some(at + caused.len() + 1)
}

fn initial_at(text: &str, at: usize) -> Option<u8> {
    let first = text.get(at..)?.trim_start().chars().next()?;
    Syllable::from_char(first).map(|syllable| syllable.cho)
}

fn keeps_verb_scope(op: LayerOp) -> bool {
    matches!(
        op,
        LayerOp::Progressive
            | LayerOp::Resultative
            | LayerOp::Benefactive
            | LayerOp::BenefactiveHonorific
            | LayerOp::TeAux(_)
            | LayerOp::Passive(_)
            | LayerOp::PassiveDang
            | LayerOp::PassiveLexical(_)
            | LayerOp::Causative(_)
            | LayerOp::CausativeLexical
            | LayerOp::Honorific { .. }
            | LayerOp::HonorificCome
            | LayerOp::ProgressiveHonorific
            | LayerOp::Humble
            | LayerOp::Become
            | LayerOp::Past
            | LayerOp::Prefix
            | LayerOp::Lexical(
                LexAux::Benefactive { .. }
                    | LexAux::HonorificCome
                    | LexAux::BenefactiveHonorific
                    | LexAux::Causative
            )
    )
}

fn verb_word_start(text: &str) -> usize {
    let start = text.rfind(' ').map_or(0, |space| space + 1);
    let auxiliary = start > 0
        && korean_verb::analysis(&format!("{text}다"))
            .is_some_and(|gloss| gloss.head == KoHead::Auxiliary);
    if auxiliary { text[..start - 1].rfind(' ').map_or(0, |space| space + 1) } else { start }
}

fn infinitive_stem(head: &str) -> Cow<'_, str> {
    for (infinitive, stem) in CONTRACTED_LIGHT_INFINITIVES {
        if let Some(noun) = head.strip_suffix(infinitive) {
            return format!("{noun}{stem}").into();
        }
    }
    head.strip_suffix(INFINITIVE_ENDINGS).unwrap_or(head).into()
}

fn layered_light_site(root_text: &str, stem_text: &str) -> Option<NegationSite> {
    let start = verb_word_start(root_text);
    let noun = root_text.get(start..).filter(|noun| !noun.is_empty() && !noun.contains(' '))?;
    let verb = stem_text.get(start..)?.split(' ').next()?;
    let light = verb.strip_prefix(noun).filter(|light| !light.is_empty())?;
    let site = negation_site(&infinitive_stem(verb));
    let counted_noun = matches!(site, NegationSite::Inside { noun_len } if noun_len == noun.len());
    let counted_long = site == NegationSite::Long && light.starts_with(LIGHT_VERB_INITIALS);
    (counted_noun || counted_long).then_some(site)
}

const HADA_STEM: &str = "하";
const GE_CAUSATIVE_TAIL: &str = "게 하";

pub fn prevented_causative(stem: &Stem) -> Option<Stem> {
    use crate::semantic_class::{SemClass, has};
    let caused = stem.focus.is_none()
        && stem.outer_layer().is_some_and(|layer| layer.op == LayerOp::Causative(CausativeForm::Ge))
        && stem.text.ends_with(GE_CAUSATIVE_TAIL);
    let root = &*stem.layer_data()?.root;
    let willed = root.source.as_ref().is_some_and(|source| {
        !has(&source.lemma, SemClass::Nonvolitional) && !has(&source.lemma, SemClass::UndergoneVerb)
    });
    let noun_felt = root.has_source_lemma(&["為る"]) && root.text != HADA_STEM;
    if !caused || !willed || noun_felt || root.kind != PredKind::Action || root.korean_adjective {
        return None;
    }
    let (at, negator) = negator_site(&root.text, Negator::Mot)?;
    if !stem.text.starts_with(root.text.get(..at)?) {
        return None;
    }
    let mut prevented = stem.clone();
    prevented.text.insert_str(at, &negator);
    Some(prevented)
}

fn negator_site(root_text: &str, negator: Negator) -> Option<(usize, String)> {
    let start = verb_word_start(root_text);
    let (before, verb) = root_text.split_at(start);
    let negated_already = before.split(' ').any(|word| word == Negator::An.short_word())
        || root_text.split(' ').any(|word| word.starts_with('못'));
    let verb_head = verb.split(' ').next().unwrap_or(verb);
    let keeps_long = OWN_NEGATIVE_VERBS.contains(&verb_head)
        || CONSONANT_ONLY_STEMS.contains(&verb_head);
    if negated_already || keeps_long || verb_head.is_empty() {
        return None;
    }
    let site_key = infinitive_stem(verb_head);
    match negation_site(&site_key) {
        NegationSite::Before => Some((start, format!("{} ", negator.short_word()))),
        NegationSite::Inside { noun_len } => {
            Some((start + noun_len, format!(" {} ", negator.short_word())))
        }
        NegationSite::Long => None,
    }
}
