use std::ops::Range;

use super::is_punctuation;
use super::line::Line;
use crate::kana;
use crate::kana::sound_word::{
    CryShape, DrawnCry, drawls_on, drawn_cry, is_exclaiming, is_questioning, is_vowel_kana,
    paced_sound, spell_sound_phrase, surprised_shout,
};
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, joined_surface, pos};
use jk_trans_text::kana_char::is_katakana_spelling;

const LONG_SOUND_MARKS: [char; 2] = ['ー', '〜'];
const MAX_PLAIN_INTERJECTION_KINDS: usize = 3;
const MAX_KATAKANA_CORE_CHARS: usize = 2;
const MIN_WORD_MORAE: usize = 2;
const MIN_LONE_HEAD_DRAWL: usize = 3;
const MIN_DRAWL_PIECES: usize = 2;
const MIN_WAIL_DRAWL: usize = 2;
const NA_ADJECTIVE_POS: &str = "形状詞";
const PROLONGED_SOUND_MARK: char = 'ー';

#[derive(Clone, Copy, PartialEq, Eq)]
enum RunPart {
    Sound { shaped: bool },
    Delimiter,
    Foreign,
}

fn is_sound_kana(character: char) -> bool {
    kana::is_kana_char(character) || LONG_SOUND_MARKS.contains(&character)
}

fn is_katakana_char(character: char) -> bool {
    matches!(character, 'ァ'..='ヶ')
}

fn has_sound_shape(surface: &str) -> bool {
    let (Some(first), Some(last)) = (surface.chars().next(), surface.chars().next_back()) else {
        return false;
    };
    surface.chars().all(|character| character == first)
        || LONG_SOUND_MARKS.contains(&last)
        || kana::is_small_kana_char(last)
}

fn distinct_characters(surface: &str) -> usize {
    surface.char_indices().filter(|&(at, character)| !surface[..at].contains(character)).count()
}

fn core_characters(surface: &str) -> usize {
    let is_core = |character: &char| {
        !kana::is_small_kana_char(*character) && !LONG_SOUND_MARKS.contains(character)
    };
    surface.chars().filter(is_core).count()
}

fn is_katakana_surface(surface: &str) -> bool {
    let is_katakana_or_mark =
        |character: char| is_katakana_char(character) || LONG_SOUND_MARKS.contains(&character);
    surface.chars().any(is_katakana_char) && surface.chars().all(is_katakana_or_mark)
}

fn is_katakana_word(token: &Token, surface: &str) -> bool {
    is_katakana_surface(surface)
        && (token.is(pos::NOUN_PROPER) || core_characters(surface) > MAX_KATAKANA_CORE_CHARS)
}

fn carries_sound(token: &Token) -> bool {
    token.is(pos::INTERJECTION)
        || token.is(pos::NOUN)
        || token.is(pos::ADVERB)
        || token.is(pos::SUPPLEMENTARY_SYMBOL)
}

fn is_clipped_adverb(token: &Token) -> bool {
    let lemma = token.lemma_base_untagged();
    token.is(pos::ADVERB) && lemma != token.surface.as_ref() && !lemma.ends_with(['っ', 'ッ'])
}

fn is_sound_shaped(token: &Token, surface: &str) -> bool {
    let katakana_word = !token.is(pos::INTERJECTION) && is_katakana_word(token, surface);
    carries_sound(token) && !is_clipped_adverb(token) && !katakana_word && has_sound_shape(surface)
}

fn is_plain_interjection_sound(token: &Token, surface: &str) -> bool {
    token.is(pos::INTERJECTION) && distinct_characters(surface) <= MAX_PLAIN_INTERJECTION_KINDS
}

fn is_word_interjection(token: &Token, surface: &str) -> bool {
    token.is(pos::INTERJECTION)
        && (semantic_class::has(surface, SemClass::WordInterjection)
            || semantic_class::has(token.lemma_base_untagged(), SemClass::WordInterjection))
}

fn run_part(token: &Token) -> RunPart {
    let surface = token.surface.as_ref();
    if surface.is_empty() || !surface.chars().all(is_sound_kana) {
        return if is_punctuation(token) { RunPart::Delimiter } else { RunPart::Foreign };
    }
    if is_word_interjection(token, surface) {
        return RunPart::Delimiter;
    }
    let shaped =
        is_sound_shaped(token, surface) || semantic_class::has(surface, SemClass::SoundFragment);
    if shaped || is_plain_interjection_sound(token, surface) {
        RunPart::Sound { shaped }
    } else {
        RunPart::Foreign
    }
}

