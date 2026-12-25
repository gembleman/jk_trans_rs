use std::ops::Range;

use jk_trans_rules_ir::char_class::is_kanji;

use crate::dictionary::Dictionary;
use crate::gloss_shape::GlossShape;
use crate::ja_form::CForm;
use crate::suru_noun::is_suru_verb_noun;
use crate::teiru_aspect::SAHEN_LIGHT_VERB;
use crate::token::{CType, Token, pos};
use crate::transfer::normalize::NormalizedToken;
use crate::verb_transitivity::transitivity_of_verb;

const SAHEN_NOUN_POS: &str = "名詞-普通名詞-サ変可能";
const LIGHT_VERB_POS: &str = "動詞-非自立可能";
const LIGHT_VERB_TYPE: &str = "サ行変格";
const VERB_POS: &str = "動詞";
const GODAN_SA_TYPE: &str = "五段-サ行";
const CONTINUATIVE_ENDING: &str = "し";
const IRREALIS_ENDING: &str = "さ";
const NATIVE_VERB_ENDING: &str = "す";

struct Rejoined {
    replaced: Range<usize>,
    with: Vec<NormalizedToken>,
}

struct FusedVerb<'a> {
    kanji: &'a str,
    ending: &'a str,
    native: bool,
}

fn lone_kanji(token: &Token) -> Option<&str> {
    let surface = token.surface.as_ref();
    let mut characters = surface.chars();
    matches!((characters.next(), characters.next()), (Some(only), None) if is_kanji(only)).then_some(surface)
}

fn fused_verb(token: &Token) -> Option<FusedVerb<'_>> {
    let surface = token.surface.as_ref();
    let first = surface.chars().next().filter(|&first| is_kanji(first))?;
    let (kanji, ending) = surface.split_at(first.len_utf8());
    if !token.is(pos::VERB) || ending.is_empty() {
        return None;
    }
    let native = token.conjugation_type == CType::of(GODAN_SA_TYPE);
    let sahen = token.conjugation_type == CType::of(LIGHT_VERB_TYPE);
    let known_ending = sahen || native && [CONTINUATIVE_ENDING, IRREALIS_ENDING].contains(&ending);
    known_ending.then_some(FusedVerb { kanji, ending, native })
}

fn has_noun_row(dictionary: &Dictionary, word: &str) -> bool {
    dictionary
        .lookup(word, SAHEN_NOUN_POS)
        .is_some_and(|entry| entry.shape.has(GlossShape::HANGUL) && !entry.shape.has(GlossShape::PREDICATE))
}

fn is_native_verb(dictionary: &Dictionary, word: &str) -> bool {
    let verb = format!("{word}{NATIVE_VERB_ENDING}");
    transitivity_of_verb(&verb).is_some() || dictionary.lookup(&verb, VERB_POS).is_some()
}

fn follows_numeral(tokens: &[NormalizedToken], at: usize) -> bool {
    at.checked_sub(1).is_some_and(|before| {
        tokens[before].token.is(pos::NOUN_NUMERAL) && tokens[before].touches(&tokens[at])
    })
}

fn noun_token(word: &str, source_range: Range<usize>) -> NormalizedToken {
    NormalizedToken { token: Token::new(word, SAHEN_NOUN_POS, word), source_range }
}

fn light_verb(verb: &Token, fused: &FusedVerb<'_>) -> Token {
    let mut token = Token::new(fused.ending, LIGHT_VERB_POS, SAHEN_LIGHT_VERB);
    token.conjugation_type = CType::of(LIGHT_VERB_TYPE);
    token.form = match (fused.native, fused.ending) {
        (true, IRREALIS_ENDING) => CForm::IRREALIS_SA,
        (true, _) => CForm::CONTINUATIVE_GENERAL,
        (false, _) => verb.form,
    };
    token
}

fn rejoined_at(tokens: &[NormalizedToken], at: usize, dictionary: &Dictionary) -> Option<Rejoined> {
    let [first, second, rest @ ..] = &tokens[at..] else {
        return None;
    };
    let head = lone_kanji(&first.token)?;
    if first.token.is(pos::NOUN_NUMERAL) || !first.touches(second) || follows_numeral(tokens, at) {
        return None;
    }
    if let Some(tail) = lone_kanji(&second.token) {
        let suru = rest.first()?;
        if !suru.token.is_suru_verb() || !second.touches(suru) {
            return None;
        }
        let word = format!("{head}{tail}");
        let source_range = first.source_range.start..second.source_range.end;
        return (is_suru_verb_noun(&word) || has_noun_row(dictionary, &word))
            .then(|| Rejoined { replaced: at..at + 2, with: vec![noun_token(&word, source_range)] });
    }
    let fused = fused_verb(&second.token)?;
    let word = format!("{head}{}", fused.kanji);
    let time_before_native_verb = fused.native && first.token.is(pos::ADVERBIAL_CAPABLE);
    let listed = is_suru_verb_noun(&word);
    let translated = has_noun_row(dictionary, &word);
    let known = if fused.native { translated && (listed || !time_before_native_verb) } else { listed || translated };
    let native_verb = fused.native && is_native_verb(dictionary, &word);
    if !known || native_verb || second.source_range.len() != second.token.surface.len() {
        return None;
    }
    let cut = second.source_range.start + fused.kanji.len();
    let verb = NormalizedToken {
        token: light_verb(&second.token, &fused),
        source_range: cut..second.source_range.end,
    };
    Some(Rejoined {
        replaced: at..at + 2,
        with: vec![noun_token(&word, first.source_range.start..cut), verb],
    })
}

pub fn rejoin(tokens: Vec<NormalizedToken>, dictionary: &Dictionary) -> Vec<NormalizedToken> {
    let mut found: Vec<Rejoined> = Vec::new();
    for at in 0..tokens.len() {
        let free = found.last().is_none_or(|last| last.replaced.end <= at);
        if free && let Some(rejoined) = rejoined_at(&tokens, at, dictionary) {
            found.push(rejoined);
        }
    }
    if found.is_empty() {
        return tokens;
    }
    let mut result = Vec::with_capacity(tokens.len() + found.len());
    let mut cursor = 0;
    for rejoined in found {
        result.extend_from_slice(&tokens[cursor..rejoined.replaced.start]);
        cursor = rejoined.replaced.end;
        result.extend(rejoined.with);
    }
    result.extend_from_slice(&tokens[cursor..]);
    result
}
