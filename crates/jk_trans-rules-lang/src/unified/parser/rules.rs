use super::pieces::{TopMask, before_last, before_top, gap, space, spaced_name, token, word};
use super::{CHAIN_BLOCK_WORD, JOIN_WORD, RawItem, Reader, block_head};
use crate::census;
use jk_trans_rules_ir::census_switch;
use crate::grammar_base::Parsed;
use crate::repeated_values::repeated_message;
use crate::unified::error::{Result, Span};
use crate::unified::hir::*;
use crate::unified::lexer::{comma_parts, split_top, word_list};
use crate::unified::pattern::{GuardSource, parse_guard, parse_pattern};
use winnow::combinator::{alt, delimited, eof, not, opt, peek, preceded, repeat, terminated};
use winnow::prelude::*;
use winnow::token::{rest, take_till};

const RULE_KEYWORDS: [&str; 4] = ["match", "ops", "where", "require"];
const REWRITE_KEYWORDS: [&str; 2] = ["anchor", "text"];
const ARROW: &str = "=>";
const GUARDS_CONTEXT_KEYWORD: &str = "on";
const GUARD_WHEN_WORD: &str = "when";
const GUARD_JOIN_WORD: &str = "and";
const BEST_OPEN: &str = "best(";
const ARGS_OPEN: char = '(';
const ARGS_CLOSE: char = ')';
const BEST_NO_KEY_MESSAGE: &str = "`best(…)` has no key (longest(cell)|order|host(cell)|section(name…))";
const GUARDS_HEAD_MESSAGE: &str = "a guards head must have the form `guards name on context {`";
const RULE_EQUALS_MESSAGE: &str = "the `rule` head has no `=` (write it as `rule name [join] = …`)";

struct RuleHead<'a> {
    name: &'a str,
    join: Option<&'a str>,
    equals: Option<&'a str>,
    body: &'a str,
}

fn join_mark<'a>(i: &mut &'a str) -> Parsed<&'a str> {
    terminated(JOIN_WORD, peek(alt((space.void(), "=".void(), eof.void())))).parse_next(i)
}

fn rule_head<'a>(rewrite: bool) -> impl FnMut(&mut &'a str) -> Parsed<RuleHead<'a>> {
    move |i| {
        let name = preceded((gap, CHAIN_BLOCK_WORD, gap), terminated(word, gap)).parse_next(i)?;
        let join = match rewrite {
            true => opt(terminated(join_mark, gap)).parse_next(i)?,
            false => None,
        };
        let equals = opt(terminated(preceded(not(ARROW), "="), gap)).parse_next(i)?;
        let body = rest.parse_next(i)?;
        Ok(RuleHead { name, join, equals, body })
    }
}

fn rule_body<'a>(top: &TopMask<'a>) -> impl FnMut(&mut &'a str) -> Parsed<(&'a str, Option<&'a str>)> {
    move |i| alt((
        (terminated(before_top(top, ARROW), ARROW), rest.map(Some)),
        rest.map(|pre| (pre, None)),
    ))
    .parse_next(i)
}

fn rule_keyword(pre: &str, mask: &[bool], rewrite: bool, word: &str) -> Option<&'static str> {
    let at = word.as_ptr() as usize - pre.as_ptr() as usize;
    let extra: &[&'static str] = if rewrite { &REWRITE_KEYWORDS } else { &[] };
    let keyword = RULE_KEYWORDS.iter().chain(extra).copied().find(|&keyword| keyword == word)?;
    mask[at..at + word.len()].iter().all(|&top| top).then_some(keyword)
}

struct MarkedClause<'a> {
    keyword_at: &'a str,
    keyword: &'static str,
    text: &'a str,
}

struct RuleClauses<'a> {
    lead: &'a str,
    marked: Vec<MarkedClause<'a>>,
}

