pub fn is_unified_kanji(character: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&character)
}

pub fn is_unified_kanji_or_repeat_mark(character: char) -> bool {
    is_unified_kanji(character) || character == '々'
}

pub fn is_ideograph_or_repeat_mark(character: char) -> bool {
    matches!(
        character,
        '\u{3400}'..='\u{4DBF}' | '\u{F900}'..='\u{FAFF}' | '\u{20000}'..='\u{3FFFF}'
    ) || is_unified_kanji_or_repeat_mark(character)
}
