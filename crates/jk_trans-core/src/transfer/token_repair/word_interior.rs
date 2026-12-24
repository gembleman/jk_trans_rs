use super::*;
use crate::transfer::lexicon::span_inside_longer_word;

pub fn mark_words_inside_longer_word(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    if !dictionary.has_gap() {
        return;
    }
    let origins = tokens.view(document);
    let inside: Vec<bool> = (0..tokens.len())
        .map(|index| span_inside_longer_word(dictionary, tokens, origins, index, 1))
        .collect();
    for (token, inside) in tokens.iter_mut().zip(inside) {
        token.mark.in_longer_word = inside;
    }
}
