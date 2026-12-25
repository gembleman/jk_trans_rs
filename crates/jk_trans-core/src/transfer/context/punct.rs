use jk_trans_rules_ir::char_class::{is_feeling_mark, is_heart_or_note, is_pictograph};
use jk_trans_text::letters;
use super::*;

pub const STRICT_TERMINAL_PUNCT: &str = ".。!?…";
pub const SENTENCE_END_MARKS: &[char] = &['.', '。', '!', '?', '…'];
pub const TEXT_SENTENCE_END_MARKS: &[char] = &['.', '。', '!', '?', '…', '！', '？'];
pub const SENTENCE_END_MARKS_NO_ELLIPSIS: &[char] = &['。', '!', '?', '.'];
pub const TERMINAL_MARK_CHARS: &str = "。!?";
pub const COMMA_MARKS: &[char] = &['、', ','];
pub const TILDE_MARKS: &[char] = &['~', '〜'];
pub const QUESTION_MARKS: &[char] = &['?'];
pub const TEXT_QUESTION_MARKS: &[char] = &['?', '？'];
pub const ELLIPSIS_MARKS: &[char] = &['…', '‥', '⋯'];
pub const DASH_MARKS: &[char] = &['―', '─', '—'];
pub const OPENING_QUOTE_MARKS: &[char] = &['「', '『'];
pub const CLOSING_QUOTE_MARKS: &[char] = &['」', '』'];
pub const EXCLAMATION_MARKS: &[char] = &['!'];

pub fn is_sentence_end_surface(surface: &str) -> bool {
    is_single_mark(surface, SENTENCE_END_MARKS_NO_ELLIPSIS)
}

pub fn is_dialogue_elongation(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "ー" | "~" | "〜" | "っ" | "ッ")
}

pub fn is_comma_surface(surface: &str) -> bool {
    is_single_mark(surface, COMMA_MARKS)
}

pub fn is_tilde_surface(surface: &str) -> bool {
    is_single_mark(surface, TILDE_MARKS)
}

pub fn is_question_surface(surface: &str) -> bool {
    is_single_mark(surface, QUESTION_MARKS)
}

pub fn is_opening_quote_surface(surface: &str) -> bool {
    is_single_mark(surface, OPENING_QUOTE_MARKS)
}

pub fn is_closing_quote_surface(surface: &str) -> bool {
    is_single_mark(surface, CLOSING_QUOTE_MARKS)
}

pub fn is_exclamation_surface(surface: &str) -> bool {
    is_single_mark(surface, EXCLAMATION_MARKS)
}

fn is_single_mark(surface: &str, marks: &[char]) -> bool {
    let mut chars = surface.chars();
    chars.next().is_some_and(|c| marks.contains(&c)) && chars.as_str().is_empty()
}

pub fn is_terminal_punctuation_span(tokens: &[Token], span: &NormalizedSpan) -> bool {
    let mut saw_char = false;
    let mut any_strict = false;
    let mut all_extended = true;
    for view in &tokens[span.start..span.end] {
        for character in view.surface.chars() {
            saw_char = true;
            if STRICT_TERMINAL_PUNCT.contains(character) {
                any_strict = true;
            } else if !is_extended_terminal_symbol(character) {
                all_extended = false;
            }
        }
    }
    any_strict || (saw_char && all_extended)
}

pub fn is_ellipsis_only_span(tokens: &[Token], span: &NormalizedSpan) -> bool {
    let mut marks = tokens[span.start..span.end].iter().flat_map(|view| view.surface.chars()).peekable();
    marks.peek().is_some() && marks.all(|character| ELLIPSIS_MARKS.contains(&character))
}

pub fn is_literal_newline_span(tokens: &[Token], span: &NormalizedSpan) -> bool {
    let is_backslash = matches!(
        &tokens[span.start..span.end],
        [only] if matches!(only.surface.as_ref(), "\\" | "¥")
    );
    is_backslash
        && tokens
            .get(span.end)
            .is_some_and(|token| token.surface.as_ref() == "n")
}

