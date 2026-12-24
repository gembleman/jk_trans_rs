use jk_trans_text::kanji_char::is_unified_kanji;
use crate::lemma::TailKind;
use crate::token::pos;
use super::is_punctuation;
use super::normalize::NormalizedDocument;
use super::token_origins::{SlottedTokens, Origins};
use crate::token::{StutterMark, Token, joined_surface};
use crate::semantic_class::{self, SemClass};

const FRAGMENT_POS: &str = "補助記号-一般";

const MAX_FRAGMENT_LEN: usize = 3;
const MAX_UNIT_LEN: usize = 2;
const MAX_WORD_UNIT_TOKENS: usize = 4;
const SINGLE_REPEAT: usize = 1;
const MIN_UNSEPARATED_ECHOES: usize = 2;
const MIN_INTERJECTION_WORD_CHARS: usize = 3;
const MIN_WHOLE_WORD_ECHO_LEN: usize = 2;
const PROLONGED_SOUND_MARK: char = 'ー';
const CUT_MARK: char = 'っ';
const PLAIN_VOWELS: [char; 5] = ['あ', 'い', 'う', 'え', 'お'];
const YOON_GLIDES: [char; 3] = ['ゃ', 'ゅ', 'ょ'];

pub fn mark_stutter_fragments(grammar: &mut SlottedTokens, document: &NormalizedDocument) {
    let (tokens, origins) = grammar.split_for_edit();
    let origins = Origins::new(document, origins);
    let mut index = 0;
    while index < tokens.len() {
        if is_boundary_before(tokens, origins, index)
            && !is_quote_particle_after_bracket(tokens, index)
            && !is_set_phrase_end(tokens, index)
            && let Some(target_index) = try_mark_chain(tokens, origins, index)
        {
            index = target_index;
            continue;
        }
        index += 1;
    }
}

fn is_boundary_before(tokens: &[Token], origins: Origins, index: usize) -> bool {
    let Some(before) = index.checked_sub(1) else {
        return true;
    };
    is_boundary_token(&tokens[before]) && !is_vacated_word(tokens, origins, before)
}

fn is_quote_particle_after_bracket(tokens: &[Token], index: usize) -> bool {
    tokens[index].is_surface(pos::CASE_PARTICLE, "と")
        && index.checked_sub(1).is_some_and(|before| tokens[before].is(pos::BRACKET_CLOSE))
}

fn is_set_phrase_end(tokens: &[Token], index: usize) -> bool {
    tokens[index].lemma.tail_kind() == TailKind::Sense
        && index.checked_sub(1).is_some_and(|before| tokens[before].is_vacant())
}

fn is_vacated_word(tokens: &[Token], origins: Origins, index: usize) -> bool {
    tokens[index].is_vacant()
        && origins
            .original_tokens_covered_by(index..index + 1)
            .last()
            .is_some_and(|original| !is_boundary_token(&original.token))
}

pub fn is_boundary_token(token: &Token) -> bool {
    is_punctuation(token) || token.is_slot()
}

fn try_mark_chain(
    tokens: &mut [Token],
    origins: Origins,
    start: usize,
) -> Option<usize> {
    try_mark_chain_with(tokens, origins, start, false)
        .or_else(|| try_mark_chain_with(tokens, origins, start, true))
        .or_else(|| mark_unseparated_chain(tokens, origins, start))
}

fn mark_unseparated_chain(tokens: &mut [Token], origins: Origins, start: usize) -> Option<usize> {
    let echo = tokens[start].surface.as_ref();
    if echo.chars().count() != 1 || !is_all_kana(echo) {
        return None;
    }
    let spoken = crate::kana::kana_to_hiragana(echo);
    let repeats = |token: &Token| crate::kana::kana_to_hiragana(&token.surface) == spoken;
    let mut target = start + 1;
    while target < tokens.len() && !origins.gap_before(target) && repeats(&tokens[target]) {
        target += 1;
    }
    let echoed = tokens.get(target)?;
    if target - start < MIN_UNSEPARATED_ECHOES
        || origins.gap_before(target)
        || is_drawn_cry(echo, echoed)
    {
        return None;
    }
    let groups: Vec<(usize, usize)> = (start..target).map(|at| (at, at + 1)).collect();
    mark_chain_at(tokens, origins, &groups, target, TrailingSmallKana::Keep)
}

