use crate::census;
use crate::cond_ast::Diag;
use crate::cst::{SourceId, SourceSpan};
use crate::rewrite_syntax::token_cond::CharSlice;
use std::fmt::{self, Debug};
use std::ops::Range;
use winnow::error::{
    ContextError, ErrMode, FromExternalError, StrContext, StrContextValue,
};
use winnow::prelude::*;
use winnow::stream::{LocatingSlice, Location, Stateful, Stream};
use winnow::token::take_while;

const PLUS_SIGN: char = '+';
const MINUS_SIGN: char = '-';
const BRACKET_OPEN: char = '[';
const BRACKET_CLOSE: char = ']';
const RANGE_COLON: char = ':';
const CHAIN_SOURCE: SourceId = SourceId(0);

pub(crate) const SPAN_SHAPE_MESSAGE: &str = "a character span has the form `[a:b]`";
pub(crate) const SPAN_INTEGER_MESSAGE: &str = "a and b of a character span are integers (negative allowed)";
pub(crate) const BOUND_PLUS_MESSAGE: &str = "do not write `+` before a number of a character span or character count range";
pub(crate) const BOUND_OVERFLOW_MESSAGE: &str = "number of a character span or character count range is too large (at most 2147483647)";
pub(crate) const COUNT_OVERFLOW_MESSAGE: &str = "number of a character count range is too large (at most 18446744073709551615)";

pub(crate) trait Bound: std::str::FromStr {
    const OVERFLOW_MESSAGE: &'static str;
}

impl Bound for i32 {
    const OVERFLOW_MESSAGE: &'static str = BOUND_OVERFLOW_MESSAGE;
}

impl Bound for usize {
    const OVERFLOW_MESSAGE: &'static str = COUNT_OVERFLOW_MESSAGE;
}

pub(crate) type Located<'a, S> = Stateful<LocatingSlice<&'a str>, S>;
pub(crate) type Parsed<T> = ModalResult<T, ContextError>;

pub(crate) fn rest<'a, S>(i: &Located<'a, S>) -> &'a str {
    <LocatingSlice<&'a str> as AsRef<&'a str>>::as_ref(&i.input)
}

pub(crate) fn expect(what: &'static str) -> StrContext {
    StrContext::Expected(StrContextValue::Description(what))
}

pub(crate) fn expect_char(what: char) -> StrContext {
    StrContext::Expected(StrContextValue::CharLiteral(what))
}

pub(crate) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn ident<'a, S: Debug>(i: &mut Located<'a, S>) -> Parsed<&'a str> {
    take_while(1.., is_name_char)
        .context(expect("identifier"))
        .parse_next(i)
}

#[derive(Debug)]
pub(crate) struct Culprit {
    pub(crate) message: &'static str,
    pub(crate) span: Range<usize>,
}

impl fmt::Display for Culprit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message)
    }
}

impl std::error::Error for Culprit {}

pub(crate) fn culprit_of(error: &ContextError) -> Option<&Culprit> {
    error.cause()?.downcast_ref::<Culprit>()
}

pub(crate) fn fail_with<T, S>(
    i: &Located<'_, S>,
    message: &'static str,
    span: Range<usize>,
) -> Parsed<T> {
    let error = <ContextError as FromExternalError<_, _>>::from_external_error(
        i,
        Culprit { message, span },
    );
    Err(ErrMode::Cut(error))
}

pub(crate) fn source_span(span: Range<usize>) -> SourceSpan {
    SourceSpan { source: CHAIN_SOURCE, start: span.start as u32, end: span.end as u32 }
}

const EXPECTED_PREFIX: &str = "expected";
const UNEXPECTED_INPUT: &str = "unexpected input";
const LINE_ENDED: &str = "condition ended";
const UNEXPECTED_CHARS: usize = 16;

pub(crate) fn describe_at(error: &ContextError, at: usize, text: &str) -> Diag {
    if let Some(culprit) = culprit_of(error) {
        return Diag { span: source_span(culprit.span.clone()), message: culprit.message.to_string() };
    }
    let mut labels = Vec::new();
    let mut expected = Vec::new();
    for context in error.context() {
        match context {
            StrContext::Label(label) => labels.push(label.to_string()),
            StrContext::Expected(what) => expected.push(what.to_string()),
            _ => {}
        }
    }
    let after: String = text[at..].chars().take(UNEXPECTED_CHARS).collect();
    let mut message = match (labels.is_empty(), after.is_empty()) {
        (false, _) => labels.join("; "),
        (true, true) => LINE_ENDED.to_string(),
        (true, false) => format!("{UNEXPECTED_INPUT} `{after}`"),
    };
    if !expected.is_empty() {
        message = format!("{message}, {EXPECTED_PREFIX}: {}", expected.join(" or"));
    }
    let width = text[at..].chars().next().map_or(0, char::len_utf8);
    Diag { span: source_span(at..at + width), message }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoundCount {
    Plus,
    Negative,
    Overflow,
}

impl BoundCount {
    pub(crate) fn count(self) {
        census::form(match self {
            BoundCount::Plus => "plus_bound",
            BoundCount::Negative => "negative_count_bound",
            BoundCount::Overflow => "overflow_bound",
        });
    }
}

pub(crate) struct BoundFault {
    pub(crate) message: &'static str,
    pub(crate) counted: Option<BoundCount>,
}

pub(crate) fn bound_fault<T: Bound>(text: &str, rule: RangeRule) -> Result<T, BoundFault> {
    let unsigned = text.strip_prefix([PLUS_SIGN, MINUS_SIGN]).unwrap_or(text);
    if unsigned.is_empty() || !unsigned.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(BoundFault { message: rule.integer, counted: None });
    }
    if text.starts_with(PLUS_SIGN) {
        return Err(BoundFault { message: BOUND_PLUS_MESSAGE, counted: Some(BoundCount::Plus) });
    }
    if text.starts_with(MINUS_SIGN) && !rule.minus {
        return Err(BoundFault { message: rule.integer, counted: Some(BoundCount::Negative) });
    }
    text.parse::<T>()
        .map_err(|_| BoundFault { message: T::OVERFLOW_MESSAGE, counted: Some(BoundCount::Overflow) })
}

