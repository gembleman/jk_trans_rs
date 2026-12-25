named_enum! {
    CharClass {
        Kana = "kana",
        Hiragana = "hiragana",
        Kanji = "kanji",
        Alnum = "alnum",
        Break = "break",
        Feeling = "feeling",
    }
}

pub const fn is_kana(character: char) -> bool {
    matches!(character,
        '\u{3041}'..='\u{3096}'
        | '\u{309D}'..='\u{309E}'
        | '\u{30A1}'..='\u{30FA}'
        | '\u{30FD}'..='\u{30FE}'
    )
}

pub const fn is_hiragana(character: char) -> bool {
    matches!(character, '\u{3041}'..='\u{3096}')
}

pub const fn is_kanji(character: char) -> bool {
    matches!(character, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々')
}

pub const fn is_emoji_joiner(character: char) -> bool {
    matches!(character, '\u{200D}' | '\u{FE0F}')
}

pub const fn is_pictograph(character: char) -> bool {
    matches!(character, '\u{1F000}'..='\u{1FAFF}' | '\u{E000}'..='\u{F8FF}')
}

pub const fn is_heart_or_note(character: char) -> bool {
    matches!(character, '\u{2669}'..='\u{266C}' | '♡' | '♥' | '\u{2763}'..='\u{2765}')
}

pub const fn is_feeling_mark(character: char) -> bool {
    is_heart_or_note(character) || is_pictograph(character) || is_emoji_joiner(character)
}

pub fn is_alnum(character: char) -> bool {
    jk_trans_text_base::letters::is_alphanumeric(character)
}

pub fn is_break(character: char) -> bool {
    !is_alnum(character)
}

impl CharClass {
    pub fn contains(self, character: char) -> bool {
        match self {
            CharClass::Kana => is_kana(character),
            CharClass::Hiragana => is_hiragana(character),
            CharClass::Kanji => is_kanji(character),
            CharClass::Alnum => is_alnum(character),
            CharClass::Break => is_break(character),
            CharClass::Feeling => is_feeling_mark(character),
        }
    }
}
