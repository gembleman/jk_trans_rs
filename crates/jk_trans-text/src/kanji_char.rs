pub fn is_unified_kanji(character: char) -> bool {
    ('\u{4E00}'..='\u{9FFF}').contains(&character)
}

pub fn is_unified_kanji_or_repeat_mark(character: char) -> bool {
    is_unified_kanji(character) || character == '々'
}
