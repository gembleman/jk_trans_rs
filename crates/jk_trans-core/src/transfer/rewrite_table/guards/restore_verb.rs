use jk_trans_text::kanji_char::is_unified_kanji;
use crate::dictionary::Dictionary;
use crate::gloss_shape::GlossShape;
use crate::hangul::{self, jong};
use crate::noun_class::{self, NounClass};
use crate::suru_noun::is_suru_verb_noun;
use crate::token::Token;
use crate::transfer::grammar::predicate_chain::stem::{self, nominalized_verb::nominalized_stems};
use jk_trans_rules_ir::lexicon_rules::CollocCondSet;

const KOREAN_HADA: &str = "하다";
const KOREAN_DA: char = '다';
const BIEUP_IRREGULAR_NOMINALIZER: char = '움';
const EOJEOL_SEPARATOR: char = ' ';
const LIGHT_VERB: &str = "為る";
const SUBJECT_PARTICLE: &str = "が";
const OBJECT_PARTICLE: &str = "を";

fn has_kanji(text: &str) -> bool {
    text.chars().any(is_unified_kanji)
}

fn renyou_verb_ending(last: char) -> Option<char> {
    Some(match last {
        'い' => 'う',
        'き' => 'く',
        'ぎ' => 'ぐ',
        'し' => 'す',
        'ち' => 'つ',
        'に' => 'ぬ',
        'び' => 'ぶ',
        'み' => 'む',
        'り' => 'る',
        _ => return None,
    })
}

fn renyou_stem_and_verb(noun: &str) -> Option<(&str, String)> {
    let last = noun.chars().next_back()?;
    let ending = renyou_verb_ending(last)?;
    let stem = &noun[..noun.len() - last.len_utf8()];
    Some((stem, format!("{stem}{ending}")))
}

fn godan_verb_listed(noun: &str, dictionary: &Dictionary) -> bool {
    renyou_stem_and_verb(noun)
        .is_some_and(|(stem, verb)| has_kanji(stem) && dictionary.lookup(&verb, "動詞").is_some())
}

fn ichidan_verb_listed(noun: &str, dictionary: &Dictionary) -> bool {
    let Some(last) = noun.chars().next_back() else { return false };
    let stem = &noun[..noun.len() - last.len_utf8()];
    has_kanji(stem)
        && !godan_verb_listed(noun, dictionary)
        && dictionary.lookup(&format!("{noun}る"), "動詞").is_some()
}

pub fn compound_object_noun<'a>(noun: &'a str, dictionary: &Dictionary) -> Option<&'a str> {
    noun.char_indices().skip(1).find_map(|(at, _)| {
        let (head, tail) = noun.split_at(at);
        let godan = renyou_stem_and_verb(tail).map(|(_, verb)| verb);
        let has_verb_tail = [godan, Some(format!("{tail}る"))]
            .into_iter()
            .flatten()
            .any(|verb| dictionary.lookup(&verb, "動詞").is_some());
        (has_kanji(head) && has_verb_tail).then_some(head)
    })
}

pub fn renyou_noun_verb_listed(token: &Token, dictionary: &Dictionary) -> bool {
    godan_verb_listed(token.surface.as_ref(), dictionary)
}

pub fn renyou_noun_ichidan_listed(token: &Token, dictionary: &Dictionary) -> bool {
    ichidan_verb_listed(token.surface.as_ref(), dictionary)
}

pub fn renyou_lemma_verb_listed(token: &Token, dictionary: &Dictionary) -> bool {
    godan_verb_listed(token.lemma_base(), dictionary)
}

pub fn renyou_lemma_ichidan_listed(token: &Token, dictionary: &Dictionary) -> bool {
    ichidan_verb_listed(token.lemma_base(), dictionary)
}

pub fn dictionary_suru_noun(token: &Token) -> bool {
    is_suru_verb_noun(token.lemma_base())
}

pub fn light_verb_event_noun(token: &Token) -> bool {
    let classes = noun_class::token_noun_classes(token);
    !classes.is_empty() && classes.iter().all(|class| matches!(class, NounClass::Activity | NounClass::Event))
}

