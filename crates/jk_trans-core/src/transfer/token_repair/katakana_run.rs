use super::*;
use super::names::is_given_name_honorific;
use crate::katakana_fragments;
use crate::katakana_spellings::{is_known_spelling, one_word_form, reference_form};
use crate::katakana_words::{CorpusReading, corpus_reading};
use crate::transfer::lexicon::peek_content_word;
use crate::analysis::hiragana_vowel;
use crate::kana::kana_to_hiragana;
use crate::token::{Pos, joined_surface, pos};
use jk_trans_text::kana_char::{is_small_vowel, katakana_to_hiragana};

const PROPER_NAME_GOSHU: &str = "固";
const COMMON_NOUN_POS: &str = "名詞-普通名詞-一般";
const LONG_MARK: char = 'ー';

fn is_katakana_piece(token: &Token) -> bool {
    !token.surface.is_empty() && token.surface.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
}

fn katakana_run_end(tokens: &SlottedTokens, document: &NormalizedDocument, head: usize) -> usize {
    tokens.joined_run_end(document, head, tokens.len(), is_katakana_piece)
}

fn is_registered_whole(dictionary: &Dictionary, surface: &str) -> bool {
    peek_content_word(dictionary, &Token::new(surface, COMMON_NOUN_POS, surface)).is_some()
}

fn has_native_gloss(dictionary: &Dictionary, part: &Token) -> bool {
    let Some(entry) = peek_content_word(dictionary, part) else { return false };
    let korean = entry.korean.trim_start_matches('_');
    !korean.is_empty()
        && korean.chars().all(|c| ('가'..='힣').contains(&c) || c == ' ')
        && !crate::kana::sounds_like_transliteration(korean, &part.surface)
}

fn is_native_fragment(dictionary: &Dictionary, part: &Token) -> bool {
    katakana_fragments::is_fragment(part) && has_native_gloss(dictionary, part)
}

fn is_drawn_out_word(parts: &[Token]) -> bool {
    matches!(parts, [_, mark] if is_long_marks(&mark.surface))
}

fn is_cut_against_references(parts: &[Token]) -> bool {
    !is_drawn_out_word(parts)
        && parts.iter().any(|part| !part.is(pos::NOUN_COMMON))
        && reference_form(&joined_surface(parts)).is_some()
}

fn piece_glosses(dictionary: &Dictionary, parts: &[Token]) -> String {
    parts
        .iter()
        .filter_map(|part| peek_content_word(dictionary, part))
        .flat_map(|entry| entry.korean.chars().filter(|&c| c != '_' && c != ' '))
        .collect()
}

fn is_cut_name_written_as_one_word(dictionary: &Dictionary, parts: &[Token]) -> bool {
    let was_cut_from_a_word = parts.iter().any(|part| !part.is(pos::NOUN_COMMON))
        || parts.iter().all(katakana_fragments::is_fragment_surface);
    !is_drawn_out_word(parts)
        && !parts.iter().all(|part| part.is(pos::PRONOUN))
        && was_cut_from_a_word
        && one_word_form(&joined_surface(parts))
            .is_some_and(|form| !piece_glosses(dictionary, parts).starts_with(form))
}

fn is_unregistered_name_run(dictionary: &Dictionary, parts: &[Token]) -> bool {
    let surface = joined_surface(parts);
    parts.len() >= 2
        && (is_cut_against_references(parts)
            || parts.iter().any(|part| is_native_fragment(dictionary, part))
            || is_cut_name_written_as_one_word(dictionary, parts))
        && !is_registered_whole(dictionary, &surface)
}

fn is_split_off_small_vowel(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && token.surface.chars().map(katakana_to_hiragana).all(is_small_vowel)
}

fn is_spelling_cut_at_small_vowel(parts: &[Token]) -> bool {
    parts.first().is_some_and(|head| head.is(pos::NOUN))
        && parts.iter().any(is_split_off_small_vowel)
        && is_known_spelling(&joined_surface(parts))
}

enum MergedRun {
    Name { pos: Pos },
    KnownWord { lemma: String, pos: Pos },
}

fn reads_as_spelled(spelled: &str, form: &str) -> bool {
    let spelled = kana_to_hiragana(spelled);
    spelled.chars().count() == form.chars().count()
        && spelled.chars().zip(form.chars()).all(|(written, read)| {
            written == read || (written == LONG_MARK && hiragana_vowel(read) == Some(read))
        })
}

