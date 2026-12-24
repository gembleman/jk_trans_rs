use crate::cond_ast::CellLayer;
use crate::cond_grammar::alts;
use crate::cond_profile::{CHAIN, Profile};
use crate::grammar_base::{Located, Parsed, expect, expect_char, is_name_char, rest};
use super::chain_stmt_hir::Word;
use super::chain_hir::{
    CallArg, ChainCond, ColumnSpan, CompareOp, CompareRhs, Comparison, CondAtom, IndexTerm, Operand,
    Operands, PredicateCall, Quantifier, Subject, Term, TokenTest,
};
use jk_trans_rules_ir::value_text::outside_quotes;
use std::ops::Range;
use winnow::ascii::{digit1, multispace0, multispace1};
use winnow::combinator::{
    alt, cut_err, delimited, eof, fail, opt, peek, preceded, repeat, separated, terminated,
};
use winnow::error::{ContextError, ErrMode, StrContext};
use winnow::prelude::*;
use winnow::stream::{LocatingSlice, Stateful, Stream};
use winnow::token::{one_of, take_while};

type Spanned<T> = (T, Range<usize>);

macro_rules! nesting_limit {
    () => {
        64
    };
}

pub(crate) const NESTING_LIMIT: usize = nesting_limit!();
pub(crate) const NESTING_MESSAGE: &str = concat!("nesting is too deep (max", nesting_limit!(), ")");

#[derive(Debug)]
pub(crate) struct Nesting {
    pub(crate) depth: usize,
    pub(crate) profile: Profile,
    pub(crate) layer: CellLayer,
    pub(crate) first_gap: Option<usize>,
}

impl Default for Nesting {
    fn default() -> Self {
        Nesting { depth: 0, profile: CHAIN, layer: CellLayer::Off, first_gap: None }
    }
}

pub(crate) type Input<'a> = Located<'a, Nesting>;

pub(super) fn start_input(text: &str) -> Input<'_> {
    start_input_with(text, CHAIN)
}

pub(crate) fn start_input_with(text: &str, profile: Profile) -> Input<'_> {
    Stateful {
        input: LocatingSlice::new(text),
        state: Nesting { depth: 0, profile, layer: CellLayer::Off, first_gap: None },
    }
}

pub(crate) fn nested<'a, O>(
    mut opener: impl Parser<Input<'a>, (), ErrMode<ContextError>>,
    mut inner: impl Parser<Input<'a>, O, ErrMode<ContextError>>,
) -> impl Parser<Input<'a>, O, ErrMode<ContextError>> {
    move |i: &mut Input<'a>| {
        let start = i.checkpoint();
        opener.parse_next(i)?;
        if i.state.depth >= NESTING_LIMIT {
            i.reset(&start);
            return cut_err(fail.context(StrContext::Label(NESTING_MESSAGE))).parse_next(i);
        }
        i.state.depth += 1;
        let parsed = inner.parse_next(i);
        i.state.depth -= 1;
        parsed
    }
}

const NON_ARGUMENT_WORDS: [&str; 2] = ["=>", "{"];

pub(crate) fn column_span(range: Range<usize>) -> ColumnSpan {
    ColumnSpan {
        column: range.start,
        len: range.end - range.start,
    }
}

fn path<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    take_while(1.., |c: char| is_name_char(c) || c == '.')
        .context(expect("name"))
        .parse_next(i)
}

fn number(i: &mut Input<'_>) -> Parsed<Term> {
    digit1.map(|digits: &str| Term::Num(digits.to_string())).parse_next(i)
}

fn term(i: &mut Input<'_>) -> Parsed<Term> {
    alt((
        preceded(peek(one_of('0'..='9')), cut_err(number)),
        path.map(|name| Term::Path(name.to_string())),
    ))
    .parse_next(i)
}

fn sign(i: &mut Input<'_>) -> Parsed<bool> {
    one_of(['+', '-']).map(|c| c == '-').parse_next(i)
}

fn index(i: &mut Input<'_>) -> Parsed<Vec<IndexTerm>> {
    delimited(
        '[',
        cut_err((term, repeat(0.., (sign, cut_err(term))))).map(
            |(head, tail): (Term, Vec<(bool, Term)>)| {
                let head = IndexTerm {
                    negated: false,
                    term: head,
                };
                let tail = tail
                    .into_iter()
                    .map(|(negated, term)| IndexTerm { negated, term });
                std::iter::once(head).chain(tail).collect()
            },
        ),
        cut_err(']'.context(expect_char(']'))),
    )
    .parse_next(i)
}

fn subject(i: &mut Input<'_>) -> Parsed<Subject> {
    (path, opt(index))
        .map(|(path, index)| Subject {
            path: path.to_string(),
            index,
        })
        .parse_next(i)
}

fn compare_op(i: &mut Input<'_>) -> Parsed<CompareOp> {
    alt((
        "==".value(CompareOp::Eq),
        "!=".value(CompareOp::Ne),
        ">=".value(CompareOp::Ge),
        "<=".value(CompareOp::Le),
        ">".value(CompareOp::Gt),
        "<".value(CompareOp::Lt),
    ))
    .parse_next(i)
}

const CALL_ARG_STOPS: &str = "()&!";
const COMPARE_TOKEN_STOPS: &str = "()";

fn token_before<'a>(i: &mut Input<'a>, stops: &str) -> &'a str {
    let text = rest(i);
    let len = outside_quotes(text)
        .find(|&(_, c)| c.is_whitespace() || stops.contains(c))
        .map_or(text.len(), |(at, _)| at);
    i.next_slice(len)
}