fn is_unbroken_before(line: Line, index: usize) -> bool {
    0 < index
        && index < line.tokens().len()
        && !line.gap_before(index)
        && !line.origins().barrier_before(index)
}

fn joins_sound_phrase(line: Line, index: usize) -> bool {
    let token = &line.tokens()[index];
    token.surface.chars().all(is_phrase_kana)
        && !token.is_stutter_start()
        && !token.mark.stutter_filler
        && !(token.mark.kana_name && is_katakana_spelling(&token.surface))
}

fn is_phrase_kana(character: char) -> bool {
    kana::is_kana_char(character) || character == PROLONGED_SOUND_MARK
}

fn opens_sound_phrase(line: Line, start: usize) -> bool {
    start == 0
        || line.gap_before(start)
        || line.tokens()[start - 1].surface.chars().all(|character| !is_phrase_kana(character))
            && is_punctuation(&line.tokens()[start - 1])
}

fn quotes_heard_sound(tokens: &[Token]) -> bool {
    let [quote, rest @ ..] = tokens else {
        return false;
    };
    let heard = match rest {
        [iu, rest @ ..] if iu.lemma_before_choice() == "言う" => rest,
        rest => rest,
    };
    quote.is_quote_particle()
        && heard.first().is_some_and(|noun| matches!(noun.surface.as_ref(), "音" | "声"))
}

fn closes_sound_phrase(line: Line, end: usize) -> bool {
    line.tokens().get(end).is_none_or(|token| {
        line.gap_before(end)
            || is_punctuation(token) && token.surface.chars().all(|character| !is_phrase_kana(character))
            || quotes_heard_sound(&line.tokens()[end..])
    })
}

pub(super) fn sound_phrase_at(line: Line, start: usize) -> Option<(usize, String)> {
    let tokens = line.tokens();
    if !opens_sound_phrase(line, start) {
        return None;
    }
    let mut end = start;
    while end < tokens.len()
        && (end == start || is_unbroken_before(line, end))
        && joins_sound_phrase(line, end)
        && !quotes_heard_sound(&tokens[end..])
    {
        end += 1;
    }
    if end == start || !closes_sound_phrase(line, end) {
        return None;
    }
    let phrase = joined_surface(&tokens[start..end]);
    paced_sound(&phrase)
        .filter(|_| is_among_breaths(line, start..end))
        .or_else(|| spell_sound_phrase(&phrase))
        .or_else(|| spell_cry(line, start..end))
        .map(|korean| (end, korean))
}

fn is_pause(token: &Token) -> bool {
    is_punctuation(token) && token.surface.chars().all(|c| matches!(c, '、' | ',' | '…' | '‥' | '.'))
}

fn is_breath(clause: &[Token]) -> bool {
    if clause.is_empty() || !clause.iter().all(|token| token.surface.chars().all(is_sound_kana)) {
        return false;
    }
    let text = joined_surface(clause);
    let mut cores = text.chars().filter(|&c| {
        !kana::is_small_kana_char(c) && !LONG_SOUND_MARKS.contains(&c)
    });
    let first = cores.next();
    cores.all(|c| Some(c) == first) || spell_sound_phrase(&text).is_some()
}

fn is_among_breaths(line: Line, span: Range<usize>) -> bool {
    if is_exclaimed_after(line, span.end) {
        return false;
    }
    let (before, after) = (&line.tokens()[..span.start], &line.tokens()[span.end..]);
    let paused_before = before.iter().rev().take_while(|token| is_pause(token)).count();
    let paused_after = after.iter().take_while(|token| is_pause(token)).count();
    let earlier = &before[..before.len() - paused_before];
    let opens = earlier.iter().rposition(is_punctuation).map_or(0, |at| at + 1);
    let later = &after[paused_after..];
    let closes = later.iter().position(is_punctuation).unwrap_or(later.len());
    paused_before > 0 && is_breath(&earlier[opens..])
        || paused_after > 0 && is_breath(&later[..closes])
}

