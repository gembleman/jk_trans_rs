use std::borrow::Cow;
use std::ops::Range;
use winnow::combinator::{alt, delimited, preceded};
use winnow::token::{one_of, take_till, take_while};
use winnow::{ModalResult, Parser};

pub const QUOTE: char = '"';
pub const ESCAPE: char = '\\';
pub const UNCLOSED_QUOTE_MESSAGE: &str = "missing closing quote";
pub const LEADING_EQUALS_MESSAGE: &str = "an unquoted value cannot start with `=` (for a literal, use quotes as in `s=\"=value\"`)";
const EMPTY_VALUE_MESSAGE: &str = "an empty value cannot be used";
const BARE_SHAPE_MESSAGE: &str = "wrap in double quotes if it contains spaces or quotes";
const AFTER_QUOTE_MESSAGE: &str = "there is more text after the closing quote";
const LITERAL_MARK: char = '=';
const ESCAPE_SHAPE_MESSAGE: &str = "the only escapes are `\\u{hex}`, `\\\\` and `\\\"`";
const CODE_POINT_MESSAGE: &str = "not a Unicode character";
const CODE_POINT_OPEN: &str = "u{";
const CODE_POINT_CLOSE: char = '}';
const CODE_POINT_MAX_DIGITS: usize = 6;
const CODE_POINT_RADIX: u32 = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuoteFault {
    Unclosed,
    Escape,
    CodePoint(u32),
}

impl QuoteFault {
    pub fn headline(self) -> &'static str {
        match self {
            QuoteFault::Unclosed => UNCLOSED_QUOTE_MESSAGE,
            QuoteFault::Escape => ESCAPE_SHAPE_MESSAGE,
            QuoteFault::CodePoint(_) => CODE_POINT_MESSAGE,
        }
    }

    pub fn message(self) -> String {
        match self {
            QuoteFault::CodePoint(code) => format!("{}: {code:X}", self.headline()),
            _ => self.headline().to_string(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QuoteError {
    pub fault: QuoteFault,
    pub range: Range<usize>,
}

impl QuoteError {
    pub fn shifted(self, by: usize) -> Self {
        QuoteError { range: self.range.start + by..self.range.end + by, ..self }
    }
}

pub struct Quoted<'a> {
    pub text: Cow<'a, str>,
    pub len: usize,
}

#[derive(Clone, Copy)]
pub enum Chunk {
    Bare(char),
    Quoted { len: usize, closed: bool },
}

#[derive(Clone, Copy)]
enum Piece<'a> {
    Close,
    Backslash,
    Plain(&'a str),
}

fn piece<'a>(rest: &mut &'a str) -> ModalResult<Piece<'a>> {
    alt((
        QUOTE.value(Piece::Close),
        ESCAPE.value(Piece::Backslash),
        take_till(1.., [QUOTE, ESCAPE]).map(Piece::Plain),
    ))
    .parse_next(rest)
}

fn escaped_code(rest: &mut &str) -> ModalResult<u32> {
    let digits = take_while(1..=CODE_POINT_MAX_DIGITS, |c: char| c.is_ascii_hexdigit());
    alt((
        one_of([QUOTE, ESCAPE]).map(u32::from),
        delimited(CODE_POINT_OPEN, digits, CODE_POINT_CLOSE)
            .try_map(|found| u32::from_str_radix(found, CODE_POINT_RADIX)),
    ))
    .parse_next(rest)
}

pub fn escape(input: &str) -> Result<(char, usize), QuoteError> {
    let mut rest = input;
    let code = preceded(ESCAPE, escaped_code)
        .parse_next(&mut rest)
        .map_err(|_| QuoteError { fault: QuoteFault::Escape, range: 0..ESCAPE.len_utf8() })?;
    let len = input.len() - rest.len();
    char::from_u32(code)
        .map(|found| (found, len))
        .ok_or(QuoteError { fault: QuoteFault::CodePoint(code), range: 0..len })
}

pub fn quoted_len(input: &str) -> Option<usize> {
    let mut rest = input.strip_prefix(QUOTE)?;
    loop {
        match piece(&mut rest).ok()? {
            Piece::Close => return Some(input.len() - rest.len()),
            Piece::Backslash => {
                let mut skipped = rest.chars();
                skipped.next()?;
                rest = skipped.as_str();
            }
            Piece::Plain(_) => {}
        }
    }
}

pub fn quoted(input: &str) -> Result<Quoted<'_>, QuoteError> {
    let unclosed = || QuoteError { fault: QuoteFault::Unclosed, range: 0..QUOTE.len_utf8() };
    let mut rest = input.strip_prefix(QUOTE).ok_or_else(unclosed)?;
    let mut plain = "";
    let mut decoded: Option<String> = None;
    loop {
        let at = input.len() - rest.len();
        match piece(&mut rest).map_err(|_| unclosed())? {
            Piece::Close => {
                let text = decoded.map_or(Cow::Borrowed(plain), Cow::Owned);
                return Ok(Quoted { text, len: input.len() - rest.len() });
            }
            Piece::Plain(run) => match &mut decoded {
                Some(text) => text.push_str(run),
                None => plain = run,
            },
            Piece::Backslash => {
                let (found, len) = escape(&input[at..]).map_err(|error| error.shifted(at))?;
                decoded.get_or_insert_with(|| plain.to_string()).push(found);
                rest = &input[at + len..];
            }
        }
    }
}

