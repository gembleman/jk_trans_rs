use super::chain_cond_parse::{NESTING_LIMIT, NESTING_MESSAGE};
use super::cursor::Cursor;
use crate::census;
use super::error::{Result, Span, UnifiedError};
use super::hir::{Arm, Clause, Guard, LookKind, PatBody, PatItem, Quant, TextOrigin};
use super::lexer::{STRAY_CLOSER_MESSAGE, matching_close, split_top_str};
use std::ops::Range;

const WORD_STOPS: &str = "[](){}|:?*+,;@#";
const LOOKS: [(&str, LookKind); 10] = [
    ("(!<", LookKind::NotBehind),
    ("(!>", LookKind::NotAhead),
    ("(!head", LookKind::NotHead),
    ("(!dep", LookKind::NotDep),
    ("(<", LookKind::Behind),
    ("(>", LookKind::Ahead),
    ("(head+", LookKind::HeadPlus),
    ("(dep+", LookKind::DepPlus),
    ("(head", LookKind::Head),
    ("(dep", LookKind::Dep),
];
const EXCERPT_CHARS: usize = 24;
const REPEAT_COUNT_MESSAGE: &str = "the repeat count is too large (max 4294967295)";
const UNSUPPORTED_REPEAT_MESSAGE: &str = "`+`·`{n,m}` repeats are not used (use `*`·`*N`)";

pub trait PatternSite {
    fn file_offset(&self, offset: usize) -> usize;
    fn span(&self, offset: usize, len: usize) -> Span;
}

struct Failure {
    at: usize,
    width: usize,
    message: String,
}

impl Failure {
    fn placed(self, site: &dyn PatternSite) -> UnifiedError {
        UnifiedError::at(site.span(self.at, self.width), self.message)
    }
}

type Parsed<T> = std::result::Result<T, Failure>;

