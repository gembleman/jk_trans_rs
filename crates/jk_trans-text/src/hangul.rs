const SYLLABLE_BASE: u32 = 0xAC00;
const SYLLABLE_LAST: u32 = 0xD7A3;
const JUNG_COUNT: u32 = 21;
const JONG_COUNT: u32 = 28;

pub mod cho {
    pub const G: u8 = 0;
    pub const GG: u8 = 1;
    pub const N: u8 = 2;
    pub const D: u8 = 3;
    pub const DD: u8 = 4;
    pub const R: u8 = 5;
    pub const B: u8 = 7;
    pub const BB: u8 = 8;
    pub const S: u8 = 9;
    pub const SS: u8 = 10;
    pub const NG: u8 = 11;
    pub const J: u8 = 12;
    pub const JJ: u8 = 13;
    pub const CH: u8 = 14;
    pub const K: u8 = 15;
    pub const T: u8 = 16;
    pub const P: u8 = 17;
    pub const H: u8 = 18;
}

pub mod jung {
    pub const A: u8 = 0;
    pub const AE: u8 = 1;
    pub const YA: u8 = 2;
    pub const YAE: u8 = 3;
    pub const EO: u8 = 4;
    pub const E: u8 = 5;
    pub const YEO: u8 = 6;
    pub const YE: u8 = 7;
    pub const O: u8 = 8;
    pub const WA: u8 = 9;
    pub const WAE: u8 = 10;
    pub const OE: u8 = 11;
    pub const YO: u8 = 12;
    pub const U: u8 = 13;
    pub const WO: u8 = 14;
    pub const YU: u8 = 17;
    pub const EU: u8 = 18;
    pub const I: u8 = 20;
}

pub mod jong {
    pub const NONE: u8 = 0;
    pub const G: u8 = 1;
    pub const N: u8 = 4;
    pub const NH: u8 = 6;
    pub const D: u8 = 7;
    pub const L: u8 = 8;
    pub const LM: u8 = 10;
    pub const M: u8 = 16;
    pub const B: u8 = 17;
    pub const BS: u8 = 18;
    pub const S: u8 = 19;
    pub const SS: u8 = 20;
    pub const NG: u8 = 21;
    pub const T: u8 = 25;
    pub const H: u8 = 27;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Syllable {
    pub cho: u8,
    pub jung: u8,
    pub jong: u8,
}

impl Syllable {
    pub const fn new(cho: u8, jung: u8, jong: u8) -> Self {
        Self { cho, jung, jong }
    }

    pub fn from_char(ch: char) -> Option<Self> {
        let code = ch as u32;
        if !(SYLLABLE_BASE..=SYLLABLE_LAST).contains(&code) {
            return None;
        }
        let offset = code - SYLLABLE_BASE;
        Some(Self {
            cho: (offset / (JUNG_COUNT * JONG_COUNT)) as u8,
            jung: ((offset / JONG_COUNT) % JUNG_COUNT) as u8,
            jong: (offset % JONG_COUNT) as u8,
        })
    }

    pub fn to_char(self) -> char {
        let code = SYLLABLE_BASE
            + (u32::from(self.cho) * JUNG_COUNT + u32::from(self.jung)) * JONG_COUNT
            + u32::from(self.jong);
        char::from_u32(code).expect("valid Hangul syllable")
    }

    pub const fn with_jong(self, jong: u8) -> Self {
        Self { jong, ..self }
    }

