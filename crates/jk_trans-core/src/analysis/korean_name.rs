use crate::token::pos;

use crate::Token;
use crate::hangul::{self, jong};
use crate::katakana_spellings::foreign_form;
use crate::korean_names::reference_name;
use crate::semantic_class::{self, SemClass};
use crate::symbol_map::{NAME_LIAISON_JONG, NAME_LIAISON_SYLLABLE, NAME_SURNAME, NAME_SYLLABLE};
use crate::symbols::{symbol_of, symbol_text};
use crate::transfer::normalize::NormalizedToken;
use jk_trans_text::kana_char::is_katakana_char;

const MAX_CHUNK_CHARS: usize = 4;
const GIVEN_SYLLABLES: usize = 2;
const MAX_GIVEN_TOKENS: usize = 3;
const MAX_TITLE_TOKENS: usize = 4;
const NAME_POS: &str = "名詞-固有名詞-人名-一般";
const SURNAME_POS: &str = "名詞-固有名詞-人名-姓";
const BARE_SURNAME: &str = "イ";

struct Liaison {
    jong: u8,
    syllable: &'static str,
}

fn jong_of(mark: &str) -> Option<u8> {
    match mark {
        "ㄱ" => Some(jong::G),
        "ㄴ" => Some(jong::N),
        "ㄹ" => Some(jong::L),
        "ㅁ" => Some(jong::M),
        "ㅂ" => Some(jong::B),
        "ㅅ" => Some(jong::S),
        _ => None,
    }
}

pub fn check_tables() -> Result<(), String> {
    let syllable_keys: Vec<&str> = NAME_LIAISON_SYLLABLE.entries().map(|(kana, _)| kana).collect();
    let jong_keys: Vec<&str> = NAME_LIAISON_JONG.entries().map(|(kana, _)| kana).collect();
    if syllable_keys != jong_keys {
        return Err("name_liaison_syllable and name_liaison_jong have different keys".to_string());
    }
    match NAME_LIAISON_JONG.entries().find(|(_, mark)| jong_of(mark).is_none()) {
        Some((kana, mark)) => Err(format!("name_liaison_jong {kana}: unknown final consonant {mark}")),
        None => Ok(()),
    }
}

pub fn joined_surname(surname: &Token) -> Option<&'static str> {
    let symbol = surname.surface.sym();
    if !semantic_class::has_sym(symbol, SemClass::NameSurnameJoin) {
        return None;
    }
    NAME_SURNAME.get_sym(symbol)
}

fn liaison_of(chunk: &str) -> Option<Liaison> {
    let syllable = NAME_LIAISON_SYLLABLE.get(chunk)?;
    let jong = jong_of(NAME_LIAISON_JONG.get(chunk)?)?;
    Some(Liaison { jong, syllable })
}

fn is_open(syllables: &[String]) -> bool {
    syllables
        .last()
        .and_then(|last| hangul::last_syllable(last))
        .is_some_and(|last| last.jong == jong::NONE)
}

fn append_chunk(chunk: &str, syllables: &mut Vec<String>) -> bool {
    if let Some(liaison) = liaison_of(chunk)
        && is_open(syllables)
        && let Some(last) = syllables.pop()
    {
        syllables.push(hangul::set_last_jong(&last, liaison.jong));
        syllables.push(liaison.syllable.to_string());
        return true;
    }
    match NAME_SYLLABLE.get(chunk) {
        Some(korean) => {
            syllables.push(korean.to_string());
            true
        }
        None => false,
    }
}

fn known_chunk(chunk: &str) -> bool {
    NAME_SYLLABLE.get(chunk).is_some() || NAME_LIAISON_SYLLABLE.get(chunk).is_some()
}

fn given_name(kana: &str, complete: bool) -> Option<String> {
    let chars: Vec<char> = kana.chars().collect();
    let mut syllables: Vec<String> = Vec::new();
    let mut position = 0;
    while position < chars.len() {
        let longest = MAX_CHUNK_CHARS.min(chars.len() - position);
        let chunk = (1..=longest)
            .rev()
            .map(|length| chars[position..position + length].iter().collect::<String>())
            .find(|chunk| known_chunk(chunk))?;
        if !append_chunk(&chunk, &mut syllables) {
            return None;
        }
        position += chunk.chars().count();
    }
    let accepted = syllables.len() == GIVEN_SYLLABLES || (complete && syllables.len() == 1);
    accepted.then(|| syllables.concat())
}

fn surname_korean(item: &NormalizedToken) -> Option<&'static str> {
    NAME_SURNAME.get_sym(item.token.surface.sym())
}

