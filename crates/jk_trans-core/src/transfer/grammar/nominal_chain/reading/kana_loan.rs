use jk_trans_text::kana_char::is_katakana_spelling;
use jk_trans_text::kana_char::is_katakana_char;
use jk_trans_text::hangul::is_hangul_syllable;
use super::*;
use crate::kana::learned::read_katakana_word;

pub(super) fn is_hiragana_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー'))
}

fn is_common_katakana_word(token: &Token) -> bool {
    is_katakana_spelling(&token.surface) && !token.is(pos::NOUN_PROPER)
}

fn is_latin_gloss(gloss: &str) -> bool {
    gloss.starts_with(|c: char| c.is_ascii_alphabetic())
}

fn is_glossed_katakana_proper_noun(token: &Token) -> bool {
    is_katakana_spelling(&token.surface) && token.is(pos::NOUN_PROPER) && token.lemma_gloss().is_some_and(is_latin_gloss)
}

fn has_non_latin_gloss(token: &Token) -> bool {
    token.lemma_gloss().is_some_and(|gloss| !is_latin_gloss(gloss))
}

const STOP_CLITIC_GLOSS_END: &str = "t's";

fn has_stop_clitic_gloss(token: &Token) -> bool {
    token.lemma_gloss().is_some_and(|gloss| gloss.ends_with(STOP_CLITIC_GLOSS_END))
}

const LOANWORD_GOSHU: &str = "外";
const PROPER_NAME_GOSHU: &str = "固";
const NATIVE_GOSHU: &str = "和";
const SINO_GOSHU: &str = "漢";

fn is_foreign_katakana_name(token: &Token) -> bool {
    is_katakana_spelling(token.surface.as_ref())
        && token.lemma_gloss().is_none()
        && token.goshu == PROPER_NAME_GOSHU
        && (token.is(pos::NOUN_PROPER_PERSON_GENERAL)
            || token.is(pos::NOUN_PROPER_GENERAL)
            || token.is(pos::NOUN_PROPER_PLACE))
}