    pub const fn with_jung(self, jung: u8) -> Self {
        Self { jung, ..self }
    }
}

pub fn is_hangul_syllable(character: char) -> bool {
    ('가'..='힣').contains(&character)
}

pub fn initial_sound_syllable(syllable: Syllable) -> Syllable {
    let iotized = matches!(
        syllable.jung,
        jung::YA | jung::YEO | jung::YE | jung::YO | jung::YU | jung::I
    );
    let initial = match syllable.cho {
        cho::R if iotized => cho::NG,
        cho::R => cho::N,
        cho::N if iotized => cho::NG,
        other => other,
    };
    Syllable::new(initial, syllable.jung, syllable.jong)
}

fn name_convention_syllable(syllable: Syllable, at_token_start: bool) -> Syllable {
    let syllable = match (syllable.cho, syllable.jung) {
        (cho::SS, jung::EU) => Syllable::new(cho::CH, jung::EU, syllable.jong),
        (cho::J | cho::JJ | cho::CH, vowel) => {
            Syllable::new(syllable.cho, plain_vowel_after_affricate(vowel), syllable.jong)
        }
        _ => syllable,
    };
    if at_token_start { plain_series_initial(syllable) } else { syllable }
}

pub fn plain_series_initial(syllable: Syllable) -> Syllable {
    let initial = match syllable.cho {
        cho::K | cho::GG => cho::G,
        cho::T | cho::DD => cho::D,
        cho::P | cho::BB => cho::B,
        cho::CH | cho::JJ => cho::J,
        cho::SS => cho::S,
        other => other,
    };
    Syllable::new(initial, syllable.jung, syllable.jong)
}

fn plain_vowel_after_affricate(vowel: u8) -> u8 {
    match vowel {
        jung::YA => jung::A,
        jung::YEO => jung::EO,
        jung::YO => jung::O,
        jung::YU => jung::U,
        other => other,
    }
}

pub fn name_convention_fold(text: &str, token_starts: &[usize]) -> String {
    text.chars()
        .enumerate()
        .map(|(index, ch)| {
            let at_token_start = token_starts.contains(&index);
            Syllable::from_char(ch)
                .map_or(ch, |syllable| name_convention_syllable(syllable, at_token_start).to_char())
        })
        .collect()
}

pub fn last_syllable(text: &str) -> Option<Syllable> {
    text.chars().next_back().and_then(Syllable::from_char)
}

pub fn replace_last(text: &str, syllable: Syllable) -> String {
    let mut chars: Vec<char> = text.chars().collect();
    if let Some(last) = chars.last_mut() {
        *last = syllable.to_char();
    }
    chars.into_iter().collect()
}

pub fn concat(first: &str, second: &str) -> String {
    let mut joined = String::with_capacity(first.len() + second.len());
    joined.push_str(first);
    joined.push_str(second);
    joined
}

pub fn set_last_jong(text: &str, jong: u8) -> String {
    match last_syllable(text) {
        Some(syllable) => replace_last(text, syllable.with_jong(jong)),
        None => text.to_owned(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Coda {
    None,
    Rieul,
    Other,
}

fn is_unit_symbol(character: char) -> bool {
    character.is_ascii_alphabetic()
        || matches!(character, '/' | 'µ' | 'μ' | '°' | '%' | '℃' | '℉' | 'Ω' | '²' | '³' | '㎟'..='㎦')
}

const NUMERAL_SCALES: [char; 6] = ['십', '백', '천', '만', '억', '조'];
const VAGUE_NUMERALS: [&str; 2] = ["수", "몇"];

pub fn trailing_numeral(text: &str) -> &str {
    let trimmed = text.trim_end();
    let unscaled = trimmed.trim_end_matches(NUMERAL_SCALES).trim_end();
    let last_word = unscaled.split_whitespace().next_back().unwrap_or("");
    let numeral_length = if unscaled.ends_with(|ch: char| ch.is_ascii_digit()) {
        1
    } else if VAGUE_NUMERALS.contains(&last_word) {
        last_word.len()
    } else {
        return "";
    };
    &trimmed[unscaled.len() - numeral_length..]
}

pub fn trailing_unit(text: &str) -> Option<&str> {
    let trimmed = text.trim_end();
    let start = trimmed.char_indices().rev().take_while(|(_, ch)| is_unit_symbol(*ch)).last()?.0;
    let (head, unit) = trimmed.split_at(start);
    let spelled = unit.bytes().all(|byte| byte.is_ascii_alphabetic());
    (!spelled || !trailing_numeral(head).is_empty()).then_some(unit)
}

pub fn trailing_latin_letters(text: &str) -> &str {
    let trimmed = text.trim_end();
    &trimmed[trimmed.trim_end_matches(|ch: char| ch.is_ascii_alphabetic()).len()..]
}

const LATIN_RIEUL_ENDINGS: [&str; 2] = ["l", "le"];
const LATIN_CLOSED_ENDINGS: [&str; 16] =
    ["m", "n", "ng", "ack", "eck", "ick", "ock", "uck", "ne", "me", "pp", "oup", "ook", "out", "pod", "type"];
const LATIN_OPEN_SHORT_ENDINGS: [&str; 3] = ["ub", "ib", "ak"];
const LATIN_SPELLED_WORD_LETTERS: usize = 3;
const CAPITAL_WORD_LETTERS: usize = 4;
const HYPHENATED_CAPITAL_WORD_LETTERS: usize = 3;
const UNPRONOUNCEABLE_CONSONANT_RUN: usize = 3;

fn is_latin_vowel(letter: u8) -> bool {
    matches!(letter, b'a' | b'e' | b'i' | b'o' | b'u')
}

fn trailing_latin_word(text: &str) -> Option<&str> {
    let letters = &text[text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic()).len()..];
    let word = &letters[letters.rfind(|ch: char| ch.is_ascii_uppercase()).unwrap_or(0)..];
    (word.len() >= LATIN_SPELLED_WORD_LETTERS && word.ends_with(|ch: char| ch.is_ascii_lowercase()))
        .then_some(word)
}

fn is_capital_vowel(letter: u8) -> bool {
    letter.is_ascii_uppercase() && is_latin_vowel(letter.to_ascii_lowercase())
}

fn follows_hyphenated_initial(head: &str) -> bool {
    head.strip_suffix('-').is_some_and(|before| {
        let initial = trailing_latin_letters(before);
        before.ends_with(initial) && initial.len() == 1
    })
}

fn trailing_capital_word(text: &str) -> Option<&str> {
    let start = text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic()).len();
    let (head, word) = text.split_at(start);
    let letters = word.as_bytes();
    let vowels = letters.iter().filter(|letter| is_capital_vowel(**letter)).count();
    let pronounceable = vowels > 0
        && letters.iter().all(u8::is_ascii_uppercase)
        && letters
            .split(|letter| is_capital_vowel(*letter) || *letter == b'Y')
            .all(|consonants| consonants.len() < UNPRONOUNCEABLE_CONSONANT_RUN);
    if !pronounceable {
        return None;
    }
    let hyphenated = word.len() >= HYPHENATED_CAPITAL_WORD_LETTERS && follows_hyphenated_initial(head);
    let syllabic = word.len() >= CAPITAL_WORD_LETTERS
        && match letters {
            [.., before, vowel, b'P'] if vowels == 1 => {
                !is_capital_vowel(*before) && is_capital_vowel(*vowel)
            }
            _ => vowels > 1 && (!word.ends_with('R') || word.ends_with("ER")),
        };
    (hyphenated || syllabic).then_some(word)
}

fn closes_on_short_vowel(word: &str) -> bool {
    let [head @ .., before, vowel, stop] = word.as_bytes() else {
        return false;
    };
    let short = matches!(stop, b'p' | b't' | b'k' | b'c' | b'b') && is_latin_vowel(*vowel) && !is_latin_vowel(*before);
    let monosyllable = !head.iter().chain([before]).any(|letter| is_latin_vowel(*letter) || *letter == b'y');
    short
        && !LATIN_OPEN_SHORT_ENDINGS.iter().any(|ending| word.ends_with(ending))
        && !(word.ends_with("it") && monosyllable)
}

fn latin_word_coda(word: &str) -> Coda {
    let word = word.to_ascii_lowercase();
    if LATIN_RIEUL_ENDINGS.iter().any(|ending| word.ends_with(ending)) {
        Coda::Rieul
    } else if LATIN_CLOSED_ENDINGS.iter().any(|ending| word.ends_with(ending)) || closes_on_short_vowel(&word) {
        Coda::Other
    } else {
        Coda::None
    }
}

fn is_spoken_sign(character: char) -> bool {
    matches!(character, '+' | '＋')
}

fn glossed_hangul(text: &str) -> Option<&str> {
    let (word, original) = text.trim_end().strip_suffix(')')?.rsplit_once('(')?;
    let word = word.trim_end_matches(['”', '’', '"', '\'']);
    (!original.is_empty() && word.ends_with(is_hangul_syllable)).then_some(word)
}

pub fn coda(text: &str) -> Coda {
    let text = glossed_hangul(text).unwrap_or(text);
    let Some((at, ch)) = text
        .char_indices()
        .rev()
        .find(|(_, ch)| {
            Syllable::from_char(*ch).is_some()
                || crate::letters::is_alphanumeric(*ch)
                || is_spoken_sign(*ch)
        })
    else {
        return Coda::None;
    };
    if let Some(syllable) = Syllable::from_char(ch) {
        return match syllable.jong {
            jong::NONE => Coda::None,
            jong::L => Coda::Rieul,
            _ => Coda::Other,
        };
    }
    let spoken = &text[..at + ch.len_utf8()];
    if let Some(word) = trailing_latin_word(spoken).or_else(|| trailing_capital_word(spoken)) {
        return latin_word_coda(word);
    }
    if ch == 'R' {
        return Coda::Rieul;
    }
    match ch.to_ascii_lowercase() {
        '1' | '7' | '8' => Coda::Rieul,
        '0' | '3' | '6' | '〇' => Coda::Other,
        '一' | '壱' | '壹' | '七' | '柒' | '八' | '捌' => Coda::Rieul,
        '三' | '参' | '參' | '六' | '陸' | '十' | '拾' | '百' | '佰' | '陌' | '千' | '仟' | '阡' | '万' | '萬'
        | '億' | '零' | '京' => Coda::Other,
        'l' => Coda::Rieul,
        'm' | 'n' => Coda::Other,
        'ε' | 'Ε' | 'ο' | 'Ο' | 'υ' | 'Υ' => Coda::Other,
        _ => Coda::None,
    }
}

pub fn has_coda(text: &str) -> bool {
    coda(text) != Coda::None
}

pub fn josa<'a>(text: &str, with_coda: &'a str, without_coda: &'a str) -> &'a str {
    if has_coda(text) {
        with_coda
    } else {
        without_coda
    }
}

pub fn josa_ro(text: &str) -> &'static str {
    match coda(text) {
        Coda::Other => "으로",
        Coda::None | Coda::Rieul => "로",
    }
}
