use super::*;
use crate::token::joined_surface;
use crate::transfer::stretched_kana::{INTERJECTION_POS, is_sokuon_only, single_kana_run, stretched_entry};

fn stretched_tail_end(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    head: usize,
) -> Option<usize> {
    let tail_kana = single_kana_run(&tokens.get(head + 1)?.surface)?;
    let mut surface = String::new();
    let mut merged_end = None;
    let continues_stretch = |token: &Token| {
        single_kana_run(&token.surface) == Some(tail_kana) || is_sokuon_only(&token.surface)
    };
    let run_end = tokens.joined_run_end(document, head, tokens.len(), continues_stretch);
    for end in head + 1..run_end {
        if surface.is_empty() {
            surface.push_str(&tokens[head].surface);
        }
        surface.push_str(&tokens[end].surface);
        if stretched_entry(dictionary, &surface, INTERJECTION_POS).is_some() {
            merged_end = Some(end);
        }
        if is_sokuon_only(&tokens[end].surface) {
            break;
        }
    }
    merged_end
}

pub fn merge_stretched_kana(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    let mut head = 0;
    while head + 1 < tokens.len() {
        let Some(end) = stretched_tail_end(tokens, document, dictionary, head) else {
            head += 1;
            continue;
        };
        let parts = &tokens[head..=end];
        let surface: TokenText = joined_surface(parts).into();
        let kana: Arc<str> = parts.iter().map(|part| part.kana.as_ref()).collect::<String>().into();
        tokens[head] = Token {
            pos: pos!("感動詞-一般"),
            lemma: surface.clone().into(),
            surface,
            kana,
            ..Token::default()
        };
        for tail in head + 1..=end {
            tokens.vacate_moved_into(tail, head);
        }
        head = end + 1;
    }
}