pub fn whole(text: &str) -> Result<Option<Cow<'_, str>>, QuoteError> {
    if quoted_len(text) != Some(text.len()) {
        return Ok(None);
    }
    quoted(text).map(|read| Some(read.text))
}

pub fn content_chars(content: &str) -> impl Iterator<Item = Result<(Range<usize>, char), QuoteError>> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = &content[at..];
        let first = rest.chars().next()?;
        let read = if first == ESCAPE { escape(rest) } else { Ok((first, first.len_utf8())) };
        match read {
            Ok((found, len)) => {
                let range = at..at + len;
                at += len;
                Some(Ok((range, found)))
            }
            Err(error) => {
                let error = error.shifted(at);
                at = content.len();
                Some(Err(error))
            }
        }
    })
}

pub fn chunks(text: &str) -> impl Iterator<Item = (usize, Chunk)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = &text[at..];
        let first = rest.chars().next()?;
        let (chunk, len) = if first == QUOTE {
            let found = quoted_len(rest);
            let len = found.unwrap_or(rest.len());
            (Chunk::Quoted { len, closed: found.is_some() }, len)
        } else {
            (Chunk::Bare(first), first.len_utf8())
        };
        let start = at;
        at += len;
        Some((start, chunk))
    })
}

pub fn outside_quotes(text: &str) -> impl Iterator<Item = (usize, char)> + '_ {
    chunks(text).filter_map(|(at, chunk)| match chunk {
        Chunk::Bare(found) => Some((at, found)),
        Chunk::Quoted { .. } => None,
    })
}

pub fn split_outside_quotes<'a>(text: &'a str, separator: &'a str) -> impl Iterator<Item = &'a str> {
    let mut rest = Some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let found = outside_quotes(text).map(|(at, _)| at).find(|&at| text[at..].starts_with(separator));
        rest = found.map(|at| &text[at + separator.len()..]);
        Some(found.map_or(text, |at| &text[..at]))
    })
}

pub fn unclosed_quote(text: &str) -> Option<usize> {
    chunks(text).find(|(_, chunk)| matches!(chunk, Chunk::Quoted { closed: false, .. })).map(|(at, _)| at)
}

pub fn quoted_texts(text: &str) -> impl Iterator<Item = Cow<'_, str>> {
    chunks(text).filter_map(|(at, chunk)| match chunk {
        Chunk::Quoted { .. } => quoted(&text[at..]).ok().map(|read| read.text),
        Chunk::Bare(_) => None,
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ValueFault {
    Empty,
    BareQuote,
    AfterQuote,
    Whitespace,
    LeadingEquals,
    Quote(QuoteFault),
}

impl ValueFault {
    pub fn headline(self) -> &'static str {
        match self {
            ValueFault::Empty => EMPTY_VALUE_MESSAGE,
            ValueFault::BareQuote | ValueFault::Whitespace => BARE_SHAPE_MESSAGE,
            ValueFault::AfterQuote => AFTER_QUOTE_MESSAGE,
            ValueFault::LeadingEquals => LEADING_EQUALS_MESSAGE,
            ValueFault::Quote(fault) => fault.headline(),
        }
    }

    pub fn message(self) -> String {
        match self {
            ValueFault::Quote(fault) => fault.message(),
            _ => self.headline().to_string(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValueError {
    pub fault: ValueFault,
    pub range: Range<usize>,
}

pub struct Written<'a> {
    pub text: Cow<'a, str>,
    pub quoted: bool,
}

pub fn written_value(raw: &str) -> Result<Written<'_>, ValueError> {
    let refused = |fault, range| Err(ValueError { fault, range });
    if raw.is_empty() {
        return refused(ValueFault::Empty, 0..0);
    }
    if raw.starts_with(QUOTE) {
        let read = quoted(raw).map_err(|error| ValueError {
            fault: ValueFault::Quote(error.fault),
            range: error.range,
        })?;
        if read.len != raw.len() {
            return refused(ValueFault::AfterQuote, read.len..raw.len());
        }
        return Ok(Written { text: read.text, quoted: true });
    }
    if raw.starts_with(LITERAL_MARK) {
        return refused(ValueFault::LeadingEquals, 0..raw.len());
    }
    if let Some(at) = raw.find(QUOTE) {
        return refused(ValueFault::BareQuote, at..raw.len());
    }
    if let Some((at, found)) = raw.char_indices().find(|(_, c)| c.is_whitespace()) {
        return refused(ValueFault::Whitespace, at..at + found.len_utf8());
    }
    Ok(Written { text: Cow::Borrowed(raw), quoted: false })
}
