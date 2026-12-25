use super::*;
use crate::token::joined_surface;
use crate::transfer::stretched_kana::{
    INTERJECTION_POS, is_sokuon_only, single_kana_run, stretched_entry, without_sokuon,
};

fn stretched_tail_end(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    head: usize,
) -> Option<usize> {
    let tail_kana = single_kana_run(&tokens.get(head + 1)?.surface)?;
    let longest_key_chars = dictionary.longest_key_chars();
    let continues_stretch = |end: &usize| {
        let part = &tokens[*end].surface;
        (single_kana_run(part) == Some(tail_kana) || is_sokuon_only(part))
            && !tokens.gap_before(document, *end)
    };
    let mut surface = tokens[head].surface.to_string();
    let mut surface_chars = surface.chars().count();
    let mut past_every_key = false;
    let mut merged_end = None;
    for end in (head + 1..tokens.len()).take_while(continues_stretch) {
        let part: &str = &tokens[end].surface;
        surface.push_str(part);
        surface_chars += part.chars().count();
        let readable = past_every_key
            || stretched_entry(dictionary, &surface, INTERJECTION_POS).is_some();
        if readable {
            merged_end = Some(end);
        }
        let sokuon = without_sokuon(&surface).1;
        past_every_key |= surface_chars - usize::from(sokuon) > longest_key_chars;
        if is_sokuon_only(part) || past_every_key && (sokuon || !readable) {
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