fn morae(text: &str) -> usize {
    let sounds = |&c: &char| !kana::is_small_kana_char(c) || matches!(c, 'っ' | 'ッ');
    text.chars().filter(sounds).count()
}

fn is_te_form(text: &str) -> bool {
    morae(text) >= MIN_WORD_MORAE && text.ends_with(['て', 'で'])
}

fn is_word_in_head(token: &Token, head_part: &str) -> bool {
    let formal = semantic_class::has(token.lemma_base_untagged(), SemClass::FormalNounLemma);
    let sounded = token.is(pos::INTERJECTION)
        || token.is(pos::SUPPLEMENTARY_SYMBOL)
        || token.is(pos::PRONOUN) && token.surface.contains('ゃ');
    let predicate = token.is(pos::VERB) || token.is(pos::ADJECTIVE);
    !sounded && !formal && (predicate || morae(head_part) >= MIN_WORD_MORAE)
}

fn head_tokens(tokens: &[Token], head_chars: usize) -> impl Iterator<Item = (&Token, String)> {
    let mut offset = 0;
    tokens.iter().map_while(move |token| {
        let room = head_chars.checked_sub(offset).filter(|&room| room > 0)?;
        offset += token.surface.chars().count();
        Some((token, token.surface.chars().take(room).collect()))
    })
}

fn drawl_tokens(tokens: &[Token], head_chars: usize) -> impl Iterator<Item = &Token> {
    let mut offset = 0;
    tokens.iter().filter(move |token| {
        let starts = offset;
        offset += token.surface.chars().count();
        let draws = !token.surface.chars().all(|c| matches!(c, 'っ' | 'ッ' | 'ん' | 'ン'));
        starts > 0 && starts >= head_chars && draws
    })
}

fn is_misread_drawl(token: &Token) -> bool {
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::NOUN)
        || is_word_interjection(token, &token.surface)
}

fn is_shredded(tokens: &[Token], head_chars: usize) -> bool {
    let piece = |(token, head_part): (&Token, String)| {
        let loose =
            token.is(pos::NOUN) || token.is(pos::INTERJECTION) || token.is(pos::ADVERB);
        loose && morae(&head_part) == 1 && head_part == token.surface.as_ref()
    };
    head_tokens(tokens, head_chars).count() > 1 && head_tokens(tokens, head_chars).all(piece)
}

fn reads_drawn_cry(tokens: &[Token], cry: &DrawnCry, closed: bool) -> bool {
    let head_chars = cry.head.chars().count();
    let cut = drawl_tokens(tokens, head_chars).next().is_some();
    let nasal_cut = cry.nasal && !cry.head.chars().any(kana::is_small_kana_char);
    let lone_head = morae(&cry.head) == 1
        && cry.drawl >= MIN_LONE_HEAD_DRAWL
        && !tokens[0].is(pos::ADVERB);
    let lone_word = lone_head && !tokens[0].is(pos::INTERJECTION);
    let cut_apart = lone_head && drawl_tokens(tokens, head_chars).count() >= MIN_DRAWL_PIECES;
    let sounds_only = tokens
        .iter()
        .all(|token| token.is(pos::INTERJECTION) || is_punctuation(token));
    let foreign = tokens.iter().any(|token| run_part(token) == RunPart::Foreign);
    drawl_tokens(tokens, head_chars).any(is_misread_drawl)
        || cut && (nasal_cut || lone_word)
        || cut_apart
        || closed && (is_shredded(tokens, head_chars) || sounds_only && foreign)
}

fn is_exclaimed_after(line: Line, end: usize) -> bool {
    is_marked_after(line, end, is_exclaiming)
}

fn is_answering_word(token: &Token) -> bool {
    let surface = token.surface.as_ref();
    let lemma = token.lemma_base_untagged();
    let spelled_out = core_characters(surface) > 1;
    let names_a_word = !lemma.chars().all(is_sound_kana)
        || semantic_class::has(lemma, SemClass::WordInterjection);
    token.is(pos::INTERJECTION)
        && (semantic_class::has(surface, SemClass::WordInterjection)
            || spelled_out && names_a_word)
}