fn registered_hiragana_form(dictionary: &Dictionary, parts: &[Token]) -> Option<String> {
    let readings: Vec<&str> = parts.iter().map(|part| part.lemma_kana.as_ref()).collect();
    if readings.contains(&"") {
        return None;
    }
    let form = kana_to_hiragana(&readings.concat());
    let spelled_form = reads_as_spelled(&joined_surface(parts), &form);
    (spelled_form && is_registered_whole(dictionary, &form)).then_some(form)
}

fn split_known_word_lemma(dictionary: &Dictionary, parts: &[Token]) -> Option<String> {
    let has_fragment = parts.iter().any(katakana_fragments::is_fragment_surface);
    let spelled_whole = joined_surface(parts);
    if parts.len() < 2 || !has_fragment || is_registered_whole(dictionary, &spelled_whole) {
        return None;
    }
    registered_hiragana_form(dictionary, parts)
}

fn interjection_run_pos(parts: &[Token]) -> Option<Pos> {
    let all_interjections = parts.iter().all(|part| part.is(pos::INTERJECTION));
    parts.last().filter(|_| all_interjections).map(|head| head.pos)
}

fn is_used_as_name(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    head: usize,
    end: usize,
) -> bool {
    let honorific_follows = tokens
        .get(end)
        .is_some_and(|next| is_given_name_honorific(next) && !tokens.gap_before(document, end));
    honorific_follows
        || dictionary
            .document_names()
            .is_some_and(|names| {
                let spelling = joined_surface(&tokens[head..end]);
                names.reading(&spelling).or_else(|| names.called_spelling(&spelling)).is_some()
            })
}

fn unqualified_name() -> MergedRun {
    MergedRun::Name { pos: pos!("名詞-固有名詞-一般") }
}

fn common_noun(lemma: String) -> MergedRun {
    MergedRun::KnownWord { lemma, pos: Pos::of(COMMON_NOUN_POS) }
}

fn merged_run(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    head: usize,
    end: usize,
) -> Option<MergedRun> {
    let parts = &tokens[head..end];
    if is_spelling_cut_at_small_vowel(parts) {
        return Some(unqualified_name());
    }
    let Some(lemma) = split_known_word_lemma(dictionary, parts) else {
        return is_unregistered_name_run(dictionary, parts).then(unqualified_name);
    };
    if let Some(pos) = interjection_run_pos(parts) {
        return Some(MergedRun::KnownWord { lemma, pos });
    }
    if is_used_as_name(tokens, document, dictionary, head, end) {
        return Some(MergedRun::Name { pos: pos!("名詞-固有名詞-人名-一般") });
    }
    Some(match corpus_reading(&joined_surface(parts)) {
        Some(CorpusReading::Name) => unqualified_name(),
        Some(CorpusReading::Word(word)) => common_noun(word.to_string()),
        None => common_noun(lemma),
    })
}

fn joined_reading(parts: &[Token], reading: fn(&Token) -> &str) -> String {
    parts.iter().map(reading).collect()
}

fn merged_token(parts: &[Token], run: MergedRun) -> Token {
    let surface: TokenText = joined_surface(parts).into();
    let kana: Arc<str> = joined_reading(parts, |part| part.kana.as_ref()).into();
    match run {
        MergedRun::Name { pos } => Token {
            pos,
            goshu: PROPER_NAME_GOSHU,
            lemma: surface.clone().into(),
            surface,
            kana,
            ..Token::default()
        },
        MergedRun::KnownWord { lemma, pos } => Token {
            pos,
            goshu: parts.last().map_or("", |head| head.goshu),
            lemma: TokenText::from(lemma.as_str()).into(),
            lemma_kana: joined_reading(parts, |part| part.lemma_kana.as_ref()).into(),
            surface,
            kana,
            ..Token::default()
        },
    }
}

fn source_spelling<'d>(document: &'d NormalizedDocument, index: usize) -> &'d str {
    document.tokens.get(index).map_or("", |token| &document.source[token.source_range.clone()])
}

fn is_written_in_katakana(token: &Token, source: &str) -> bool {
    is_katakana_piece(token)
        || (!source.is_empty()
            && source.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'))
            && kana_to_hiragana(source) == token.surface.as_ref())
}