fn is_drawn_cry(echo: &str, echoed: &Token) -> bool {
    let short_interjection = echoed.is(pos::INTERJECTION)
        && echoed.surface.chars().count() < MIN_INTERJECTION_WORD_CHARS;
    let hiragana = crate::kana::kana_to_hiragana(echo);
    let drawn_vowel = hiragana.chars().any(|letter| PLAIN_VOWELS.contains(&letter));
    let hum = echo.chars().any(|letter| {
        matches!(letter, 'ん' | 'ン' | 'っ' | 'ッ') || crate::kana::is_small_kana_char(letter)
    });
    hum || short_interjection
        || echoed.is(pos::PARTICLE)
        || (drawn_vowel && is_all_kana(&echoed.surface))
}

fn try_mark_chain_with(
    tokens: &mut [Token],
    origins: Origins,
    start: usize,
    ellipsis: bool,
) -> Option<usize> {
    let chain = scan_chain(tokens, origins, start, ellipsis)?;
    let interjection_repeat = ellipsis && is_interjection_repeat(tokens, &chain);
    if !interjection_repeat
        && let Some(target_index) = mark_whole_chain(tokens, origins, &chain)
    {
        return Some(target_index);
    }
    mark_chain_window(tokens, origins, &chain.groups, ellipsis)
}

struct KanaChain {
    groups: Vec<(usize, usize)>,
    target_index: usize,
}

fn scan_chain(
    tokens: &[Token],
    origins: Origins,
    start: usize,
    ellipsis: bool,
) -> Option<KanaChain> {
    let mut groups: Vec<(usize, usize)> = Vec::new();
    let mut position = start;
    while let Some((run_end, separator_end)) =
        scan_kana_run_before_separator(tokens, origins, position, ellipsis)
    {
        groups.push((position, run_end));
        position = separator_end;
    }
    (!groups.is_empty()).then_some(KanaChain { groups, target_index: position })
}

fn is_interjection_repeat(tokens: &[Token], chain: &KanaChain) -> bool {
    chain.groups.iter().any(|group| is_interjection_echo(tokens, chain.target_index, group))
        || (is_interjection_at(tokens, chain.target_index)
            && repeats_every_echo(tokens, chain.target_index, &chain.groups))
}

fn mark_whole_chain(tokens: &mut [Token], origins: Origins, chain: &KanaChain) -> Option<usize> {
    mark_chain_at(tokens, origins, &chain.groups, chain.target_index, TrailingSmallKana::Strip)
        .or_else(|| mark_chain_skipping_interjections(tokens, origins, chain))
}

fn mark_chain_skipping_interjections(
    tokens: &mut [Token],
    origins: Origins,
    chain: &KanaChain,
) -> Option<usize> {
    let groups = &chain.groups;
    if groups.len() < 2
        || has_interjection(tokens, &groups[0])
        || is_interjection_at(tokens, chain.target_index)
        || !groups.iter().any(|group| has_interjection(tokens, group))
    {
        return None;
    }
    let filtered: Vec<(usize, usize)> = groups
        .iter()
        .copied()
        .filter(|group| !has_interjection(tokens, group))
        .collect();
    let target_index =
        mark_chain_at(tokens, origins, &filtered, chain.target_index, TrailingSmallKana::Strip)?;
    for group in groups.iter().filter(|group| !filtered.contains(group)) {
        tokens[group.0].mark.stutter = Some(StutterMark::InterjectionSkip);
    }
    Some(target_index)
}

fn mark_chain_window(
    tokens: &mut [Token],
    origins: Origins,
    groups: &[(usize, usize)],
    ellipsis: bool,
) -> Option<usize> {
    for target_group in (1..groups.len()).rev() {
        let target = groups[target_group];
        let target_is_interjection = has_interjection(tokens, &target);
        for from in 0..target_group {
            let window = &groups[from..target_group];
            if target_is_interjection && repeats_every_echo(tokens, target.0, window) {
                continue;
            }
            if !is_fragment_window(tokens, window, ellipsis) {
                continue;
            }
            if let Some(target_index) =
                mark_chain_at(tokens, origins, window, target.0, TrailingSmallKana::Keep)
            {
                return Some(target_index);
            }
        }
    }
    None
}

fn is_fragment_window(tokens: &[Token], window: &[(usize, usize)], ellipsis: bool) -> bool {
    window.iter().all(|group| {
        let fragment = !ellipsis && is_single_kana_interjection(tokens, group);
        fragment || !has_interjection(tokens, group)
    })
}

fn has_interjection(tokens: &[Token], &(from, to): &(usize, usize)) -> bool {
    tokens[from..to].iter().any(|token| token.is(pos::INTERJECTION))
}

fn is_interjection_echo(tokens: &[Token], target_index: usize, group: &(usize, usize)) -> bool {
    has_interjection(tokens, group)
        && (!is_single_kana_interjection(tokens, group)
            || !is_interjection_at(tokens, target_index)
            || target_repeats_echo(tokens, target_index, group))
}

