use crate::grammar_base::Parsed;
use crate::syntax::find_out;
use crate::unified::lexer::{find_top, matching_close};
use winnow::combinator::{alt, eof, peek, preceded, repeat_till, terminated};
use winnow::error::{ContextError, ErrMode};
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::{any, take_till, take_while};

pub(in crate::unified) fn gap<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    take_while(0.., char::is_whitespace).parse_next(i)
}

pub(in crate::unified) fn space<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    take_while(1.., char::is_whitespace).parse_next(i)
}

pub(in crate::unified) fn word<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    take_till(0.., char::is_whitespace).parse_next(i)
}

const PAREN_OPEN: char = '(';

fn ends_name(c: char) -> bool {
    c.is_whitespace() || c == ':' || c == '=' || c == '('
}

pub(in crate::unified) fn head_name<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    preceded(gap, take_till(0.., ends_name)).parse_next(i)
}

pub(in crate::unified) fn spaced_name<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    terminated(head_name, gap).parse_next(i)
}

pub(in crate::unified) fn up_to<'a>(
    mark: impl Parser<&'a str, (), ErrMode<ContextError>>,
) -> impl Parser<&'a str, &'a str, ErrMode<ContextError>> {
    repeat_till(0.., any, peek(alt((mark, eof.void())))).map(|((), ())| ()).take()
}

pub(in crate::unified) fn before_outside<'a>(
    needle: &'static str,
) -> impl FnMut(&mut &'a str) -> Parsed<&'a str> {
    move |i| match find_out(i, needle) {
        Some(at) => Ok(i.next_slice(at)),
        None => Err(ErrMode::Backtrack(ContextError::new())),
    }
}

pub(super) struct TopMask<'a> {
    pub(super) text: &'a str,
    pub(super) mask: Vec<bool>,
}

pub(super) fn before_top<'a>(top: &TopMask<'a>, needle: &'static str) -> impl FnMut(&mut &'a str) -> Parsed<&'a str> {
    move |i| {
        let read = top.text.len() - i.len();
        match find_top(i, &top.mask[read..], needle) {
            Some(at) => Ok(i.next_slice(at)),
            None => Err(ErrMode::Backtrack(ContextError::new())),
        }
    }
}

pub(in crate::unified) fn enclosed<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    let close = i.starts_with(PAREN_OPEN).then(|| matching_close(i, 0)).flatten();
    match close {
        Some(close) => Ok(&i.next_slice(close + 1)[1..close]),
        None => Err(ErrMode::Backtrack(ContextError::new())),
    }
}

pub(in crate::unified) fn before_last<'a>(mark: char) -> impl FnMut(&mut &'a str) -> Parsed<&'a str> {
    move |i| match i.rfind(mark) {
        Some(at) => Ok(i.next_slice(at)),
        None => Err(ErrMode::Backtrack(ContextError::new())),
    }
}

pub(in crate::unified) fn token<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    preceded(gap, take_till(1.., char::is_whitespace)).parse_next(i)
}