impl<'a> Cursor<'a> {
    fn item_word(&mut self) -> &'a str {
        self.take_while(|c| !(c.is_whitespace() || WORD_STOPS.contains(c)))
    }

    fn excerpt(&self) -> String {
        self.rest().chars().take(EXCERPT_CHARS).collect()
    }

    fn fail_at(&self, at: usize, width: usize, message: &str) -> Failure {
        Failure { at, width, message: format!("pattern: {message}: `{}`", self.excerpt()) }
    }

    fn fail(&self, message: &str) -> Failure {
        let width = self.excerpt().split_whitespace().next().map_or(1, str::len);
        self.fail_at(self.at, width, message)
    }

    fn expect(&mut self, c: char) -> Parsed<()> {
        if self.peek() == Some(c) {
            self.bump();
            Ok(())
        } else {
            Err(self.fail(&format!("expected `{c}`")))
        }
    }

    fn count(&mut self) -> Parsed<Option<u32>> {
        let start = self.at;
        let digits = self.take_while(|c| c.is_ascii_digit());
        if digits.is_empty() {
            return Ok(None);
        }
        let too_large = |_| self.fail_at(start, digits.len(), REPEAT_COUNT_MESSAGE);
        digits.parse().map(Some).map_err(too_large)
    }

    fn bracketed(&mut self) -> Parsed<(String, Range<usize>)> {
        let open = self.at;
        let inner = self.enclosed().ok_or_else(|| self.fail("no `]` matching `[`"))?;
        let trimmed = inner.trim();
        let start = open + '['.len_utf8() + (inner.len() - inner.trim_start().len());
        Ok((trimmed.to_string(), start..start + trimmed.len()))
    }

    fn try_name(&mut self) -> Option<(String, Range<usize>)> {
        let saved = self.at;
        let word = self.item_word();
        if !word.is_empty() && self.peek() == Some(':') {
            let span = saved..saved + word.len();
            self.bump();
            self.skip_space();
            return Some((word.to_string(), span));
        }
        self.at = saved;
        None
    }

    fn enter_level(&self, depth: usize) -> Parsed<usize> {
        if depth >= NESTING_LIMIT {
            let width = self.peek().map_or(1, char::len_utf8);
            return Err(Failure { at: self.at, width, message: NESTING_MESSAGE.to_string() });
        }
        Ok(depth + 1)
    }

    fn parse_seq(&mut self, depth: usize) -> Parsed<Vec<PatItem>> {
        let mut items = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                None | Some(')') | Some('|') => break,
                _ => items.push(self.parse_elem(depth)?),
            }
        }
        Ok(items)
    }

    fn parse_arms(&mut self, depth: usize) -> Parsed<Vec<Arm>> {
        let mut arms = Vec::new();
        loop {
            self.skip_space();
            let label = if self.eat_exact("#") { Some(self.item_word().to_string()) } else { None };
            let items = self.parse_seq(depth)?;
            arms.push(Arm { label, items });
            if self.peek() == Some('|') {
                self.bump();
            } else {
                break;
            }
        }
        Ok(arms)
    }

    fn group_arms(&mut self, depth: usize) -> Parsed<Vec<Arm>> {
        let inner_depth = self.enter_level(depth)?;
        self.expect('(')?;
        let arms = self.parse_arms(inner_depth)?;
        self.expect(')')?;
        Ok(arms)
    }

    fn parse_body(&mut self, depth: usize) -> Parsed<(PatBody, Range<usize>)> {
        match self.peek() {
            Some('[') => {
                let (test, span) = self.bracketed()?;
                Ok((PatBody::Test(test), span))
            }
            Some('(') => {
                let start = self.at;
                let arms = self.group_arms(depth)?;
                Ok((PatBody::Group(arms), start..self.at))
            }
            _ => {
                let start = self.at;
                let word = self.item_word();
                if word.is_empty() {
                    return Err(self.fail("not a pattern item"));
                }
                if self.peek() == Some('[') {
                    let (body, span) = self.bracketed()?;
                    return Ok((PatBody::Head { head: word.to_string(), body }, span));
                }
                if self.peek() == Some('(') {
                    let group = self.at;
                    let arms = self.group_arms(depth)?;
                    let body = PatBody::HeadGroup { head: word.to_string(), arms };
                    return Ok((body, group..self.at));
                }
                Ok((PatBody::Bare(word.to_string()), start..start + word.len()))
            }
        }
    }

    fn at_count_brace(&self) -> bool {
        self.peek() == Some('{') && self.rest()[1..].starts_with(|c: char| c.is_ascii_digit())
    }

    fn parse_quant(&mut self) -> Parsed<Quant> {
        match self.peek() {
            Some('?') => {
                self.bump();
                Ok(Quant::Opt)
            }
            Some('*') => {
                self.bump();
                let limit = self.count()?;
                let lazy = self.eat_exact("?");
                Ok(Quant::Star { limit, lazy })
            }
            Some('+') => Err(self.fail(UNSUPPORTED_REPEAT_MESSAGE)),
            _ if self.at_count_brace() => Err(self.fail(UNSUPPORTED_REPEAT_MESSAGE)),
            _ => Ok(Quant::ONE),
        }
    }

    fn starts_look(&self, prefix: &str) -> bool {
        let Some(after) = self.rest().strip_prefix(prefix) else { return false };
        !prefix.ends_with(char::is_alphabetic) || after.starts_with(char::is_whitespace)
    }

    fn parse_elem(&mut self, depth: usize) -> Parsed<PatItem> {
        for (prefix, kind) in LOOKS {
            if self.starts_look(prefix) {
                let inner_depth = self.enter_level(depth)?;
                let start = self.at;
                self.at += prefix.len();
                let items = self.parse_seq(inner_depth)?;
                self.expect(')')?;
                let body_span = start..self.at;
                let body_origin = self.origin_of(&body_span);
                let body = PatBody::Look { kind, items };
                let (name, name_span, anchor, quant, action) = (None, None, false, Quant::ONE, None);
                let quant_span = self.at..self.at;
                return Ok(PatItem { name, name_span, anchor, body, body_span, body_origin, quant, quant_span, action });
            }
        }
        let mut name = None;
        let mut name_span = None;
        let mut anchor = false;
        if self.eat_exact("@") {
            anchor = true;
        } else if let Some((found, span)) = self.try_name() {
            name = Some(found);
            name_span = Some(span);
            if self.eat_exact("@") {
                anchor = true;
            }
        }
        let (body, body_span) = self.parse_body(depth)?;
        let body_origin = self.origin_of(&body_span);
        let quant_start = self.at;
        let quant = self.parse_quant()?;
        let quant_span = quant_start..self.at;
        let action = self.parse_action()?;
        Ok(PatItem { name, name_span, anchor, body, body_span, body_origin, quant, quant_span, action })
    }

    fn origin_of(&self, span: &Range<usize>) -> TextOrigin {
        TextOrigin::mapped(&self.text[span.clone()], span.start, &|offset| offset)
    }

    fn parse_action(&mut self) -> Parsed<Option<Clause>> {
        if self.peek() != Some('{') || self.at_count_brace() {
            return Ok(None);
        }
        let inner_at = self.at + 1;
        let inner = self.enclosed().ok_or_else(|| self.fail("no `}` matching `{`"))?;
        let text = inner.trim();
        census::origin(&census::INLINE_ORIGIN, text);
        let text_at = inner_at + (inner.len() - inner.trim_start().len());
        let origin = self.origin_of(&(text_at..text_at + text.len()));
        Ok(Some(Clause { text: text.to_string(), origin }))
    }
}

