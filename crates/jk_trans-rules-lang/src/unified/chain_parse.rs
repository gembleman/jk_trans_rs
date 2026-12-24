use crate::grammar_base::{Parsed, culprit_of, expect, expect_char, is_name_char, rest};
use super::chain_call::{RawArg, RawCall, RawValue, apply_from_raw, done_from_raw};
use super::chain_cond_parse::{Input, chain_cond, column_span, start_input};
use super::chain_hir::{
    ArmForm, BindStmt, CaseStmt, ChainCond, ChainPattern, ChainSpan, ChainStmt, InlineArm,
    PatternItem, SliceScope, StageStmt, WhenStmt,
};
use super::chain_stmt_hir::{LetStmt, OpsStmt, OutcomeKind, OutcomeStmt, Word};
use super::chain_stmt_parse::{LET_WORD, OPS_WORD, let_line, ops_line, outcome_kind, outcome_line};
use super::error::{Result, Span, UnifiedError};
use super::lexer::first_word;
use jk_trans_rules_ir::value_text::outside_quotes;
use std::ops::Range;
use winnow::ascii::{multispace0, multispace1};
use winnow::combinator::{
    alt, cut_err, delimited, eof, opt, peek, preceded, repeat, separated, terminated,
};
use winnow::error::{ContextError, ErrMode, StrContext};
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::{one_of, take_while};

const CLOSE_WORD: &str = "}";
const ELSE_WORDS: [&str; 3] = ["}", "else", "{"];
const BIND_WORD: &str = "bind";
const WHEN_WORD: &str = "when";
const IF_WORD: &str = "if";
const CASE_WORD: &str = "case";
const STAGE_WORD: &str = "stage";
const DONE_CALL: &str = "done(";
const APPLY_CALL: &str = "apply(";
const REST_PATTERN_MARK: &str = "..";
const LINE_ENDED: &str = "end of line";
const UNEXPECTED_INPUT: &str = "unexpected text";
const EXPECTED_PREFIX: &str = "expected";
const BLOCK_END_EXPECTED: &str = "`{` at the end of the line";
const STAGE_RESULT_EXPECTED: &str = "one-line done(…)·apply(…) form or a stage result (reject·try function etc.)";

pub(super) enum Surface {
    Stmt(ChainStmt),
    OpenIf {
        span: ChainSpan,
        cond: ChainCond,
    },
    OpenCase {
        span: ChainSpan,
        scope: SliceScope,
    },
    OpenStage {
        span: ChainSpan,
        name: Word,
        scope: Option<SliceScope>,
    },
    OpenShared {
        span: ChainSpan,
    },
    Else(ChainSpan),
    Close(ChainSpan),
}

struct Guard {
    span: Range<usize>,
    cond: ChainCond,
}

enum ResultParts {
    Done(RawCall),
    Apply(RawCall),
    Outcome(OutcomeKind),
}

struct InlineResult {
    span: Range<usize>,
    parts: ResultParts,
}

struct InlineTail {
    guard: Option<Guard>,
    result: InlineResult,
}

enum ArmTail {
    Block,
    Inline(Box<InlineTail>),
}

fn describe_error(
    line: usize,
    text: &str,
    error: &winnow::error::ParseError<Input<'_>, ContextError>,
) -> UnifiedError {
    if let Some(culprit) = culprit_of(error.inner()) {
        let span = Span { line, column: culprit.span.start, len: culprit.span.len().max(1) };
        return UnifiedError::at(span, culprit.message);
    }
    let at = error.offset();
    let mut labels = Vec::new();
    let mut expected = Vec::new();
    for context in error.inner().context() {
        match context {
            StrContext::Label(label) => labels.push(label.to_string()),
            StrContext::Expected(what) => expected.push(what.to_string()),
            _ => {}
        }
    }
    let rest: String = text[at..].chars().take(16).collect();
    let mut message = match (labels.is_empty(), rest.is_empty()) {
        (false, _) => labels.join("; "),
        (true, true) => LINE_ENDED.to_string(),
        (true, false) => format!("{UNEXPECTED_INPUT} `{rest}`"),
    };
    if !expected.is_empty() {
        message = format!("{message}, {EXPECTED_PREFIX}: {}", expected.join(" or"));
    }
    let len = text[at..].split_whitespace().next().map_or(1, str::len);
    UnifiedError::at(Span { line, column: at, len }, message)
}