fn segment<'a>(
    mark: impl Fn(&str) -> Option<&'static str> + Copy,
) -> impl FnMut(&mut &'a str) -> Parsed<&'a str> {
    move |i| {
        repeat(0.., token.verify(|found: &&str| mark(found).is_none()))
            .map(|()| ())
            .take()
            .map(str::trim)
            .parse_next(i)
    }
}

fn rule_clauses<'a>(
    mark: impl Fn(&str) -> Option<&'static str> + Copy,
) -> impl FnMut(&mut &'a str) -> Parsed<RuleClauses<'a>> {
    move |i| {
        let keyword = token.verify_map(|found: &'a str| mark(found).map(|keyword| (found, keyword)));
        let clause = (keyword, segment(mark))
            .map(|((keyword_at, keyword), text)| MarkedClause { keyword_at, keyword, text });
        terminated((segment(mark), repeat(0.., clause)), gap)
            .map(|(lead, marked)| RuleClauses { lead, marked })
            .parse_next(i)
    }
}

struct RuleParts<'a> {
    pattern: Option<&'a str>,
    attrs: Vec<(&'static str, &'a str)>,
    guard: Option<&'a str>,
    require: Option<&'a str>,
}

fn split_rule_parts<'a>(
    item: &RawItem,
    pre: &'a str,
    mask: &[bool],
    rewrite: bool,
) -> Result<RuleParts<'a>> {
    let mark = |found: &str| rule_keyword(pre, mask, rewrite, found);
    let Ok(clauses) = rule_clauses(&mark).parse(pre) else {
        return item.fail(pre, "could not read the `rule` body");
    };
    let mut parts = RuleParts { pattern: None, attrs: Vec::new(), guard: None, require: None };
    if !clauses.lead.is_empty() {
        parts.pattern = Some(clauses.lead);
    }
    for MarkedClause { keyword_at, keyword, text } in clauses.marked {
        let slot = match keyword {
            "match" => &mut parts.pattern,
            "where" => &mut parts.guard,
            "require" => &mut parts.require,
            other => {
                parts.attrs.push((other, text));
                continue;
            }
        };
        if slot.is_some() {
            return item.fail(keyword_at, format!("`{keyword}` appears twice"));
        }
        *slot = Some(text);
    }
    Ok(parts)
}

fn split_clauses(item: &RawItem, text: &str, rewrite: bool) -> Result<Vec<Clause>> {
    let pieces = item.balanced(text, split_top(text, &['\n', ';']))?;
    let clauses = pieces
        .into_iter()
        .inspect(|piece| count_semicolon_end(text, piece, rewrite))
        .map(str::trim)
        .filter(|clause| !clause.is_empty())
        .map(|clause| item.clause(clause))
        .collect();
    Ok(clauses)
}

fn count_semicolon_end(text: &str, piece: &str, rewrite: bool) {
    if rewrite && census_switch::enabled() && !piece.trim().is_empty() {
        let end = piece.as_ptr() as usize - text.as_ptr() as usize + piece.len();
        if text.as_bytes().get(end) == Some(&b';') {
            census::act(census::ACT_ORIGIN, "clause_semicolon_end");
        }
    }
}

pub(super) fn parse_rule(item: &RawItem, rewrite: bool) -> Result<RuleDecl> {
    let Ok(RuleHead { name, join, equals, body }) = rule_head(rewrite).parse(&item.head) else {
        return item.fail(item.head_word(), "could not read the `rule` head");
    };
    if name.is_empty() {
        return item.fail(item.head_word(), "`rule` has no name");
    }
    if equals.is_none() && !body.starts_with(ARROW) {
        return item.fail(name, RULE_EQUALS_MESSAGE);
    }
    let top = item.top_mask(body)?;
    let Ok((pre, actions)) = rule_body(&top).parse(body) else {
        return item.fail(body, "could not read the `rule` body");
    };
    let parts = split_rule_parts(item, pre, &top.mask[..pre.len()], rewrite)?;
    let pattern = match parts.pattern {
        Some(text) => parse_pattern(text, &item.site(text))?,
        None => Vec::new(),
    };
    let mut attrs: Vec<Attr> = Vec::new();
    if let Some(word) = join {
        attrs.push(Attr { key: JOIN_WORD.to_string(), value: item.clause(&word[..0]) });
    }
    attrs.extend(parts.attrs.iter().map(|(key, value)| Attr {
        key: key.to_string(),
        value: item.clause(value),
    }));
    let locate = |part: &str| item.clause(part);
    let place = |part: &str, message: &str| item.error_at(part, message);
    let source = GuardSource { locate: &locate, error_at: &place };
    Ok(RuleDecl {
        head: item.head_span(),
        line: item.line,
        at: item.span_of(name),
        name: name.to_string(),
        attrs,
        pattern,
        guard: parts.guard.map(|text| parse_guard(&source, text)).transpose()?,
        require: parts.require.map(|text| parse_guard(&source, text)).transpose()?,
        actions: actions.map(|text| split_clauses(item, text, rewrite)).transpose()?.unwrap_or_default(),
    })
}

#[derive(Clone, Copy)]
enum PolicyHead<'a> {
    First,
    Unique,
    Best(&'a str),
}

fn policy_head<'a>(i: &mut &'a str) -> Parsed<PolicyHead<'a>> {
    alt((
        ("first", eof).value(PolicyHead::First),
        ("unique", eof).value(PolicyHead::Unique),
        delimited(BEST_OPEN, before_last(ARGS_CLOSE), (ARGS_CLOSE, eof)).map(PolicyHead::Best),
    ))
    .parse_next(i)
}

fn key_call<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    let args = delimited(ARGS_OPEN, before_last(ARGS_CLOSE), (ARGS_CLOSE, eof));
    (take_till(0.., ARGS_OPEN), args.map(str::trim)).parse_next(i)
}