fn locate_items(items: &mut [PatItem], to_file: &dyn Fn(usize) -> usize) {
    for item in items {
        item.body_span = to_file(item.body_span.start)..to_file(item.body_span.end);
        item.body_origin.remap(to_file);
        item.quant_span = to_file(item.quant_span.start)..to_file(item.quant_span.end);
        item.name_span = item.name_span.take().map(|span| to_file(span.start)..to_file(span.end));
        if let Some(action) = &mut item.action {
            action.origin.remap(to_file);
        }
        match &mut item.body {
            PatBody::Look { items, .. } => locate_items(items, to_file),
            PatBody::Group(arms) | PatBody::HeadGroup { arms, .. } => {
                arms.iter_mut().for_each(|arm| locate_items(&mut arm.items, to_file));
            }
            PatBody::Test(_) | PatBody::Bare(_) | PatBody::Head { .. } => {}
        }
    }
}

impl Cursor<'_> {
    fn parse_all(&mut self) -> Parsed<Vec<PatItem>> {
        let items = self.parse_seq(0)?;
        self.skip_space();
        if self.peek().is_some() {
            return Err(self.fail("unreadable text at the end of the pattern"));
        }
        Ok(items)
    }
}

pub fn parse_pattern(text: &str, site: &dyn PatternSite) -> Result<Vec<PatItem>> {
    let mut items = Cursor::new(text).parse_all().map_err(|failure| failure.placed(site))?;
    locate_items(&mut items, &|offset| site.file_offset(offset));
    Ok(items)
}

const GUARD_LINE_END: &str = "end of line";
const GUARD_OR_NEXT: &str = "`||`";
const GUARD_AND_NEXT: &str = "`&&`";
const GUARD_GROUP_END: &str = "`)`";

pub struct GuardSource<'a> {
    pub locate: &'a dyn Fn(&str) -> Clause,
    pub error_at: &'a dyn Fn(&str, &str) -> UnifiedError,
}

pub fn parse_guard(source: &GuardSource, text: &str) -> Result<Guard> {
    parse_or(source, text, GUARD_LINE_END, 0)
}

fn guard_parts<'a>(source: &GuardSource, text: &'a str, needle: &str) -> Result<Vec<&'a str>> {
    split_top_str(text, needle).map_err(|stray| (source.error_at)(stray.bracket(text), STRAY_CLOSER_MESSAGE))
}

fn parse_or(source: &GuardSource, text: &str, next: &str, depth: usize) -> Result<Guard> {
    let parts = guard_parts(source, text, "||")?;
    if parts.len() > 1 {
        let last = parts.len() - 1;
        let parts = parts.into_iter().enumerate().map(|(at, part)| {
            parse_and(source, part, if at < last { GUARD_OR_NEXT } else { next }, depth)
        });
        return Ok(Guard::Or(parts.collect::<Result<_>>()?));
    }
    parse_and(source, text, next, depth)
}

fn parse_and(source: &GuardSource, text: &str, next: &str, depth: usize) -> Result<Guard> {
    let parts = guard_parts(source, text, "&&")?;
    if parts.len() > 1 {
        let last = parts.len() - 1;
        let parts = parts.into_iter().enumerate().map(|(at, part)| {
            parse_unary(source, part, if at < last { GUARD_AND_NEXT } else { next }, depth)
        });
        return Ok(Guard::And(parts.collect::<Result<_>>()?));
    }
    parse_unary(source, text, next, depth)
}

fn parse_unary(source: &GuardSource, text: &str, next: &str, depth: usize) -> Result<Guard> {
    let trimmed = text.trim();
    let opens_level = trimmed.starts_with('!') || trimmed.starts_with('(');
    if opens_level && depth >= NESTING_LIMIT {
        return Err((source.error_at)(trimmed, NESTING_MESSAGE));
    }
    if let Some(rest) = trimmed.strip_prefix('!') {
        return Ok(Guard::Not(Box::new(parse_unary(source, rest, next, depth + 1)?)));
    }
    if trimmed.starts_with('(') && matching_close(trimmed, 0) == Some(trimmed.len() - 1) {
        return parse_or(source, &trimmed[1..trimmed.len() - 1], GUARD_GROUP_END, depth + 1);
    }
    if trimmed.is_empty() {
        return Err((source.error_at)(text, &format!("expected a condition (found {next})")));
    }
    Ok(Guard::Atom((source.locate)(trimmed)))
}

pub fn conjuncts(guard: &Guard) -> Vec<&Guard> {
    match guard {
        Guard::And(parts) => parts.iter().collect(),
        other => vec![other],
    }
}