fn is_dot_char(c: char) -> bool {
    matches!(c, '・' | '·')
}

fn surname_head(item: &NormalizedToken) -> Option<(&'static str, Option<String>)> {
    if let Some(korean) = surname_korean(item) {
        return Some((korean, None));
    }
    if !item.token.is(pos::NOUN_PROPER_PERSON) {
        return None;
    }
    let (surname, given) = item.token.surface.split_once(is_dot_char)?;
    let korean = NAME_SURNAME.get(surname)?;
    let kana = !given.is_empty() && given.chars().all(is_katakana_char);
    kana.then(|| (korean, Some(given.to_string())))
}

fn surname_kana(item: &NormalizedToken) -> &str {
    let surface = item.token.surface.as_ref();
    surface.split_once(is_dot_char).map_or(surface, |(surname, _)| surname)
}

fn first_plain_initial(korean: &str) -> Option<u8> {
    let first = hangul::Syllable::from_char(korean.chars().next()?)?;
    Some(hangul::plain_series_initial(first).cho)
}

fn is_foreign_given(kana: &str, given: &str) -> bool {
    foreign_form(kana).is_some_and(|foreign| first_plain_initial(foreign) != first_plain_initial(given))
}

fn is_unit_word(given_tokens: &[NormalizedToken]) -> bool {
    matches!(given_tokens, [unit] if unit.token.is(pos::NOUN_COMMON_COUNTER_CAPABLE))
}

fn kana_tail(piece: &str) -> Option<&'static str> {
    piece
        .char_indices()
        .skip(1)
        .map(|(start, _)| &piece[start..])
        .find(|suffix| semantic_class::has(suffix, SemClass::NameTail))
        .map(|suffix| symbol_text(symbol_of(suffix)))
}