fn has_unglossed_foreign_origin(token: &Token) -> bool {
    is_foreign_katakana_name(token) || token.goshu == LOANWORD_GOSHU
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KanaSpelling {
    Word,
    PersonName,
}

impl KanaSpelling {
    pub(super) fn of(token: &Token) -> Self {
        if token.is(pos::NOUN_PROPER_PERSON) { Self::PersonName } else { Self::Word }
    }

    fn transliterate(self, text: &str, pron: &str) -> Option<String> {
        match self {
            Self::Word => crate::kana::transliterate_kana(text),
            Self::PersonName => crate::kana::transliterate_name(text, pron),
        }
    }

    fn learned(self, text: &str, pron: &str, foreign_origin: bool) -> Option<String> {
        match self {
            Self::PersonName if !foreign_origin => {
                read_katakana_word(&crate::kana::without_name_long_vowels(text, pron))
            }
            Self::Word | Self::PersonName => read_katakana_word(text),
        }
    }

    fn loanword(self, text: &str, pron: &str, scope: crate::kana::LoanScope<'_>) -> Option<String> {
        match self {
            Self::Word => crate::kana::transliterate_loanword(text, scope),
            Self::PersonName if scope.has_foreign_evidence() => {
                crate::kana::transliterate_loanword(text, scope)
            }
            Self::PersonName => crate::kana::transliterate_loanword(
                &crate::kana::without_name_long_vowels(text, pron),
                scope,
            ),
        }
    }
}

fn loan_source(token: &Token) -> (crate::kana::LoanScope<'_>, &str) {
    let scope = match token.lemma_gloss() {
        Some(gloss) => crate::kana::LoanScope::Glossed(gloss),
        None if has_unglossed_foreign_origin(token) => crate::kana::LoanScope::ForeignUnglossed,
        None => crate::kana::LoanScope::Plain,
    };
    let canonical = token.lemma_base();
    let is_variant = is_spelling_variant(token.surface.as_ref(), canonical);
    let text = if scope == crate::kana::LoanScope::ForeignUnglossed && is_variant {
        canonical
    } else {
        token.surface.as_ref()
    };
    (scope, text)
}

fn is_read_from_gloss(token: &Token) -> bool {
    let (scope, text) = loan_source(token);
    has_non_latin_gloss(token) || has_stop_clitic_gloss(token) || crate::kana::has_gloss_plan(text, scope)
}

fn loanword_reading(token: &Token, spelling: KanaSpelling) -> Option<String> {
    let (scope, text) = loan_source(token);
    spelling.loanword(text, &token.pron, scope)
}

fn is_small_vowel_kana(c: char) -> bool {
    matches!(c, 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ')
}

fn small_vowel_count(katakana: &str) -> usize {
    katakana.chars().filter(|&c| is_small_vowel_kana(c)).count()
}

fn is_mora_modifier_kana(c: char) -> bool {
    is_small_vowel_kana(c) || matches!(c, 'ャ' | 'ュ' | 'ョ' | 'ッ' | 'ー')
}

fn base_mora_count(katakana: &str) -> usize {
    katakana.chars().filter(|&c| !is_mora_modifier_kana(c)).count()
}

fn is_spelling_variant(surface: &str, canonical: &str) -> bool {
    is_katakana_spelling(canonical)
        && small_vowel_count(canonical) < small_vowel_count(surface)
        && base_mora_count(canonical) == base_mora_count(surface)
}

fn is_loan_reader_word(token: &Token) -> bool {
    is_common_katakana_word(token)
        || is_glossed_katakana_proper_noun(token)
        || is_foreign_katakana_name(token)
}

fn reads_by_learned_table(token: &Token) -> bool {
    is_katakana_spelling(token.surface.as_ref())
        && !matches!(token.goshu, NATIVE_GOSHU | SINO_GOSHU)
        && !token.is(pos::INTERJECTION)
        && !token.is(pos::ADVERB)
}

pub(super) fn unknown_kana_reading(token: &Token, spelling: KanaSpelling) -> Option<String> {
    let learned = reads_by_learned_table(token);
    if is_loan_reader_word(token) {
        if learned && !is_read_from_gloss(token) {
            let (scope, text) = loan_source(token);
            return spelling.learned(text, &token.pron, scope.has_foreign_evidence());
        }
        return loanword_reading(token, spelling);
    }
    if learned {
        return spelling.learned(token.surface.as_ref(), &token.pron, false);
    }
    spelling.transliterate(&token.surface, &token.pron)
}

fn has_foreign_evidence(token: &Token) -> bool {
    is_katakana_spelling(token.surface.as_ref())
        && (token.lemma_gloss().is_some() || has_unglossed_foreign_origin(token))
}

fn is_plain_reading_entry(token: &Token, korean: &str) -> bool {
    let respellable = is_common_katakana_word(token) || is_foreign_katakana_name(token);
    respellable && crate::kana::transliterate_kana(&token.surface).as_deref() == Some(korean)
}

fn is_plain_name_entry(token: &Token, korean: &str) -> bool {
    let surface = token.surface.as_ref();
    KanaSpelling::of(token) == KanaSpelling::PersonName
        && !has_foreign_evidence(token)
        && (is_katakana_spelling(surface) || is_hiragana_text(surface))
        && crate::kana::transliterate_kana(surface).as_deref() == Some(korean)
}

fn is_transliterated_entry(token: &Token, korean: &str) -> bool {
    has_foreign_evidence(token) && crate::kana::sounds_like_transliteration(korean, &token.surface)
}

fn respelled_loan_entry(token: &Token, korean: &str) -> Option<String> {
    let respelled = if is_plain_reading_entry(token, korean) {
        loanword_reading(token, KanaSpelling::of(token))?
    } else if is_plain_name_entry(token, korean) {
        crate::kana::transliterate_name(&token.surface, &token.pron)?
    } else if is_transliterated_entry(token, korean) {
        crate::kana::simplify_loan_affricates(korean)
    } else {
        return None;
    };
    (respelled != korean).then_some(respelled)
}

const MIN_SPLIT_SURFACE_CHARS: usize = 6;
const MIN_SPLIT_PART_CHARS: usize = 3;
#[derive(Clone)]
struct KatakanaSplitStep {
    parts: usize,
    squared_length: usize,
    from: usize,
    gloss: String,
}

impl KatakanaSplitStep {
    fn is_better_than(&self, other: &Self) -> bool {
        (self.parts, other.squared_length) < (other.parts, self.squared_length)
    }
}

fn korean_only_gloss(korean: &str) -> bool {
    !korean.is_empty() && korean.chars().all(|c| is_hangul_syllable(c) || c == ' ')
}

fn katakana_part_gloss(dictionary: &Dictionary, part: &[char]) -> Option<String> {
    let surface: String = part.iter().collect();
    let token = Token::new(&surface, "名詞-普通名詞-一般", &surface);
    let entry = realize_content_word(dictionary, &token)?;
    let korean = respelled_loan_entry(&token, entry.korean)
        .unwrap_or_else(|| entry.korean.to_owned());
    (korean_only_gloss(&korean) && crate::kana::sounds_like_transliteration(&korean, &surface)).then_some(korean)
}

pub(super) fn split_unregistered_katakana(
    dictionary: &Dictionary,
    token: &Token,
) -> Option<String> {
    if token.is(pos::NOUN_PROPER_PERSON) || token.is(pos::NOUN_PROPER_PLACE) {
        return None;
    }
    let chars: Vec<char> = token.surface.chars().collect();
    if chars.len() < MIN_SPLIT_SURFACE_CHARS || !chars.iter().all(|&c| is_katakana_char(c)) {
        return None;
    }
    let steps = best_segmentation(dictionary, &chars);
    let glosses = backtrack_glosses(&steps)?;
    (glosses.len() >= 2).then(|| glosses.join(" "))
}

fn best_segmentation(dictionary: &Dictionary, chars: &[char]) -> Vec<Option<KatakanaSplitStep>> {
    let mut steps: Vec<Option<KatakanaSplitStep>> = vec![None; chars.len() + 1];
    steps[0] = Some(KatakanaSplitStep { parts: 0, squared_length: 0, from: 0, gloss: String::new() });
    for start in 0..chars.len() {
        let Some(reached) = steps[start].clone() else { continue };
        for end in start + 1..=chars.len() {
            let part = &chars[start..end];
            if part[0] == 'ー' || part.len() < MIN_SPLIT_PART_CHARS {
                continue;
            }
            let Some(gloss) = katakana_part_gloss(dictionary, part) else { continue };
            let candidate = KatakanaSplitStep {
                parts: reached.parts + 1,
                squared_length: reached.squared_length + part.len() * part.len(),
                from: start,
                gloss,
            };
            if steps[end].as_ref().is_none_or(|current| candidate.is_better_than(current)) {
                steps[end] = Some(candidate);
            }
        }
    }
    steps
}

fn backtrack_glosses(steps: &[Option<KatakanaSplitStep>]) -> Option<Vec<&str>> {
    let mut glosses = Vec::new();
    let mut end = steps.len() - 1;
    while end > 0 {
        let step = steps[end].as_ref()?;
        glosses.push(step.gloss.as_str());
        end = step.from;
    }
    glosses.reverse();
    Some(glosses)
}

pub(super) fn dictionary_korean(token: &Token, korean: &str) -> String {
    match crate::transfer::humble_pronoun::humble_korean(token, korean) {
        Some(humble) => humble.to_owned(),
        None => respelled_loan_entry(token, korean).unwrap_or_else(|| korean.to_owned()),
    }
}
