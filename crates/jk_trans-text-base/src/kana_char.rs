use std::str::CharIndices;

const KANA_SCRIPT_OFFSET: u32 = 0x60;

const VOWEL_ROWS: [(&str, char); 5] = [
    ("ぁあゕかがさざただなはばぱまゃやらゎわ", 'あ'),
    ("ぃいきぎしじちぢにひびぴみりゐ", 'い'),
    ("ぅうゔくぐすずつづぬふぶぷむゅゆる", 'う'),
    ("ぇえゖけげせぜてでねへべぺめれゑ", 'え'),
    ("ぉおこごそぞとどのほぼぽもょよろを", 'お'),
];
const FIRST_VOWELED: u32 = 'ぁ' as u32;
const VOWELED_SPAN: usize = ('ゖ' as u32 - FIRST_VOWELED) as usize + 1;
const HIRAGANA_UTF8_LEN: usize = 'ぁ'.len_utf8();
const HIRAGANA_VOWELS: [Option<char>; VOWELED_SPAN] = vowels_by_code_point();

const fn vowels_by_code_point() -> [Option<char>; VOWELED_SPAN] {
    let mut table = [None; VOWELED_SPAN];
    let mut row = 0;
    while row < VOWEL_ROWS.len() {
        let (kana, vowel) = VOWEL_ROWS[row];
        let bytes = kana.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            let high = (bytes[at] & 0x0F) as u32;
            let middle = (bytes[at + 1] & 0x3F) as u32;
            let low = (bytes[at + 2] & 0x3F) as u32;
            let code = (high << 12) | (middle << 6) | low;
            table[(code - FIRST_VOWELED) as usize] = Some(vowel);
            at += HIRAGANA_UTF8_LEN;
        }
        row += 1;
    }
    table
}

pub fn hiragana_vowel(character: char) -> Option<char> {
    let offset = u32::from(character).checked_sub(FIRST_VOWELED)?;
    HIRAGANA_VOWELS.get(offset as usize).copied().flatten()
}

pub fn katakana_to_hiragana(ch: char) -> char {
    match ch {
        'ァ'..='ヶ' => char::from_u32(ch as u32 - KANA_SCRIPT_OFFSET).unwrap_or(ch),
        _ => ch,
    }
}

pub fn hiragana_to_katakana(ch: char) -> char {
    match ch {
        'ぁ'..='ゖ' => char::from_u32(ch as u32 + KANA_SCRIPT_OFFSET).unwrap_or(ch),
        _ => ch,
    }
}

pub fn is_small_vowel(character: char) -> bool {
    matches!(character, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ')
}

pub fn is_long_mark(character: char) -> bool {
    matches!(character, 'ー' | '〜' | '~')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KanaScript {
    Hiragana,
    Katakana,
}

impl KanaScript {
    pub fn of(character: char) -> Option<Self> {
        match character {
            'ぁ'..='ゖ' => Some(Self::Hiragana),
            'ァ'..='ヺ' => Some(Self::Katakana),
            _ => None,
        }
    }
}

pub fn is_kana_or_long_vowel_mark(character: char) -> bool {
    matches!(character, 'ぁ'..='ゖ' | 'ァ'..='ヺ' | 'ー')
}

pub fn is_kana_spelling(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_kana_or_long_vowel_mark)
}

pub fn is_katakana_char(character: char) -> bool {
    matches!(character, 'ァ'..='ヺ' | 'ー')
}

pub fn is_katakana_spelling(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_katakana_char)
}

pub fn is_hiragana_name(word: &str) -> bool {
    let mut letters = word.chars().filter(|&ch| !is_long_mark(ch)).peekable();
    letters.peek().is_some() && letters.all(|ch| KanaScript::of(ch) == Some(KanaScript::Hiragana))
}

pub struct NameKeyChars<'a> {
    chars: CharIndices<'a>,
    vowel: Option<char>,
}

impl Iterator for NameKeyChars<'_> {
    type Item = (usize, char);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (at, character) = self.chars.next()?;
            if is_long_mark(character) {
                continue;
            }
            let hiragana = katakana_to_hiragana(character);
            let vowel = hiragana_vowel(hiragana);
            if is_small_vowel(hiragana) && vowel.is_some() && vowel == self.vowel {
                continue;
            }
            self.vowel = vowel;
            return Some((at, hiragana));
        }
    }
}

pub fn name_key_chars(text: &str) -> NameKeyChars<'_> {
    NameKeyChars { chars: text.char_indices(), vowel: None }
}