pub const EXTENDED_TERMINAL_SYMBOLS: &str = "っッぅぁぃぇぉゃゅょー〜~☆★―—";

pub fn is_extended_terminal_symbol(character: char) -> bool {
    EXTENDED_TERMINAL_SYMBOLS.contains(character) || is_heart_or_note(character)
}

fn ends_clause(token: &Token) -> bool {
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::AUX_VERB)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::FINAL_PARTICLE)
        || token.is(pos::INTERJECTION)
        || (!token.surface.is_empty()
            && token.surface.chars().all(|c| STRICT_TERMINAL_PUNCT.contains(c)))
}

fn is_feeling_token(token: &Token) -> bool {
    !token.surface.is_empty() && token.surface.chars().all(is_feeling_mark)
}

fn has_heart_or_note(token: &Token) -> bool {
    token.surface.chars().any(is_heart_or_note)
}

pub fn feeling_mark_ends_at(tokens: &[Token], end: usize) -> bool {
    let run = &tokens[..end];
    let Some(last) = run.last().filter(|last| is_feeling_token(last)) else {
        return false;
    };
    has_heart_or_note(last)
        || run.iter().rev().find(|token| !is_feeling_token(token)).is_some_and(ends_clause)
}

pub fn has_clause_feeling_mark<'a>(tokens: impl Iterator<Item = &'a Token>) -> bool {
    let mut after_clause = false;
    let mut pending = false;
    for token in tokens {
        if is_feeling_token(token) {
            if has_heart_or_note(token) {
                return true;
            }
            pending |= after_clause && token.surface.chars().any(is_pictograph);
            continue;
        }
        if pending && !token.is_particle_or_aux() {
            return true;
        }
        pending = false;
        after_clause = ends_clause(token);
    }
    pending
}

pub fn is_comma_span(tokens: &[Token], span: &NormalizedSpan) -> bool {
    tokens[span.start..span.end]
        .iter()
        .any(|view| is_comma_surface(view.surface.as_ref()))
}

pub fn symbol_surfaces<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    segment: &Bunsetsu,
) -> impl Iterator<Item = &'a str> + Clone {
    let event_surface = segment.event().map(|_| origins.symbol_surface(tokens, segment));
    let span_tokens = if event_surface.is_some() { &[][..] } else { &tokens[segment.span.start..segment.span.end] };
    event_surface.into_iter().chain(span_tokens.iter().map(|view| view.surface.as_ref()))
}

fn is_spoken_kana(letter: char) -> bool {
    ('ぁ'..='ゖ').contains(&letter)
        || matches!(letter, 'ー' | 'ッ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ャ' | 'ュ' | 'ョ')
}

fn modifies_past_blank<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    current: &Bunsetsu,
    following: &[Bunsetsu],
) -> bool {
    let shown = |span: &NormalizedSpan| {
        tokens[span.start..span.end].iter().filter(|token| !token.surface.is_empty())
    };
    let ends_adnominal = shown(&current.span).next_back().is_some_and(|last| {
        (last.is(pos::VERB) || last.is(pos::ADJECTIVE) || last.is(pos::AUX_VERB))
            && (last.form.is(JaForm::Terminal) || last.form.is(JaForm::Adnominal))
    });
    ends_adnominal
        && following
            .iter()
            .find(|segment| {
                symbol_surfaces(tokens, origins, segment)
                    .any(|surface| !surface.is_empty() && !is_comma_surface(surface))
            })
            .and_then(|segment| shown(&segment.span).next())
            .is_some_and(|first| {
                first.is_nominal_word()
                    || first.is(pos::ADJECTIVAL_NOUN)
                    || first.is(pos::ADNOMINAL)
                    || first.is(pos::PREFIX)
                    || first.form.is(JaForm::Adnominal)
            })
}