fn spell_cry(line: Line, span: Range<usize>) -> Option<String> {
    let phrase = line.origins().written_text(span.clone())?;
    let cut_short = phrase.ends_with(['っ', 'ッ']);
    let answer = semantic_class::has(
        phrase.trim_end_matches(['っ', 'ッ']),
        SemClass::WordInterjection,
    );
    let questioned = is_marked_after(line, span.end, is_questioning);
    let exclaimed = is_exclaimed_after(line, span.end);
    let surprised = questioned && (cut_short || exclaimed)
        || cut_short && (exclaimed || !answer);
    if let Some(korean) = surprised_shout(phrase).filter(|_| surprised) {
        return Some(korean);
    }
    let cry = drawn_cry(phrase)?;
    let tokens = &line.tokens()[span.clone()];
    let head_chars = cry.head.chars().count();
    let answers = cry.shape != CryShape::Ei && tokens.first().is_some_and(is_answering_word);
    let carried = tokens.first().is_some_and(|token| token.is(pos::PARTICLE))
        && span.start > 0
        && line.tokens()[span.start - 1].surface.contains(['、', ',']);
    if answers
        || carried
        || semantic_class::has(&cry.head, SemClass::WordInterjection)
        || semantic_class::has(&cry.opening, SemClass::WordInterjection)
    {
        return None;
    }
    if is_wail(&cry) {
        return Some(cry.korean);
    }
    if head_tokens(tokens, head_chars)
            .any(|(token, head_part)| is_word_in_head(token, &head_part))
        || is_te_form(&cry.head)
    {
        return None;
    }
    let closed = cut_short || exclaimed;
    let read = match cry.shape {
        CryShape::Ya | CryShape::Ei => {
            closed && (cry.strong || !tokens.iter().any(|token| token.is(pos::PRONOUN)))
        }
        CryShape::Drawn => reads_drawn_cry(tokens, &cry, closed),
    };
    read.then_some(cry.korean)
}

fn is_marked_after(line: Line, end: usize, mark: fn(&str) -> bool) -> bool {
    line.tokens()[end.min(line.tokens().len())..]
        .iter()
        .take_while(|token| is_punctuation(token))
        .any(|token| mark(&token.surface))
}

fn is_wail(cry: &DrawnCry) -> bool {
    let onset = cry.head.trim_end_matches(is_vowel_kana);
    cry.nasal && cry.drawl >= MIN_WAIL_DRAWL && morae(onset) == 1
}

pub(super) fn is_silent_drawl(line: Line, index: usize) -> bool {
    if !is_unbroken_before(line, index) {
        return false;
    }
    let (host, tail) = (&line.tokens()[index - 1], &line.tokens()[index]);
    let sounded = tail.is(pos::INTERJECTION);
    if !(sounded || tail.is(pos::ADJECTIVE)) || !drawls_on(&host.surface, &tail.surface) {
        return false;
    }
    let spells_the_vowel = host.surface.chars().next_back().is_some_and(is_vowel_kana);
    let answering = host.is(pos::INTERJECTION)
        && is_word_interjection(host, &host.surface)
        && (sounded || spells_the_vowel);
    let requesting = host.is(pos::INTERJECTION) && sounded && is_te_form(&host.surface);
    let described = host.pos.contains(NA_ADJECTIVE_POS) && tail.surface.starts_with(['え', 'ぇ']);
    answering || requesting || described
}

pub(super) fn continues_sound_chunk(line: Line, span: Range<usize>) -> bool {
    let tokens = line.tokens();
    let Some(inside) = tokens.get(span.clone()).filter(|inside| !inside.is_empty()) else {
        return false;
    };
    let mut shaped = false;
    for token in inside {
        let RunPart::Sound { shaped: part_shape } = run_part(token) else {
            return false;
        };
        shaped |= part_shape;
    }
    let mut start = span.start;
    while is_unbroken_before(line, start) {
        match run_part(&tokens[start - 1]) {
            RunPart::Sound { shaped: part_shape } => {
                shaped |= part_shape;
                start -= 1;
            }
            RunPart::Delimiter => break,
            RunPart::Foreign => return false,
        }
    }
    if start == span.start {
        return false;
    }
    let mut end = span.end;
    while is_unbroken_before(line, end) {
        match run_part(&tokens[end]) {
            RunPart::Sound { shaped: part_shape } => {
                shaped |= part_shape;
                end += 1;
            }
            RunPart::Delimiter => break,
            RunPart::Foreign => return false,
        }
    }
    shaped
}