pub(super) fn parse_all<'a, T>(
    line: usize,
    text: &'a str,
    parser: impl Parser<Input<'a>, T, ErrMode<ContextError>>,
) -> Result<T> {
    terminated(parser, (multispace0, eof))
        .parse(start_input(text))
        .map_err(|error| describe_error(line, text, &error))
}

fn pattern_item(i: &mut Input<'_>) -> Parsed<PatternItem> {
    take_while(1.., |c: char| !c.is_whitespace() && c != ']')
        .with_span()
        .map(|(word, span): (&str, Range<usize>)| {
            let span = column_span(span);
            match word.strip_suffix(REST_PATTERN_MARK) {
                Some(name) => PatternItem {
                    name: name.to_string(),
                    rest: true,
                    span,
                },
                None => PatternItem {
                    name: word.to_string(),
                    rest: false,
                    span,
                },
            }
        })
        .parse_next(i)
}

fn pattern(i: &mut Input<'_>) -> Parsed<ChainPattern> {
    delimited(
        ('[', multispace0),
        separated(0.., pattern_item, multispace1),
        (multispace0, cut_err(']'.context(expect_char(']')))),
    )
    .with_span()
    .map(
        |(items, span): (Vec<PatternItem>, Range<usize>)| ChainPattern {
            span: column_span(span),
            items,
        },
    )
    .parse_next(i)
}

fn word<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    take_while(1.., |c: char| !c.is_whitespace()).parse_next(i)
}

fn word_spanned(i: &mut Input<'_>) -> Parsed<Word> {
    word.with_span().map(trimmed_word).parse_next(i)
}

fn slice_scope(i: &mut Input<'_>) -> Parsed<SliceScope> {
    (word_spanned, multispace1, pattern)
        .map(|(slice, _, pattern)| SliceScope { slice, pattern })
        .parse_next(i)
}