fn is_kana_word(item: &NormalizedToken) -> bool {
    let token = &item.token;
    !token.is_vacant()
        && token.surface.chars().all(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'))
}

fn starts_in_katakana(item: &NormalizedToken) -> bool {
    item.token.surface.chars().next().is_some_and(is_katakana_char)
}

fn ends_in_katakana(item: &NormalizedToken) -> bool {
    item.token.surface.chars().last().is_some_and(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'))
}

fn title_follows(tokens: &[NormalizedToken], start: usize) -> bool {
    let mut following = String::new();
    let mut previous = &tokens[start];
    for next in tokens[start + 1..].iter().take(MAX_TITLE_TOKENS) {
        if !previous.touches(next) {
            break;
        }
        following.push_str(next.token.surface.as_ref());
        previous = next;
    }
    let following = following.trim_start_matches(|c: char| c.is_ascii_digit());
    following
        .char_indices()
        .map(|(at, c)| at + c.len_utf8())
        .any(|end| semantic_class::has(&following[..end], SemClass::NameTitle))
}

fn bare_surname_before_title(tokens: &[NormalizedToken], start: usize) -> Option<NormalizedToken> {
    let item = &tokens[start];
    let token = &item.token;
    let bare = token.surface.as_ref() == BARE_SURNAME && token.is(pos::SYMBOL);
    let after_kana = start
        .checked_sub(1)
        .is_some_and(|before| tokens[before].touches(item) && ends_in_katakana(&tokens[before]));
    if !bare || after_kana || !title_follows(tokens, start) {
        return None;
    }
    let korean = surname_korean(item)?;
    let token = Token::new(korean, SURNAME_POS, korean);
    Some(NormalizedToken { token, source_range: item.source_range.clone() })
}

fn is_name_dot(item: &NormalizedToken) -> bool {
    item.token.is(pos::SUPPLEMENTARY_SYMBOL) && matches!(item.token.surface.as_ref(), "・" | "·")
}

fn is_katakana_noun(item: &NormalizedToken) -> bool {
    let token = &item.token;
    token.is(pos::NOUN)
        && !token.is_vacant()
        && token.surface.chars().all(|c| matches!(c, '\u{30A1}'..='\u{30FA}' | 'ー'))
}

fn content_follows(tokens: &[NormalizedToken], last: usize) -> bool {
    tokens.get(last + 1).is_some_and(|next| {
        tokens[last].touches(next) && (next.token.is(pos::NOUN) || next.token.is(pos::PARTICLE))
    }) || title_follows(tokens, last)
}

const TAIL_POS: &str = "名詞-普通名詞-一般";

struct GivenCandidate {
    kana: String,
    tail: Option<&'static str>,
}

fn given_candidate(
    inline: Option<&str>,
    given_tokens: &[NormalizedToken],
    complete: bool,
) -> GivenCandidate {
    let inline = inline.unwrap_or_default();
    let mut kana = String::from(inline);
    kana.extend(given_tokens.iter().map(|item| item.token.surface.as_ref()));
    let last_piece = given_tokens.last().map_or(inline, |last| last.token.surface.as_ref());
    let tail = kana_tail(last_piece).filter(|_| complete);
    if let Some(tail) = tail {
        kana.truncate(kana.len() - tail.len());
    }
    GivenCandidate { kana, tail }
}

fn may_start_name(tokens: &[NormalizedToken], start: usize) -> bool {
    tokens[start].token.is(pos::NOUN_PROPER_PERSON) || tokens.get(start + 1).is_some_and(is_name_dot)
}

fn name_at(tokens: &[NormalizedToken], start: usize) -> Option<(Vec<NormalizedToken>, usize)> {
    if !may_start_name(tokens, start) {
        return None;
    }
    let (korean_surname, inline) = surname_head(&tokens[start])?;
    let chained_before = start
        .checked_sub(1)
        .map(|before| &tokens[before])
        .is_some_and(|before| {
            before.touches(&tokens[start]) && (is_name_dot(before) || is_katakana_noun(before))
        });
    if chained_before {
        return None;
    }
    let (given_start, mut previous) = match inline {
        Some(_) => (start + 1, &tokens[start]),
        None => {
            let dot = tokens.get(start + 1).filter(|dot| is_name_dot(dot))?;
            if !tokens[start].touches(dot) {
                return None;
            }
            (start + 2, dot)
        }
    };
    let mut run = 0;
    while let Some(next) = tokens.get(given_start + run)
        && is_kana_word(next)
        && previous.touches(next)
    {
        previous = next;
        run += 1;
    }
    let cut_inside_word = tokens
        .get(given_start + run)
        .is_some_and(|next| previous.touches(next) && starts_in_katakana(next));
    if cut_inside_word {
        return None;
    }
    let fewest = usize::from(inline.is_none());
    (fewest..=run.min(MAX_GIVEN_TOKENS)).rev().find_map(|count| {
        let given_tokens = &tokens[given_start..given_start + count];
        let last_index = given_start + count - 1;
        let reaches_end = count == run;
        let candidate = given_candidate(inline.as_deref(), given_tokens, reaches_end);
        let lone_syllable_allowed =
            reaches_end && (candidate.tail.is_some() || content_follows(tokens, last_index));
        let korean = match reference_name(surname_kana(&tokens[start]), &candidate.kana) {
            Some(listed) => listed.to_string(),
            None if is_unit_word(given_tokens) => return None,
            None => {
                let given = given_name(&candidate.kana, lone_syllable_allowed)
                    .filter(|given| !is_foreign_given(&candidate.kana, given))?;
                format!("{korean_surname}{given}")
            }
        };
        let last = &tokens[last_index];
        let chained_after = tokens
            .get(last_index + 1)
            .is_some_and(|after| last.touches(after) && is_name_dot(after));
        if chained_after {
            return None;
        }
        let tail_start = last.source_range.end - candidate.tail.map_or(0, str::len);
        let source_range = tokens[start].source_range.start..tail_start;
        let token = Token::new(&korean, NAME_POS, &korean);
        let mut merged = vec![NormalizedToken { token, source_range }];
        if let Some(tail) = candidate.tail {
            let token = Token::new(tail, TAIL_POS, tail);
            merged.push(NormalizedToken { token, source_range: tail_start..last.source_range.end });
        }
        Some((merged, last_index + 1))
    })
}

fn name_merges_at(tokens: &[NormalizedToken], index: usize) -> bool {
    name_at(tokens, index).is_some() || bare_surname_before_title(tokens, index).is_some()
}

pub fn merge_korean_names(tokens: Vec<NormalizedToken>) -> Vec<NormalizedToken> {
    if !(0..tokens.len()).any(|index| name_merges_at(&tokens, index)) {
        return tokens;
    }
    let mut result = Vec::with_capacity(tokens.len());
    let mut index = 0;
    while index < tokens.len() {
        let merged = name_at(&tokens, index).or_else(|| {
            bare_surname_before_title(&tokens, index).map(|surname| (vec![surname], index + 1))
        });
        match merged {
            Some((merged, end)) => {
                result.extend(merged);
                index = end;
            }
            None => {
                result.push(tokens[index].clone());
                index += 1;
            }
        }
    }
    result
}