fn gloss_root(gloss: &str) -> String {
    let spaced = gloss.trim();
    let root = spaced.strip_suffix(KOREAN_HADA).or_else(|| spaced.strip_suffix(KOREAN_DA)).unwrap_or(spaced);
    root.chars().filter(|&c| c != EOJEOL_SEPARATOR).collect()
}

fn gloss_derives_from_verb(noun_gloss: &str, verb_gloss: &str) -> bool {
    let (noun, verb) = (gloss_root(noun_gloss), gloss_root(verb_gloss));
    let shares_root = |root: &str| !root.is_empty() && (verb.starts_with(root) || root.starts_with(&verb));
    !verb.is_empty()
        && (shares_root(&noun)
            || nominalized_stems(&noun).any(|stem| shares_root(&stem))
            || bieup_irregular_stem(&noun).is_some_and(|stem| shares_root(&stem)))
}

fn bieup_irregular_stem(nominal: &str) -> Option<String> {
    let open_stem = nominal.strip_suffix(BIEUP_IRREGULAR_NOMINALIZER)?;
    hangul::last_syllable(open_stem)
        .is_some_and(|last| last.jong == jong::NONE)
        .then(|| hangul::set_last_jong(open_stem, jong::B))
}

fn noun_has_own_gloss(token: &Token, dictionary: &Dictionary, verb_surface: &str) -> bool {
    match (dictionary.lookup(token.surface.as_ref(), "名詞"), dictionary.lookup(verb_surface, "動詞")) {
        (Some(noun), Some(verb)) => !gloss_derives_from_verb(noun.korean, verb.korean),
        _ => false,
    }
}

pub fn renyou_noun_gloss_of_verb(token: &Token, dictionary: &Dictionary) -> bool {
    let noun = token.surface.as_ref();
    let verb = if godan_verb_listed(noun, dictionary) {
        renyou_stem_and_verb(noun).map(|(_, verb)| verb)
    } else {
        Some(format!("{noun}る"))
    };
    let verb = verb.and_then(|verb| dictionary.lookup(&verb, "動詞"));
    let Some(verb) = verb else { return false };
    [noun, token.lemma_base()].into_iter().all(|spelling| {
        dictionary
            .lookup(spelling, "名詞")
            .is_some_and(|noun| gloss_derives_from_verb(noun.korean, verb.korean))
    })
}

pub fn renyou_noun_verb_verbal(token: &Token, dictionary: &Dictionary) -> bool {
    renyou_noun_verb_listed(token, dictionary)
        && renyou_stem_and_verb(token.surface.as_ref())
            .is_some_and(|(_, verb)| !noun_has_own_gloss(token, dictionary, &verb))
}

pub fn renyou_noun_ichidan_verbal(token: &Token, dictionary: &Dictionary) -> bool {
    renyou_noun_ichidan_listed(token, dictionary)
        && !noun_has_own_gloss(token, dictionary, &format!("{}る", token.surface))
}

pub fn naru_compound_listed(token: &Token, dictionary: &Dictionary) -> bool {
    let joined = |tail: &str| {
        dictionary
            .lookup(&format!("{}{tail}", token.surface), "動詞")
            .is_some_and(|entry| entry.shape.has(GlossShape::PREDICATE))
    };
    joined("なる") || joined("成る")
}

pub fn suru_collocation_listed(token: &Token, dictionary: &Dictionary) -> bool {
    let nouns = [token.lemma_base(), token.surface.as_ref()];
    [SUBJECT_PARTICLE, OBJECT_PARTICLE].into_iter().any(|particle| {
        dictionary.collocation(&nouns, particle, &[LIGHT_VERB], CollocCondSet::NONE).is_some()
    })
}

pub fn noun_does_as_own_verb(token: &Token, dictionary: &Dictionary) -> bool {
    stem::noun_does_as_own_verb(dictionary, token)
}

pub fn own_sahen_verb_listed(token: &Token, dictionary: &Dictionary) -> bool {
    dictionary
        .lookup(&format!("{}する", token.lemma_base()), "動詞")
        .is_some_and(|entry| entry.shape.has(GlossShape::PREDICATE) && !entry.korean.ends_with(KOREAN_HADA))
}