#[derive(Clone, Copy)]
pub(crate) struct RangeRule {
    pub(crate) shape: &'static str,
    pub(crate) integer: &'static str,
    pub(crate) minus: bool,
}

pub(crate) const SLICE_RULE: RangeRule =
    RangeRule { shape: SPAN_SHAPE_MESSAGE, integer: SPAN_INTEGER_MESSAGE, minus: true };

pub(crate) enum FaultAt {
    Bracket(usize),
    Unclosed,
    Bound(Range<usize>),
}

pub(crate) struct RangeFault {
    pub(crate) message: &'static str,
    pub(crate) counted: Option<BoundCount>,
    pub(crate) at: FaultAt,
}

pub(crate) struct BracketBounds<T> {
    pub(crate) from: Option<T>,
    pub(crate) to: Option<T>,
    pub(crate) width: usize,
}

pub(crate) fn bracket_bounds<T: Bound>(
    after_open: &str,
    rule: RangeRule,
) -> Result<BracketBounds<T>, RangeFault> {
    let Some(close) = after_open.find(BRACKET_CLOSE) else {
        return Err(RangeFault { message: rule.shape, counted: None, at: FaultAt::Unclosed });
    };
    let width = BRACKET_OPEN.len_utf8() + close + BRACKET_CLOSE.len_utf8();
    let inner = &after_open[..close];
    let Some(colon) = inner.find(RANGE_COLON) else {
        return Err(RangeFault { message: rule.shape, counted: None, at: FaultAt::Bracket(width) });
    };
    let bound = |text: &str, start: usize| -> Result<Option<T>, RangeFault> {
        if text.is_empty() {
            return Ok(None);
        }
        bound_fault::<T>(text, rule).map(Some).map_err(|fault| RangeFault {
            message: fault.message,
            counted: fault.counted,
            at: match fault.counted {
                Some(_) => FaultAt::Bound(start..start + text.len()),
                None => FaultAt::Bracket(width),
            },
        })
    };
    let from_start = BRACKET_OPEN.len_utf8();
    let to_text = &inner[colon + RANGE_COLON.len_utf8()..];
    let to_start = from_start + colon + RANGE_COLON.len_utf8();
    let from = bound(&inner[..colon], from_start)?;
    let to = bound(to_text, to_start)?;
    Ok(BracketBounds { from, to, width })
}

pub(crate) fn char_range<'a, T: Bound, S: Debug>(
    rule: RangeRule,
    word_len: fn(&Located<'a, S>) -> usize,
) -> impl FnMut(&mut Located<'a, S>) -> Parsed<(Option<T>, Option<T>)> {
    move |i| {
        let Some(after_open) = rest(i).strip_prefix(BRACKET_OPEN) else {
            return Err(ErrMode::Backtrack(ContextError::new()));
        };
        let at = i.current_token_start();
        match bracket_bounds::<T>(after_open, rule) {
            Ok(bounds) => {
                i.next_slice(bounds.width);
                Ok((bounds.from, bounds.to))
            }
            Err(fault) => {
                if let Some(counted) = fault.counted {
                    counted.count();
                }
                let span = match fault.at {
                    FaultAt::Bracket(width) => at..at + width,
                    FaultAt::Unclosed => at..at + word_len(i),
                    FaultAt::Bound(range) => at + range.start..at + range.end,
                };
                fail_with(i, fault.message, span)
            }
        }
    }
}

pub(crate) fn char_slice(from: Option<i32>, to: Option<i32>) -> Result<CharSlice, String> {
    if from.is_none() && to.is_none() {
        return Err("character span is empty (`[:]`)".to_string());
    }
    if let (Some(a), Some(b)) = (from, to)
        && a >= 0
        && b >= 0
        && a >= b
    {
        return Err("a of a character span is b or more (the span is always empty)".to_string());
    }
    Ok(CharSlice { from, to })
}
