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

pub const EXTENDED_TERMINAL_SYMBOLS: &str = "っッぅぁぃぇぉゃゅょー〜~♪☆★♡♥―—";

pub fn is_extended_terminal_symbol(character: char) -> bool {
    EXTENDED_TERMINAL_SYMBOLS.contains(character)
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

pub fn next_is_name_symbol<'a>(
    tokens: &'a [Token],
    origins: Origins<'a>,
    current: &Bunsetsu,
    next: Option<&Bunsetsu>,
    after_next: Option<&Bunsetsu>,
) -> bool {
    next.filter(|next| next.kind == BunsetsuKind::Symbol).is_some_and(|next| {
        let surfaces = symbol_surfaces(tokens, origins, next);
        surfaces.clone().next().is_some()
            && surfaces.clone().all(|surface| surface.chars().all(letters::is_alphanumeric))
            && (!{
                let mut letters = surfaces.flat_map(|surface| surface.chars()).peekable();
                letters.peek().is_some()
                    && letters.all(|c| {
                        ('ぁ'..='ゖ').contains(&c)
                            || matches!(c, 'ー' | 'ッ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ' | 'ャ' | 'ュ' | 'ョ')
                    })
            } || (!current.span.is_empty() && tokens[current.span.end - 1].surface.as_ref() == "の")
                || after_next.is_some_and(|after| after.kind != BunsetsuKind::Symbol))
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
const STAGE_DIRECTION_PAUSE_MARKS: &str = "♪♫〜~/";

fn is_stage_direction_pause(token: &Token) -> bool {
    token.surface.chars().all(|character| STAGE_DIRECTION_PAUSE_MARKS.contains(character))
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

pub fn ends_stage_direction<'a>(
    before: impl DoubleEndedIterator<Item = &'a Token>,
    mut after: impl Iterator<Item = &'a Token>,
) -> bool {
    let close = after.find(|token| !is_stage_direction_pause(token));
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