fn call_arg<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    (|i: &mut Input<'a>| Ok(token_before(i, CALL_ARG_STOPS)))
        .verify(|word: &&str| {
            !word.is_empty() && !word.starts_with("||") && !NON_ARGUMENT_WORDS.contains(word)
        })
        .parse_next(i)
}

fn operand(negated: bool, (subject, range): Spanned<Subject>) -> Operand {
    Operand {
        negated,
        subject,
        span: column_span(range),
    }
}

fn operands(i: &mut Input<'_>) -> Parsed<Operands> {
    (
        subject.with_span(),
        repeat(
            0..,
            (delimited(multispace1, sign, multispace1), subject.with_span()),
        ),
    )
        .map(
            |(head, tail): (_, Vec<(bool, Spanned<Subject>)>)| {
                let tail = tail
                    .into_iter()
                    .map(|(negated, subject)| operand(negated, subject));
                Operands(std::iter::once(operand(false, head)).chain(tail).collect())
            },
        )
        .parse_next(i)
}

fn quantifier(i: &mut Input<'_>) -> Parsed<Quantifier> {
    alt((
        terminated("all", multispace1).value(Quantifier::All),
        terminated("any", multispace1).value(Quantifier::Any),
    ))
    .parse_next(i)
}

fn token_test(i: &mut Input<'_>) -> Parsed<TokenTest> {
    (
        opt(quantifier),
        subject,
        multispace0,
        ':',
        multispace0,
        cut_err(alts.context(expect("token test after `:`"))),
    )
        .with_span()
        .map(|((quantifier, subject, _, _, _, alts), span)| TokenTest {
            span: column_span(span),
            quantifier,
            subject,
            alts,
        })
        .parse_next(i)
}

fn compare_token<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    Ok(token_before(i, COMPARE_TOKEN_STOPS))
}

fn compare_word(i: &mut Input<'_>) -> Parsed<Word> {
    compare_token
        .verify(|word: &&str| !word.is_empty() && !NON_ARGUMENT_WORDS.contains(word))
        .with_span()
        .map(|(text, range): Spanned<&str>| Word {
            text: text.to_string(),
            span: column_span(range),
        })
        .parse_next(i)
}

fn compare_rhs(i: &mut Input<'_>) -> Parsed<CompareRhs> {
    alt((
        terminated(
            operands,
            peek(alt((multispace1.void(), eof.void(), ')'.void()))),
        )
        .map(CompareRhs::Operands),
        compare_word.map(CompareRhs::Word),
    ))
    .parse_next(i)
}

fn comparison(i: &mut Input<'_>) -> Parsed<Comparison> {
    (
        operands,
        delimited(multispace0, compare_op.with_span(), multispace0),
        cut_err(compare_rhs.context(expect("comparison value"))),
    )
        .with_span()
        .map(|((lhs, (op, op_range), rhs), span)| Comparison {
            span: column_span(span),
            lhs,
            op,
            op_span: column_span(op_range),
            rhs,
        })
        .parse_next(i)
}

fn predicate_call(i: &mut Input<'_>) -> Parsed<PredicateCall> {
    (path, repeat(0.., preceded(multispace1, call_arg.with_span())))
        .with_span()
        .map(
            |((name, args), span): Spanned<(&str, Vec<Spanned<&str>>)>| PredicateCall {
                span: column_span(span),
                name: name.to_string(),
                args: args.into_iter().map(|(text, range)| call_argument(text, range)).collect(),
            },
        )
        .parse_next(i)
}

fn call_argument(text: &str, range: Range<usize>) -> CallArg {
    let span = column_span(range);
    match indexed_subject(text) {
        Some(subject) => CallArg::Subject { subject, span },
        None => CallArg::Word(Word { text: text.to_string(), span }),
    }
}

fn indexed_subject(text: &str) -> Option<Subject> {
    terminated(subject, eof)
        .parse_next(&mut start_input(text))
        .ok()
        .filter(|subject| subject.index.is_some())
}

fn atom(i: &mut Input<'_>) -> Parsed<CondAtom> {
    alt((
        token_test.map(CondAtom::Token),
        comparison.map(CondAtom::Compare),
        predicate_call.map(CondAtom::Call),
    ))
    .parse_next(i)
}

fn unary(i: &mut Input<'_>) -> Parsed<ChainCond> {
    alt((
        nested(('!', multispace0).void(), unary).map(|inner| ChainCond::Not(Box::new(inner))),
        nested(
            ('(', multispace0).void(),
            terminated(
                chain_cond,
                cut_err((multispace0, ')').context(expect_char(')'))),
            ),
        )
        .map(|inner| ChainCond::Group(Box::new(inner))),
        atom.map(ChainCond::Atom),
    ))
    .parse_next(i)
}

fn conjunction(i: &mut Input<'_>) -> Parsed<ChainCond> {
    separated(1.., unary, (multispace0, "&&", multispace1))
        .map(|mut parts: Vec<ChainCond>| match parts.len() {
            1 => parts.remove(0),
            _ => ChainCond::And(parts),
        })
        .parse_next(i)
}

pub(super) fn chain_cond(i: &mut Input<'_>) -> Parsed<ChainCond> {
    separated(1.., conjunction, (multispace0, "||", multispace1))
        .map(|mut parts: Vec<ChainCond>| match parts.len() {
            1 => parts.remove(0),
            _ => ChainCond::Or(parts),
        })
        .parse_next(i)
}