fn is_interjection_at(tokens: &[Token], index: usize) -> bool {
    tokens.get(index).is_some_and(|token| token.is(pos::INTERJECTION))
}

fn repeats_every_echo(tokens: &[Token], target_index: usize, echoes: &[(usize, usize)]) -> bool {
    echoes.iter().all(|echo| target_repeats_echo(tokens, target_index, echo))
}

fn target_repeats_echo(tokens: &[Token], target_index: usize, echo_group: &(usize, usize)) -> bool {
    tokens.get(target_index).and_then(token_reading).is_some_and(|reading| {
        let reading: Vec<char> = reading.chars().collect();
        repeats_echo(&group_reading(tokens, echo_group), &reading)
    })
}

fn repeats_echo(echo: &[char], reading: &[char]) -> bool {
    let echo = without_trailing_prolongation(echo);
    let reading = without_trailing_prolongation(reading);
    !echo.is_empty()
        && !reading.is_empty()
        && reading.len().is_multiple_of(echo.len())
        && reading.chunks(echo.len()).all(|chunk| chunk == echo)
}

fn without_trailing_prolongation(chars: &[char]) -> &[char] {
    let mut end = chars.len();
    while end > 1 && is_trailing_prolongation(chars[end - 1]) {
        end -= 1;
    }
    &chars[..end]
}

fn is_trailing_prolongation(ch: char) -> bool {
    is_trailing_small_kana(ch) || ch == PROLONGED_SOUND_MARK
}

fn is_single_kana_interjection(tokens: &[Token], &(from, to): &(usize, usize)) -> bool {
    to - from == 1
        && tokens[from].is(pos::INTERJECTION)
        && tokens[from].surface.chars().count() == 1
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrailingSmallKana {
    Strip,
    Keep,
}

fn mark_chain_at(
    tokens: &mut [Token],
    origins: Origins,
    groups: &[(usize, usize)],
    target_index: usize,
    trailing_small_kana: TrailingSmallKana,
) -> Option<usize> {
    let go_prefix_before_kanji_noun = tokens
        .get(target_index)
        .is_some_and(|target| target.is(pos::PREFIX) && target.surface.as_ref() == "ご")
        && tokens.get(target_index + 1).is_some_and(|noun| {
            noun.is(pos::NOUN) && noun.surface.chars().next().is_some_and(is_unified_kanji)
        });
    if go_prefix_before_kanji_noun
        && groups.iter().all(|&(from, to)| {
            to - from == 1 && tokens[from].surface.as_ref() == "ご"
        })
    {
        for &(group_start, group_end) in groups {
            tokens[group_start].pos = pos!(FRAGMENT_POS);
            tokens[group_start].mark.stutter = Some(StutterMark::Start { repeat: 1, literal: false });
            for filler in &mut tokens[group_start + 1..group_end] {
                filler.pos = pos!(FRAGMENT_POS);
                filler.mark.stutter_filler = true;
            }
        }
        return Some(target_index);
    }
    let target_reading = target_reading_with_tail(tokens, origins, target_index)?;
    let target_reading =
        if trailing_small_kana == TrailingSmallKana::Strip { strip_trailing_small_kana(&target_reading) } else { target_reading };
    let reading_chars: Vec<char> = target_reading.chars().collect();
    if reading_chars.is_empty() {
        return None;
    }

    let repeats = repeat_counts(tokens, groups, &reading_chars).or_else(|| {
        let target_chars: Vec<char> =
            crate::kana::kana_to_hiragana(tokens.get(target_index)?.surface.as_ref()).chars().collect();
        if !groups.iter().all(|group| group.1 - group.0 == 1 && group_reading(tokens, group) == target_chars) {
            return None;
        }
        let unit_chars = function_word_unit_reading(tokens, origins, target_index)?;
        repeat_counts(tokens, groups, &unit_chars)
    })?;

    let whole_word_repeat = groups.iter().zip(&repeats).any(|(group, &k)| {
        k == SINGLE_REPEAT && echo_is_whole_word(tokens, origins, group, target_index)
    });
    if whole_word_repeat {
        return None;
    }

    let literal = repeats.iter().any(|&k| k >= 2);
    for (&(group_start, group_end), &k) in groups.iter().zip(&repeats) {
        tokens[group_start].pos = pos!(FRAGMENT_POS);
        tokens[group_start].mark.stutter = Some(StutterMark::Start {
            repeat: if k <= MAX_FRAGMENT_LEN { k } else { 1 },
            literal,
        });
        for filler in &mut tokens[group_start + 1..group_end] {
            filler.pos = pos!(FRAGMENT_POS);
            filler.mark.stutter_filler = true;
        }
    }
    Some(target_index)
}

fn repeat_counts(
    tokens: &[Token],
    groups: &[(usize, usize)],
    reading: &[char],
) -> Option<Vec<usize>> {
    groups
        .iter()
        .map(|&(group_start, group_end)| {
            let surface = joined_surface(&tokens[group_start..group_end]);
            resolve_repeat_count(&surface, reading).or_else(|| {
                let exclaimed = has_interjection(tokens, &(group_start, group_end));
                (!exclaimed).then(|| cut_off_repeat_count(&surface, reading)).flatten()
            })
        })
        .collect()
}

fn group_reading(tokens: &[Token], &(from, to): &(usize, usize)) -> Vec<char> {
    let surface = joined_surface(&tokens[from..to]);
    crate::kana::kana_to_hiragana(&surface).chars().collect()
}

fn echo_is_whole_word(
    tokens: &[Token],
    origins: Origins,
    echo_group: &(usize, usize),
    target_index: usize,
) -> bool {
    let echo = group_reading(tokens, echo_group);
    let ends_in_small_kana = echo.last().copied().is_some_and(crate::kana::is_small_kana_char);
    if echo.len() < MIN_WHOLE_WORD_ECHO_LEN || ends_in_small_kana {
        return false;
    }
    let echo_words = origins.original_tokens_covered_by(echo_group.0..echo_group.1);
    let Some(last_echo_word) = echo_words.last() else {
        return false;
    };
    if is_inflected_before_clause_end(&last_echo_word.token) {
        return false;
    }
    let target_words = origins.original_tokens_from_first_source(target_index);
    let Some(target_words) = target_words.get(..echo_words.len()) else {
        return false;
    };
    let lone_interjection = matches!(echo_words.as_slice(), [only] if only.token.is(pos::INTERJECTION));
    echo_words.iter().zip(target_words).all(|(echo_word, target_word)| {
        let (echo_word, target_word) = (&echo_word.token, &target_word.token);
        crate::kana::kana_to_hiragana(echo_word.surface.as_ref())
            == crate::kana::kana_to_hiragana(target_word.surface.as_ref())
            && (lone_interjection || echo_word.lemma_untagged() == target_word.lemma_untagged())
    })
}

fn is_inflected_before_clause_end(token: &Token) -> bool {
    let inflects = token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::AUX_VERB);
    inflects && !token.form.function.ends_clause()
}

