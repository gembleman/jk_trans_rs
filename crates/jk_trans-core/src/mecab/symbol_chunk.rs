use std::ops::Range;

use jk_trans_text::nfkc::normalize_key;

use crate::transfer::normalize::NormalizedToken;
use crate::token::Token;

#[derive(Clone, Copy)]
enum Mark {
    Period,
    Comma,
    BracketOpen,
    BracketClose,
    Other,
}

impl Mark {
    fn of(character: char) -> Mark {
        match character {
            '。' | '!' | '?' => Mark::Period,
            '、' => Mark::Comma,
            '(' | '「' | '『' | '【' | '〈' | '《' | '〔' => Mark::BracketOpen,
            ')' | '」' | '』' | '】' | '〉' | '》' | '〕' => Mark::BracketClose,
            _ => Mark::Other,
        }
    }

    fn stands_alone(self) -> bool {
        !matches!(self, Mark::Other)
    }
}

fn source_only_mark(character: char) -> bool {
    !character.is_ascii() && Mark::of(character).stands_alone()
}

const fn is_drawn_symbol(character: char) -> bool {
    matches!(character, '\u{2190}'..='\u{2BFF}')
}

pub fn split_symbol_chunk(
    source: &str,
    range: Range<usize>,
    normalized: &str,
) -> Option<Vec<NormalizedToken>> {
    let holds_symbol = normalized.chars().any(|character| source_only_mark(character) || is_drawn_symbol(character));
    if !holds_symbol || normalized.chars().any(char::is_alphanumeric) {
        return None;
    }
    let mut pieces: Vec<(Mark, Range<usize>)> = Vec::new();
    for (at, character) in source.char_indices() {
        let mut buffer = [0u8; 4];
        let key = normalize_key(character.encode_utf8(&mut buffer));
        let mut keys = key.chars();
        let mark = match (keys.next(), keys.next()) {
            (Some(only), None) => Mark::of(only),
            _ => Mark::Other,
        };
        let end = range.start + at + character.len_utf8();
        match pieces.last_mut() {
            Some((Mark::Other, piece)) if !mark.stands_alone() => piece.end = end,
            _ => pieces.push((mark, range.start + at..end)),
        }
    }
    let token_of = |(mark, piece): (Mark, Range<usize>)| {
        let surface = normalize_key(&source[piece.start - range.start..piece.end - range.start]);
        NormalizedToken {
            token: Token {
                surface: surface.as_ref().into(),
                lemma: surface.as_ref().into(),
                pos: match mark {
                    Mark::Period => pos!("補助記号-句点"),
                    Mark::Comma => pos!("補助記号-読点"),
                    Mark::BracketOpen => pos!("補助記号-括弧開"),
                    Mark::BracketClose => pos!("補助記号-括弧閉"),
                    Mark::Other => pos!("補助記号-一般"),
                },
                goshu: "記号",
                ..Token::default()
            },
            source_range: piece,
        }
    };
    Some(pieces.into_iter().map(token_of).collect())
}
