use jk_trans_text::kanji_char::is_unified_kanji;
use std::collections::HashSet;
use std::sync::LazyLock;

const MIN_HAN: usize = 4;
const MIN_TABLE_HITS: usize = 2;
const TABLE_HAN_PERCENT: usize = 20;

static CHINESE_ONLY_HAN: LazyLock<HashSet<char>> = LazyLock::new(|| {
    include_str!("../data/analysis/chinese_only_han.txt")
        .chars()
        .filter(|c| is_unified_kanji(*c))
        .collect()
});

fn is_kana(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30FF}' | '\u{31F0}'..='\u{31FF}' | '\u{FF66}'..='\u{FF9F}')
}

pub fn is_chinese_line(line: &str) -> bool {
    if line.chars().any(is_kana) {
        return false;
    }
    let han = line.chars().filter(|c| is_unified_kanji(*c)).count();
    if han < MIN_HAN {
        return false;
    }
    let hits = line.chars().filter(|c| CHINESE_ONLY_HAN.contains(c)).count();
    hits >= MIN_TABLE_HITS || hits * 100 >= han * TABLE_HAN_PERCENT
}