fn function_word_unit_reading(
    tokens: &[Token],
    origins: Origins,
    target_index: usize,
) -> Option<Vec<char>> {
    let target = tokens.get(target_index)?;
    let single_kana = target.surface.chars().count() == 1 && is_all_kana(&target.surface);
    if target.is(pos::INTERJECTION) || !single_kana {
        return None;
    }
    let mut reading = String::new();
    for index in target_index..target_index + MAX_WORD_UNIT_TOKENS {
        let Some(token) = tokens.get(index) else {
            break;
        };
        if index > target_index && (origins.gap_before(index) || is_boundary_token(token)) {
            break;
        }
        let Some(piece) = token_reading(token) else {
            break;
        };
        reading.push_str(&piece);
    }
    Some(reading.chars().collect())
}

fn scan_kana_run_before_separator(
    tokens: &[Token],
    origins: Origins,
    pos: usize,
    ellipsis: bool,
) -> Option<(usize, usize)> {
    let mut end = pos;
    let mut accumulated_len = 0usize;
    loop {
        let token = tokens.get(end)?;
        if is_comma(token) {
            if end == pos || origins.gap_before(end) {
                return None;
            }
            return Some((end, end + 1));
        }
        if ellipsis && end > pos && is_ellipsis_mark(token) {
            if origins.gap_before(end) {
                return None;
            }
            let mut separator_end = end;
            while tokens.get(separator_end).is_some_and(is_ellipsis_mark) {
                separator_end += 1;
            }
            let single_dot = separator_end == end + 1 && token.surface.as_ref() == ".";
            return (!single_dot).then_some((end, separator_end));
        }
        if end > pos && origins.gap_before(end) {
            return None;
        }
        if !is_all_kana(&token.surface) {
            return None;
        }
        accumulated_len += token.surface.chars().count();
        if accumulated_len > MAX_FRAGMENT_LEN {
            return None;
        }
        end += 1;
    }
}

fn is_comma(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && matches!(token.surface.as_ref(), "、" | ",")
}