pub fn next_is_name_symbol<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    current: &Bunsetsu,
    following: &[Bunsetsu],
) -> bool {
    following.first().filter(|next| next.kind == BunsetsuKind::Symbol).is_some_and(|next| {
        let mut letters = symbol_surfaces(tokens, origins, next).flat_map(str::chars);
        if letters.clone().next().is_none() {
            return modifies_past_blank(tokens, origins, current, following);
        }
        letters.clone().all(letters::is_alphanumeric)
            && (!letters.all(is_spoken_kana)
                || (!current.span.is_empty() && tokens[current.span.end - 1].surface.as_ref() == "の")
                || following.get(1).is_some_and(|after| after.kind != BunsetsuKind::Symbol))
    })
}

pub fn is_closing_bracket_only_span(tokens: &[Token], span: &NormalizedSpan) -> bool {
    if span.is_empty() {
        return false;
    }
    tokens[span.start..span.end].iter().all(|view| is_closing_bracket_only_text(&view.surface))
}

fn is_closing_bracket_only_text(text: &str) -> bool {
    text.chars().all(|character| CLOSING_BRACKET_ONLY_PUNCT.contains(character))
}

fn is_bracket_boundary_text(text: &str) -> bool {
    text.chars().all(|character| {
        matches!(
            character,
            ')' | ']' | '」' | '』' | '】' | '〉' | '》' | '>' | '"' | '\'' | '('
                | '“' | '”' | '‘' | '’' | '[' | '〔' | '〕'
        )
    })
}

pub fn is_event_bracket_boundary(
    origins: Origins,
    segment: &Bunsetsu,
    closing_only: bool,
) -> Option<bool> {
    let event = origins.event(segment.event()?)?;
    let surface = event.presentation.surface_text();
    Some(if closing_only { is_closing_bracket_only_text(surface) } else { is_bracket_boundary_text(surface) })
}

pub const CLOSING_BRACKET_ONLY_PUNCT: &str = ")]」』】〉》>”’〕";

const STAGE_DIRECTION_OPEN: &str = "(";
const STAGE_DIRECTION_CLOSE: &str = ")";
pub const STAGE_DIRECTION_PAUSE_MARKS: &str = "〜~/、";
pub const STAGE_DIRECTION_END_MARKS: &str = "〜~/、。";

fn is_stage_direction_pause(token: &Token, marks: &str) -> bool {
    token.surface.chars().all(|character| marks.contains(character) || is_heart_or_note(character))
}

fn opener_follows_nominal<'a>(mut before: impl DoubleEndedIterator<Item = &'a Token>) -> Option<bool> {
    let mut closed = 0usize;
    while let Some(token) = before.next_back() {
        match token.surface.as_ref() {
            STAGE_DIRECTION_CLOSE => closed += 1,
            STAGE_DIRECTION_OPEN if closed == 0 => {
                return Some(before.next_back().is_some_and(Token::is_nominal_word));
            }
            STAGE_DIRECTION_OPEN => closed -= 1,
            _ => {}
        }
    }
    None
}

pub fn is_within_stage_direction<'a>(before: impl DoubleEndedIterator<Item = &'a Token>) -> bool {
    opener_follows_nominal(before).is_some()
}

pub fn ends_stage_direction<'a>(
    before: impl DoubleEndedIterator<Item = &'a Token>,
    mut after: impl Iterator<Item = &'a Token>,
    marks: &str,
) -> bool {
    let close = after.find(|token| !is_stage_direction_pause(token, marks));
    if close.is_some_and(|mark| mark.surface.as_ref() != STAGE_DIRECTION_CLOSE) {
        return false;
    }
    let resumed = close.and_then(|_| after.next());
    opener_follows_nominal(before).is_some_and(|annotates| {
        resumed.is_none_or(|token| !annotates && !token.is_particle_or_aux())
    })
}

pub fn is_open_predicate_ending(token: &Token) -> bool {
    let inflecting = token.is(pos::VERB) || (token.is(pos::AUX_VERB) && !token.is_da_or_desu_aux());
    let negated_manner = token.is_lemma(pos::AUX_VERB, "ず");
    token.is_te_de() || negated_manner || (inflecting && token.form.is_stem_continuative())
}