fn balanced_len(text: &str) -> usize {
    let mut depth = 0usize;
    for (at, c) in outside_quotes(text) {
        match c {
            '(' | '[' | '{' => depth += 1,
            ',' if depth == 0 => return at,
            ')' if depth == 0 => return at,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    text.len()
}

fn balanced_text<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    Ok(i.next_slice(balanced_len(rest(i))))
}

fn trimmed_word((text, span): (&str, Range<usize>)) -> Word {
    let leading = text.len() - text.trim_start().len();
    let trimmed = text.trim();
    Word {
        text: trimmed.to_string(),
        span: column_span(span.start + leading..span.start + leading + trimmed.len()),
    }
}

fn tuple_value(i: &mut Input<'_>) -> Parsed<Vec<Word>> {
    delimited(
        ('(', multispace0),
        separated(0.., balanced_text.with_span().map(trimmed_word), ','),
        cut_err((multispace0, ')').context(expect_char(')'))),
    )
    .parse_next(i)
}

fn arg_value(i: &mut Input<'_>) -> Parsed<RawValue> {
    alt((
        terminated(tuple_value, peek((multispace0, one_of([',', ')'])))).map(RawValue::Tuple),
        balanced_text
            .with_span()
            .map(|parts| RawValue::Word(trimmed_word(parts))),
    ))
    .parse_next(i)
}

fn keyed_arg(i: &mut Input<'_>) -> Parsed<RawArg> {
    (
        multispace0,
        take_while(1.., is_name_char)
            .with_span()
            .map(|(key, span): (&str, Range<usize>)| trimmed_word((key, span))),
        multispace0,
        '=',
        arg_value,
    )
        .map(|(_, key, _, _, value)| RawArg { key, value })
        .parse_next(i)
}

fn raw_call(i: &mut Input<'_>) -> Parsed<RawCall> {
    (
        balanced_text.with_span().map(trimmed_word),
        repeat(0.., preceded(',', keyed_arg)),
        cut_err(')'.context(expect_char(')'))),
    )
        .map(|(first, args, _)| RawCall { first, args })
        .parse_next(i)
}

fn done_parser(i: &mut Input<'_>) -> Parsed<RawCall> {
    preceded(DONE_CALL, raw_call).parse_next(i)
}

fn apply_parser(i: &mut Input<'_>) -> Parsed<RawCall> {
    preceded(APPLY_CALL, raw_call).parse_next(i)
}

fn bind_line(i: &mut Input<'_>) -> Parsed<ChainPattern> {
    preceded((multispace0, BIND_WORD, multispace1), cut_err(pattern)).parse_next(i)
}

fn when_line(i: &mut Input<'_>) -> Parsed<ChainCond> {
    preceded((multispace0, WHEN_WORD, multispace1), cut_err(chain_cond)).parse_next(i)
}

fn if_line(i: &mut Input<'_>) -> Parsed<ChainCond> {
    preceded(
        (multispace0, IF_WORD, multispace1),
        cut_err(terminated(
            chain_cond,
            (multispace1, '{').context(expect(BLOCK_END_EXPECTED)),
        )),
    )
    .parse_next(i)
}

fn guard(i: &mut Input<'_>) -> Parsed<Guard> {
    preceded(
        multispace1,
        preceded((WHEN_WORD, multispace1), cut_err(chain_cond)).with_span(),
    )
    .map(|(cond, span)| Guard { span, cond })
    .parse_next(i)
}

fn outcome_result(i: &mut Input<'_>) -> Parsed<OutcomeKind> {
    outcome_kind
        .context(expect(STAGE_RESULT_EXPECTED))
        .parse_next(i)
}

fn inline_result(i: &mut Input<'_>) -> Parsed<InlineResult> {
    alt((
        done_parser.map(ResultParts::Done),
        apply_parser.map(ResultParts::Apply),
        outcome_result.map(ResultParts::Outcome),
    ))
    .with_span()
    .map(|(parts, span)| InlineResult { span, parts })
    .parse_next(i)
}

fn arm_tail(i: &mut Input<'_>) -> Parsed<ArmTail> {
    alt((
        (multispace1, '{').map(|_| ArmTail::Block),
        (
            opt(guard),
            multispace1,
            "=>",
            multispace1,
            cut_err(inline_result),
        )
            .map(|(guard, _, _, _, result)| {
                ArmTail::Inline(Box::new(InlineTail { guard, result }))
            }),
    ))
    .parse_next(i)
}

fn chain_span(line: usize, range: &Range<usize>) -> ChainSpan {
    ChainSpan {
        line,
        column: range.start,
        len: range.end - range.start,
    }
}

fn inline_arm(line: usize, InlineTail { guard, result }: InlineTail) -> Result<InlineArm> {
    let span = chain_span(line, &result.span);
    let stmt = match result.parts {
        ResultParts::Done(raw) => ChainStmt::Done(done_from_raw(span, raw)?),
        ResultParts::Apply(raw) => ChainStmt::Apply(apply_from_raw(span, raw)?),
        ResultParts::Outcome(kind) => ChainStmt::Outcome(OutcomeStmt { span, kind }),
    };
    let guard = guard.map(|guard| WhenStmt {
        span: chain_span(line, &guard.span),
        cond: guard.cond,
    });
    Ok(InlineArm {
        guard,
        result: Box::new(stmt),
    })
}

fn case_line(i: &mut Input<'_>) -> Parsed<(SliceScope, ArmTail)> {
    preceded(
        (multispace0, CASE_WORD, multispace1),
        cut_err((slice_scope, arm_tail)),
    )
    .parse_next(i)
}

fn shared_stage_line(i: &mut Input<'_>) -> Parsed<()> {
    (multispace0, STAGE_WORD, multispace1, '{')
        .void()
        .parse_next(i)
}

fn stage_line(i: &mut Input<'_>) -> Parsed<(Word, Option<SliceScope>, ArmTail)> {
    preceded(
        (multispace0, STAGE_WORD, multispace1),
        cut_err((
            word_spanned,
            opt(preceded(multispace1, slice_scope)),
            arm_tail,
        )),
    )
    .parse_next(i)
}

fn line_span(line: usize, raw: &str) -> ChainSpan {
    let trimmed = raw.trim();
    ChainSpan {
        line,
        column: raw.len() - raw.trim_start().len(),
        len: trimmed.len(),
    }
}

fn bad_close(span: ChainSpan) -> UnifiedError {
    UnifiedError::at(span, "only `else {` may follow `}` (write `}` alone on its line)")
}

fn surface_of(span: ChainSpan, raw: &str) -> Result<Surface> {
    let line = span.line;
    let text = raw.trim_end();
    let trimmed = raw.trim();
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if words.first() == Some(&CLOSE_WORD) {
        return match words.as_slice() {
            [CLOSE_WORD] => Ok(Surface::Close(span)),
            words if *words == ELSE_WORDS => Ok(Surface::Else(span)),
            _ => Err(bad_close(span)),
        };
    }
    if trimmed.starts_with(DONE_CALL) {
        let raw = parse_all(line, text, preceded(multispace0, done_parser))?;
        return Ok(Surface::Stmt(ChainStmt::Done(done_from_raw(span, raw)?)));
    }
    if trimmed.starts_with(APPLY_CALL) {
        let raw = parse_all(line, text, preceded(multispace0, apply_parser))?;
        return Ok(Surface::Stmt(ChainStmt::Apply(apply_from_raw(span, raw)?)));
    }
    match first_word(trimmed) {
        BIND_WORD => {
            let pattern = parse_all(line, text, bind_line)?;
            Ok(Surface::Stmt(ChainStmt::Bind(BindStmt { span, pattern })))
        }
        WHEN_WORD => {
            let cond = parse_all(line, text, when_line)?;
            Ok(Surface::Stmt(ChainStmt::When(WhenStmt { span, cond })))
        }
        IF_WORD => Ok(Surface::OpenIf {
            span,
            cond: parse_all(line, text, if_line)?,
        }),
        CASE_WORD => case_surface(span, text),
        STAGE_WORD if parse_all(line, text, shared_stage_line).is_ok() => {
            Ok(Surface::OpenShared { span })
        }
        STAGE_WORD => stage_surface(span, text),
        LET_WORD => {
            let (name, value) = parse_all(line, text, let_line)?;
            Ok(Surface::Stmt(ChainStmt::Let(LetStmt { span, name, value })))
        }
        OPS_WORD => {
            let parts = parse_all(line, text, ops_line)?;
            Ok(Surface::Stmt(ChainStmt::Ops(OpsStmt {
                span,
                outcome: parts.outcome,
                lhs: parts.lhs,
                lhs_span: parts.lhs_span,
                rhs: parts.rhs,
                rhs_span: parts.rhs_span,
            })))
        }
        _ => {
            let kind = parse_all(line, text, outcome_line)?;
            Ok(Surface::Stmt(ChainStmt::Outcome(OutcomeStmt {
                span,
                kind,
            })))
        }
    }
}

fn case_surface(span: ChainSpan, text: &str) -> Result<Surface> {
    let (scope, tail) = parse_all(span.line, text, case_line)?;
    match tail {
        ArmTail::Block => Ok(Surface::OpenCase { span, scope }),
        ArmTail::Inline(inline) => {
            let form = ArmForm::Inline(inline_arm(span.line, *inline)?);
            Ok(Surface::Stmt(ChainStmt::Case(CaseStmt {
                span,
                scope,
                form,
            })))
        }
    }
}

fn stage_surface(span: ChainSpan, text: &str) -> Result<Surface> {
    let (name, scope, tail) = parse_all(span.line, text, stage_line)?;
    match tail {
        ArmTail::Block => Ok(Surface::OpenStage { span, name, scope }),
        ArmTail::Inline(inline) => {
            let form = ArmForm::Inline(inline_arm(span.line, *inline)?);
            Ok(Surface::Stmt(ChainStmt::Stage(StageStmt {
                span,
                name,
                scope,
                form,
            })))
        }
    }
}

pub(super) fn parse_surface(line: usize, raw: &str) -> Result<Option<Surface>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') {
        return Ok(None);
    }
    surface_of(line_span(line, raw), raw).map(Some)
}