fn is_ellipsis_mark(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) && matches!(token.surface.as_ref(), "…" | "‥" | "⋯" | ".")
}

fn is_all_kana(text: &str) -> bool {
    !text.is_empty() && text.chars().all(crate::kana::is_kana_char)
}

fn target_reading_with_tail(
    tokens: &[Token],
    origins: Origins,
    target_index: usize,
) -> Option<String> {
    let target = tokens.get(target_index)?;
    let mut reading = token_reading(target)?;
    if target.is(pos::PREFIX)
        && semantic_class::has_sym(target.surface.sym(), SemClass::OGoPrefixSurface)
        && !origins.gap_before(target_index + 1)
        && let Some(noun) = tokens.get(target_index + 1)
        && noun.is(pos::NOUN)
        && let Some(noun_reading) = token_reading(noun)
    {
        reading.push_str(&noun_reading);
        return Some(reading);
    }
    const MAX_TAIL_TOKENS: usize = 4;
    for offset in 1..=MAX_TAIL_TOKENS {
        let index = target_index + offset;
        if origins.gap_before(index) {
            break;
        }
        let Some(next) = tokens.get(index) else {
            break;
        };
        let negative = next.is(pos::ADJECTIVE_NON_INDEPENDENT) && next.lemma_untagged() == "無い";
        if !(next.is(pos::PARTICLE) || next.is(pos::AUX_VERB) || negative) {
            break;
        }
        let Some(next_reading) = token_reading(next) else {
            break;
        };
        reading.push_str(&next_reading);
    }
    Some(reading)
}

fn strip_trailing_small_kana(reading: &str) -> String {
    let mut chars: Vec<char> = reading.chars().collect();
    while chars.len() > 1 && chars.last().copied().is_some_and(is_trailing_small_kana) {
        chars.pop();
    }
    chars.into_iter().collect()
}

fn is_trailing_small_kana(ch: char) -> bool {
    matches!(ch, 'っ' | 'ゃ' | 'ゅ' | 'ょ' | 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ゎ')
}

fn token_reading(token: &Token) -> Option<String> {
    if !token.kana.is_empty() {
        return Some(crate::kana::kana_to_hiragana(&token.kana));
    }
    if is_all_kana(&token.surface) {
        return Some(crate::kana::kana_to_hiragana(&token.surface));
    }
    None
}

fn resolve_repeat_count(surface: &str, reading: &[char]) -> Option<usize> {
    let surface_chars: Vec<char> = surface.chars().collect();
    if surface_chars.is_empty() || surface_chars.len() > MAX_FRAGMENT_LEN {
        return None;
    }
    let hiragana_surface = crate::kana::kana_to_hiragana(surface);
    let surface_chars: Vec<char> = hiragana_surface.chars().collect();
    if surface_chars == reading {
        return None;
    }
    let trailing_yoon_sokuon = surface_chars.len() > 2
        && surface_chars.last() == Some(&'っ')
        && matches!(surface_chars[surface_chars.len() - 2], 'ゃ' | 'ゅ' | 'ょ');
    if trailing_yoon_sokuon
        && let Some(count) = repeat_count_of(&surface_chars[..surface_chars.len() - 1], reading)
    {
        return Some(count);
    }
    repeat_count_of(&surface_chars, reading)
}

fn cut_off_repeat_count(surface: &str, reading: &[char]) -> Option<usize> {
    let hiragana_surface = crate::kana::kana_to_hiragana(surface);
    let cut: Vec<char> = hiragana_surface.strip_suffix(CUT_MARK)?.chars().collect();
    let one_mora = match cut.as_slice() {
        [only] => !PLAIN_VOWELS.contains(only),
        [_, glide] => YOON_GLIDES.contains(glide),
        _ => false,
    };
    if !one_mora {
        return None;
    }
    let next = *reading.strip_prefix(cut.as_slice())?.first()?;
    if next == CUT_MARK || is_trailing_prolongation(next) {
        return None;
    }
    repeat_count_of(&cut, reading)
}

fn repeat_count_of(surface_chars: &[char], reading: &[char]) -> Option<usize> {
    if surface_chars == reading {
        return None;
    }
    for unit_len in 1..=MAX_UNIT_LEN.min(reading.len()) {
        if !surface_chars.len().is_multiple_of(unit_len) {
            continue;
        }
        let k = surface_chars.len() / unit_len;
        if k == 0 {
            continue;
        }
        let unit = &reading[..unit_len];
        if surface_chars.chunks(unit_len).all(|chunk| chunk == unit) {
            return Some(k);
        }
    }
    None
}