fn respelled_name_run(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    head: usize,
) -> Option<(usize, Token)> {
    let written = |at: usize| is_written_in_katakana(&tokens[at], source_spelling(document, at));
    if !written(head) {
        return None;
    }
    let limit = (head + 1..tokens.len()).find(|&at| !written(at)).unwrap_or(tokens.len());
    let end = tokens.view(document).joined_until(head, limit);
    let parts = &tokens[head..end];
    if parts.len() < 2 || parts.iter().all(is_katakana_piece) {
        return None;
    }
    let spelling: String = (head..end).map(|at| source_spelling(document, at)).collect();
    if reference_form(&spelling).is_none() || is_registered_whole(dictionary, &spelling) {
        return None;
    }
    let mut merged = merged_token(parts, unqualified_name());
    merged.surface = TokenText::from(spelling.as_str());
    merged.lemma = merged.surface.clone().into();
    Some((end, merged))
}

pub fn merge_katakana_fragments(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    let mut head = 0;
    while head < tokens.len() {
        if let Some((end, merged)) = respelled_name_run(tokens, document, dictionary, head) {
            replace_run(tokens, head, end, merged);
            head = end;
            continue;
        }
        if !is_katakana_piece(&tokens[head]) {
            head += 1;
            continue;
        }
        let end = katakana_run_end(tokens, document, head);
        if let Some(run) = merged_run(tokens, document, dictionary, head, end) {
            let merged = merged_token(&tokens[head..end], run);
            replace_run(tokens, head, end, merged);
        }
        head = end;
    }
}

fn replace_run(tokens: &mut SlottedTokens, head: usize, end: usize, merged: Token) {
    let last = end - 1;
    for slot in head..last {
        tokens.vacate_moved_into(slot, last);
    }
    tokens[last] = merged;
}

fn is_long_marks(surface: &str) -> bool {
    !surface.is_empty() && surface.chars().all(|c| c == LONG_MARK)
}

fn is_katakana_noun_stem(token: &Token) -> bool {
    token.is(pos::NOUN) && is_katakana_piece(token) && !is_long_marks(&token.surface)
}

fn is_known_stem(dictionary: &Dictionary, stem: &Token) -> bool {
    peek_content_word(dictionary, stem).is_some()
        || is_registered_whole(dictionary, &stem.surface)
}

fn ends_with_long_mark(token: &Token) -> bool {
    token.surface.ends_with(LONG_MARK)
}

fn starts_with_long_mark(token: &Token) -> bool {
    token.surface.starts_with(LONG_MARK)
}

fn next_non_vacant_token(tokens: &SlottedTokens, at: usize) -> Option<&Token> {
    tokens[at + 1..].iter().find(|token| !token.is_vacant())
}

fn is_word_final_long_mark(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    at: usize,
) -> bool {
    let mark = &tokens[at];
    let is_candidate = at > 0
        && mark.is(pos::SUPPLEMENTARY_SYMBOL)
        && mark.surface.chars().eq([LONG_MARK])
        && !tokens.gap_before(document, at)
        && is_katakana_noun_stem(&tokens[at - 1]);
    is_candidate
        && !is_known_stem(dictionary, &tokens[at - 1])
        && !ends_with_long_mark(&tokens[at - 1])
        && !next_non_vacant_token(tokens, at).is_some_and(starts_with_long_mark)
}

fn rejoined_stem(stem: &Token, mark: &Token) -> Token {
    let surface: TokenText = format!("{}{}", stem.surface, mark.surface).into();
    let lemma = if stem.lemma == stem.surface { Lemma::from(&surface) } else { stem.lemma.clone() };
    Token {
        kana: format!("{}{}", stem.kana, mark.kana).into(),
        pron: format!("{}{}", stem.pron, mark.pron).into(),
        mecab_surface: None,
        surface,
        lemma,
        ..stem.clone()
    }
}

pub fn rejoin_word_final_long_mark(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    for mark_at in 1..tokens.len() {
        if !is_word_final_long_mark(tokens, document, dictionary, mark_at) {
            continue;
        }
        let stem_at = mark_at - 1;
        tokens[mark_at] = rejoined_stem(&tokens[stem_at], &tokens[mark_at]);
        tokens.vacate_moved_into(stem_at, mark_at);
    }
}