fn parse_key(item: &RawItem, text: &str) -> Result<Key> {
    let text = text.trim();
    let (word, args) = match key_call.parse(text) {
        Ok((word, args)) => (word, Some(args)),
        Err(_) => (text, None),
    };
    match (word, args) {
        ("order", None) => Ok(Key::Order),
        ("longest", Some(slot)) if !slot.is_empty() => Ok(Key::Longest(slot.to_string())),
        ("host", Some(column)) if !column.is_empty() => Ok(Key::Host(column.to_string())),
        ("section", Some(names)) => {
            let names = item.listed(word_list(names))?;
            Ok(Key::Section(names.into_iter().map(str::to_string).collect()))
        }
        _ => item.fail(text, format!("unknown best key `{text}` (longest(cell)|order|host(cell)|section(name…))")),
    }
}

pub(in crate::unified) fn parse_policy(item: &RawItem, text: &str) -> Result<Policy> {
    let text = text.trim();
    let inner = match policy_head.parse(text) {
        Ok(PolicyHead::First) => return Ok(Policy::First),
        Ok(PolicyHead::Unique) => return Ok(Policy::Unique),
        Ok(PolicyHead::Best(inner)) => inner,
        Err(_) => return item.fail(text, format!("unknown select policy `{text}` (first|unique|best(…))")),
    };
    let parts = item.listed(comma_parts(inner))?;
    if parts.is_empty() {
        return item.fail(text, BEST_NO_KEY_MESSAGE);
    }
    let mut keys: Vec<Key> = Vec::new();
    for part in parts {
        let key = parse_key(item, part)?;
        if keys.iter().any(|seen| repeats_key(seen, &key)) {
            return item.fail(part, repeated_message(part));
        }
        keys.push(key);
    }
    Ok(Policy::Best(keys))
}

fn repeats_key(seen: &Key, key: &Key) -> bool {
    matches!((seen, key), (Key::Section(_), Key::Section(_))) || seen == key
}

fn guards_head<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    let name = preceded((gap, "guards"), spaced_name);
    let context = take_till(1.., char::is_whitespace);
    (name, delimited((GUARDS_CONTEXT_KEYWORD, space), context, (gap, eof))).parse_next(i)
}

pub(super) fn parse_guards(item: &RawItem) -> Result<GuardsDecl> {
    let head = guards_head.parse(block_head(item)).ok().filter(|(name, _)| !name.is_empty());
    let Some((name, context)) = head else {
        return item.fail_head(GUARDS_HEAD_MESSAGE);
    };
    let mut rows = Vec::new();
    let mut reader = Reader::new(item.body.clone());
    while !reader.done() {
        rows.push(parse_guard_row(&reader.read()?)?);
    }
    let (head, line, at, context_at) = (item.head_span(), item.line, item.span_of(name), item.span_of(context));
    Ok(GuardsDecl { head, line, at, context_at, name: name.to_string(), context: context.to_string(), rows })
}

fn guard_clause(row: &RawItem, words: &[&str], opener: &str) -> GuardClauseDecl {
    let start = row.span_of(words.first().copied().unwrap_or(opener));
    let text = words.join(" ");
    GuardClauseDecl { span: Span { len: text.len().max(1), ..start }, text }
}

fn words_before<'a>(stop: &'static str) -> impl FnMut(&mut &'a str) -> Parsed<Vec<&'a str>> {
    move |i| repeat(0.., token.verify(|found: &&str| *found != stop)).parse_next(i)
}

fn opened_clause<'a>(
    opener: &'static str,
) -> impl FnMut(&mut &'a str) -> Parsed<OpenedClause<'a>> {
    move |i| {
        let opened = token.verify(|found: &&str| *found == opener);
        (opened, words_before(GUARD_JOIN_WORD)).parse_next(i)
    }
}

type OpenedClause<'a> = (&'a str, Vec<&'a str>);

struct GuardRow<'a> {
    name: Vec<&'a str>,
    clauses: Vec<OpenedClause<'a>>,
}

fn guard_row<'a>(i: &mut &'a str) -> Parsed<GuardRow<'a>> {
    let joined = repeat(0.., opened_clause(GUARD_JOIN_WORD));
    let when = (opened_clause(GUARD_WHEN_WORD), joined)
        .map(|(first, mut clauses): (_, Vec<_>)| {
            clauses.insert(0, first);
            clauses
        });
    terminated((words_before(GUARD_WHEN_WORD), opt(when)), gap)
        .map(|(name, clauses)| GuardRow { name, clauses: clauses.unwrap_or_default() })
        .parse_next(i)
}

fn parse_guard_row(row: &RawItem) -> Result<GuardRowDecl> {
    let Ok(GuardRow { name, clauses }) = guard_row.parse(&row.head) else {
        return row.fail_head("could not read the guards row");
    };
    let clauses = clauses.iter().map(|(opener, words)| guard_clause(row, words, opener)).collect();
    Ok(GuardRowDecl { head: row.head_span(), line: row.line, name: name.join(" "), clauses })
}
