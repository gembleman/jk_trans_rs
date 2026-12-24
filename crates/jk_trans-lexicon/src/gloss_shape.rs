use jk_trans_text::hangul::is_hangul_syllable;
use jk_trans_text::kana_char::is_katakana_char;
use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use crate::conjugate::PredKind;
use crate::hangul::{self, jong};

const GENITIVE_CHAR: char = '의';
const ADVERBIAL_CASE_CHAR: char = '로';

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SentenceMark {
    #[default]
    Auto,
    Not,
    Yes,
    Adverbial,
    NounKey,
}

impl SentenceMark {
    pub fn by_key(self, japanese: &str) -> Self {
        let last = japanese.trim_end_matches('ー').chars().next_back();
        let ends_noun = last
            .is_some_and(|last| is_unified_kanji_or_repeat_mark(last) || is_katakana_char(last));
        if self == Self::Auto && ends_noun { Self::NounKey } else { self }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GlossShape(u32);

impl GlossShape {
    pub const EMPTY: Self = Self(1 << 0);
    pub const PUNCT: Self = Self(1 << 1);
    pub const HAS_SPACE: Self = Self(1 << 2);
    pub const PREDICATE: Self = Self(1 << 3);
    pub const NOUN_COPULA: Self = Self(1 << 4);
    pub const HONORIFIC_SI: Self = Self(1 << 5);
    pub const ADVERB_I: Self = Self(1 << 6);
    pub const HANGUL: Self = Self(1 << 7);
    pub const HANGUL_JAMO: Self = Self(1 << 8);
    pub const SENTENCE: Self = Self(1 << 9);

    pub fn of_marked(korean: &str, mark: SentenceMark) -> Self {
        let mut bits = 0_u32;
        let mut punct = false;
        let mut space = false;
        let mut syllable = false;
        let mut jamo = false;
        for character in korean.chars() {
            if is_hangul_syllable(character) {
                syllable = true;
                continue;
            }
            if ('ㄱ'..='ㆎ').contains(&character) {
                jamo = true;
            }
            punct = punct || is_punctuation_char(character);
            space = space || character.is_whitespace();
        }
        if korean.is_empty() {
            bits |= Self::EMPTY.0;
        }
        if punct {
            bits |= Self::PUNCT.0;
        }
        if space {
            bits |= Self::HAS_SPACE.0;
        }
        if is_predicate(korean) {
            bits |= Self::PREDICATE.0;
        }
        if is_noun_copula(korean) {
            bits |= Self::NOUN_COPULA.0;
        }
        if korean.ends_with("시다") {
            bits |= Self::HONORIFIC_SI.0;
        }
        if korean.ends_with(['이', '히']) {
            bits |= Self::ADVERB_I.0;
        }
        if syllable {
            bits |= Self::HANGUL.0;
        }
        if syllable || jamo {
            bits |= Self::HANGUL_JAMO.0;
        }
        let sentence = match mark {
            SentenceMark::Auto => ends_like_sentence(korean),
            SentenceMark::Not => false,
            SentenceMark::Yes => true,
            SentenceMark::Adverbial => ends_like_finite_sentence(korean),
            SentenceMark::NounKey => ends_like_sentence(korean) && !ends_like_noun(korean),
        };
        if sentence {
            bits |= Self::SENTENCE.0;
        }
        Self(bits)
    }

    pub fn of(korean: &str) -> Self {
        Self::of_marked(korean, SentenceMark::Auto)
    }

    #[allow(dead_code)]
    pub fn bits(self) -> u32 {
        self.0
    }

    pub fn from_bits(bits: u32) -> Option<Self> {
        let first_unknown_bit = Self::SENTENCE.0 << 1;
        (bits < first_unknown_bit).then_some(Self(bits))
    }

    #[inline]
    pub fn has(self, bit: Self) -> bool {
        self.0 & bit.0 != 0
    }
}

fn is_punctuation_char(character: char) -> bool {
    character.is_ascii_punctuation()
        || matches!(
            character,
            '、' | '。' | '！' | '？' | '…' | '「' | '」' | '『' | '』' | '（' | '）' | '［' | '］'
                | '｛' | '｝' | '【' | '】' | '〔' | '〕' | '〈' | '〉' | '《' | '》' | '・' | '：' | '；'
                | '，' | '．' | '“' | '”' | '‘' | '’' | '〜' | '～'
        )
}

const MIDDLE_DOT: char = '・';

pub fn contains_punctuation(text: &str) -> bool {
    let mut previous: Option<char> = None;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if is_punctuation_char(character) {
            let interior_middle_dot = character == MIDDLE_DOT
                && previous.is_some_and(|before| !is_punctuation_char(before))
                && characters.peek().is_some_and(|&next| !is_punctuation_char(next));
            if !interior_middle_dot {
                return true;
            }
        }
        previous = Some(character);
    }
    false
}

pub fn has_hangul_syllable(text: &str) -> bool {
    text.chars().any(is_hangul_syllable)
}

pub fn is_predicate(text: &str) -> bool {
    text.ends_with('다')
}

pub fn is_noun_copula(korean: &str) -> bool {
    korean.strip_suffix("이다").is_some_and(|noun| !noun.is_empty())
}

pub fn strip_predicate(text: &str) -> Option<&str> {
    text.strip_suffix('다')
}

pub fn stem_ends_copula_i(stem_text: &str) -> bool {
    stem_text.ends_with('이')
}

pub fn copula_root(korean: &str) -> Option<&str> {
    korean.strip_suffix("이다").filter(|root| has_hangul_syllable(root))
}

pub fn copula_body(korean: &str) -> Option<&str> {
    korean.strip_suffix("이다")
}

pub fn hada_root(korean: &str) -> Option<&str> {
    korean.strip_suffix("하다")
}

pub fn is_a_hada(korean: &str) -> bool {
    korean.ends_with("아하다") || korean.ends_with("어하다") || korean.ends_with("워하다")
}

pub fn jeok_head(korean: &str) -> Option<&str> {
    korean.strip_suffix("적인").or_else(|| korean.strip_suffix('적'))
}

pub fn ham_head(korean: &str) -> Option<&str> {
    korean.strip_suffix('함').filter(|head| has_hangul_syllable(head))
}

pub fn ends_adnominal(korean: &str) -> bool {
    korean.ends_with(['한', '은', '운', '인', '른'])
}

pub fn is_adnominal_candidate(korean: &str) -> bool {
    let coda = hangul::last_syllable(korean).map(|syllable| syllable.jong);
    korean.ends_with(GENITIVE_CHAR) || matches!(coda, Some(jong::N | jong::L))
}

pub fn is_adverbial_candidate(korean: &str) -> bool {
    korean.ends_with(ADVERBIAL_CASE_CHAR)
}

pub fn ends_chae(korean: &str) -> bool {
    korean.ends_with('채')
}

pub fn ends_keep_chae(korean: &str) -> bool {
    korean.ends_with("둔 채")
}

pub fn starts_keizoku(korean: &str) -> bool {
    korean.starts_with("계속 ")
}

pub fn ends_direction(korean: &str) -> bool {
    korean.ends_with('쪽')
}

pub fn ends_come_honorific(stem_text: &str) -> bool {
    stem_text.ends_with("오시")
}

pub fn people_count_head(korean: &str) -> Option<&str> {
    korean.strip_suffix(" 명")
}

pub fn starts_mutual(text: &str) -> bool {
    text.starts_with("서로 ")
}

pub fn is_eopda_adverb_root(stem_text: &str) -> bool {
    let potential_negative = ["수 없", "수는 없", "수도 없"]
        .iter()
        .any(|tail| stem_text.ends_with(tail));
    stem_text.ends_with("없") && !potential_negative
}

pub fn is_comparison_gat_adverb_root(stem_text: &str) -> bool {
    ["와 같", "과 같"].iter().any(|tail| stem_text.ends_with(tail))
}

fn ends_like_sentence(korean: &str) -> bool {
    ["다", "요", "니다", "까", "세요", "어", "아", "지", "네", "봐"]
        .iter()
        .any(|suffix| korean.ends_with(suffix))
}

fn ends_like_noun(korean: &str) -> bool {
    korean.strip_suffix(['어', '아', '지', '네']).is_some_and(|head| {
        !hangul::last_syllable(head)
            .is_some_and(|syllable| matches!(syllable.jong, jong::SS | jong::BS))
    })
}

fn ends_like_finite_sentence(korean: &str) -> bool {
    let connective_nikka = korean.ends_with("니까")
        && !korean.ends_with("습니까")
        && !korean.ends_with("입니까");
    korean.ends_with(['다', '요', '까']) && !connective_nikka
}

pub fn is_hangul_words(text: &str) -> bool {
    let is_syllable = is_hangul_syllable;
    text.split(' ').all(|word| !word.is_empty() && word.chars().all(is_syllable))
}

pub fn is_inflectable_phrase(korean: &str, kind: PredKind) -> bool {
    let words: Vec<&str> = korean.split(' ').collect();
    if words.len() < 2 || words.iter().any(|word| word.is_empty()) {
        return false;
    }
    if !is_hangul_words(korean) {
        return false;
    }
    let last = words.last().expect("words.len() >= 2");
    if !is_predicate(last) {
        return false;
    }
    if !last.ends_with("이다") {
        return true;
    }
    kind == PredKind::Action
        && *last != "이다"
        && !COPULA_NOUN_SUFFIXES.iter().any(|suffix| last.ends_with(suffix))
}

const COPULA_NOUN_SUFFIXES: [&str; 9] = [
    "것이다", "때문이다", "사람이다", "서이다", "뿐이다", "셈이다", "터이다", "편이다", "정도이다",
];
