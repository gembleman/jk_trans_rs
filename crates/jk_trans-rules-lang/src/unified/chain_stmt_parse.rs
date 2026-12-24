use super::chain_cond_parse::{Input, chain_cond, column_span, nested};
use crate::grammar_base::{Parsed, expect, expect_char, fail_with, rest};
use super::chain_hir::ColumnSpan;
use super::chain_stmt_hir::{
    HookExpr, LayerExpr, LayerFlag, LayerKind, LetValue, OpsExpr, OpsLhs, OpsOutcome, OpsTerm,
    OpsVar, OutcomeKind, OutcomeWord, SelectExpr, StemExpr, UnaryStemOp, Word,
};
use jk_trans_rules_ir::value_text::{QUOTE, QuoteFault, UNCLOSED_QUOTE_MESSAGE, quoted};
use std::ops::Range;
use winnow::ascii::{multispace0, multispace1};
use winnow::combinator::{
    alt, cut_err, delimited, eof, fail, opt, peek, preceded, repeat, separated, terminated,
};
use winnow::error::{ContextError, ErrMode, StrContext};
use winnow::prelude::*;
use winnow::stream::{Location, Stream};
use winnow::token::take_while;

pub(super) const LET_WORD: &str = "let";
pub(super) const OPS_WORD: &str = "ops";
const COMPOUND_TAIL_WORD: &str = "construction.compound_tail";
const CONCAT_MARK: &str = "++";
const STATEMENT_HEADS: &str = "line head (let ops bind when if case stage done( apply( try fail \
                               nomatch reject pass frame extern)";
const NO_ARGUMENT: &str = "text is left after a line that takes no argument";
const UNKNOWN_OPS_VARIABLE: &str = "unknown variable (only `$stem`·`$polarity`·`$time` exist)";
const UNKNOWN_OPS_WORD: &str = "unknown word (a variable starts with `$` and an operator is followed by `(`)";
const BRANCH_EXPECTED: &str = "stem operation (negate potential past same baked prefix literal \
                               literal_regular call layer layer_regular)";
const WORD_EXPECTED: &str = "word";

fn boundary(i: &mut Input<'_>) -> Parsed<()> {
    peek(alt((multispace1.void(), eof.void()))).parse_next(i)
}

fn keyword<'a>(word: &'static str) -> impl Parser<Input<'a>, &'a str, ErrMode<ContextError>> {
    terminated(word, boundary)
}

fn quoted_segment(i: &mut Input<'_>) -> Parsed<()> {
    peek(QUOTE).parse_next(i)?;
    let start = i.current_token_start();
    let input = rest(i);
    match quoted(input) {
        Ok(read) => {
            i.next_slice(read.len);
            Ok(())
        }
        Err(error) if error.fault == QuoteFault::Unclosed => {
            i.next_slice(input.len());
            cut_err(fail.context(StrContext::Label(UNCLOSED_QUOTE_MESSAGE))).parse_next(i)
        }
        Err(error) => {
            let span = start + error.range.start..start + error.range.end;
            fail_with(i, error.fault.headline(), span)
        }
    }
}

fn plain_run(i: &mut Input<'_>) -> Parsed<()> {
    take_while(1.., |c: char| !c.is_whitespace() && c != '"' && c != '}')
        .void()
        .parse_next(i)
}

fn spanned_word((text, span): (&str, Range<usize>)) -> Word {
    Word {
        text: text.to_string(),
        span: column_span(span),
    }
}

fn arg_word(i: &mut Input<'_>) -> Parsed<Word> {
    repeat(1.., alt((quoted_segment, plain_run)))
        .map(|()| ())
        .take()
        .with_span()
        .map(spanned_word)
        .context(expect(WORD_EXPECTED))
        .parse_next(i)
}

fn arg(i: &mut Input<'_>) -> Parsed<Word> {
    preceded(multispace1, arg_word).parse_next(i)
}

fn binding_name(i: &mut Input<'_>) -> Parsed<Word> {
    take_while(1.., |c: char| !c.is_whitespace())
        .with_span()
        .map(spanned_word)
        .context(expect("name"))
        .parse_next(i)
}

fn unary_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    alt((
        keyword(UnaryStemOp::Negate.word()).value(UnaryStemOp::Negate),
        keyword(UnaryStemOp::Potential.word()).value(UnaryStemOp::Potential),
        keyword(UnaryStemOp::Past.word()).value(UnaryStemOp::Past),
        keyword(UnaryStemOp::Same.word()).value(UnaryStemOp::Same),
    ))
    .flat_map(|op| cut_err(arg).map(move |base| StemExpr::Unary { op, base }))
    .parse_next(i)
}

fn baked_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    preceded(
        keyword("baked"),
        cut_err(preceded(multispace1, keyword("stem")).context(expect("`stem`"))),
    )
    .value(StemExpr::Baked)
    .parse_next(i)
}

fn prefix_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    preceded(keyword("prefix"), cut_err((arg, arg)))
        .map(|(base, text)| StemExpr::Prefix { base, text })
        .parse_next(i)
}

fn literal_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    (
        alt((
            keyword("literal_regular").value(true),
            keyword("literal").value(false),
        )),
        cut_err((arg, arg)),
    )
        .map(|(regular, (text, kind))| StemExpr::Literal {
            regular,
            text,
            kind,
        })
        .parse_next(i)
}

fn call_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    preceded(keyword("call"), cut_err((arg, arg)))
        .map(|(function, base)| StemExpr::Call { function, base })
        .parse_next(i)
}

fn layer_kind(regular: bool, i: &mut Input<'_>) -> Parsed<LayerKind> {
    let mut error = ContextError::new();
    for kind in LayerKind::ALL {
        let shape = kind.shape();
        if !shape.modes.allows(regular) {
            continue;
        }
        let start = i.checkpoint();
        if keyword(shape.word).parse_next(i).is_ok() {
            return Ok(kind);
        }
        i.reset(&start);
        error.push(expect(shape.word));
    }
    Err(ErrMode::Backtrack(error))
}

fn layer_flag(i: &mut Input<'_>) -> Parsed<LayerFlag> {
    alt((
        keyword(LayerFlag::Closed.word()).value(LayerFlag::Closed),
        keyword(LayerFlag::Inherit.word()).value(LayerFlag::Inherit),
        keyword(LayerFlag::LexicalNegated.word()).value(LayerFlag::LexicalNegated),
        keyword(LayerFlag::Asks.word()).value(LayerFlag::Asks),
    ))
    .parse_next(i)
}

fn layer_flags(i: &mut Input<'_>) -> Parsed<Vec<LayerFlag>> {
    repeat(0.., preceded(multispace1, layer_flag)).parse_next(i)
}

fn layer_body(regular: bool, i: &mut Input<'_>) -> Parsed<LayerExpr> {
    let base = arg.parse_next(i)?;
    let kind = preceded(multispace1, |i: &mut Input<'_>| layer_kind(regular, i)).parse_next(i)?;
    let arity = kind.shape().arity;
    let args: Vec<Word> = repeat(arity..=arity, arg).parse_next(i)?;
    let flags = layer_flags.parse_next(i)?;
    Ok(LayerExpr {
        regular,
        base,
        kind,
        args,
        flags,
    })
}

fn layer_stem(i: &mut Input<'_>) -> Parsed<StemExpr> {
    let regular = alt((
        keyword("layer_regular").value(true),
        keyword("layer").value(false),
    ))
    .parse_next(i)?;
    cut_err(|i: &mut Input<'_>| layer_body(regular, i))
        .map(StemExpr::Layer)
        .parse_next(i)
}

fn stem_expr(i: &mut Input<'_>) -> Parsed<StemExpr> {
    alt((
        layer_stem,
        unary_stem,
        baked_stem,
        prefix_stem,
        literal_stem,
        call_stem,
    ))
    .parse_next(i)
}

fn demand_window(i: &mut Input<'_>) -> Parsed<u8> {
    alt((keyword("1").value(1u8), keyword("2").value(2u8))).parse_next(i)
}

fn hook_expr(i: &mut Input<'_>) -> Parsed<HookExpr> {
    alt((
        preceded(
            keyword("demand_base"),
            cut_err(preceded(
                (multispace1, keyword("stem"), multispace1),
                demand_window.context(expect("`1` or `2`")),
            )),
        )
        .map(|window| HookExpr::DemandBase { window }),
        preceded(keyword("modal_span"), cut_err((arg, arg)))
            .map(|(kind, slice)| HookExpr::ModalSpan { kind, slice }),
        preceded(keyword("infl"), cut_err(arg)).map(|name| HookExpr::Infl { name }),
        keyword("te_aux_stem").value(HookExpr::TeAuxStem),
        keyword("te_aux").value(HookExpr::TeAux),
        keyword("indirect_head").value(HookExpr::IndirectHead),
        keyword("progressive").value(HookExpr::Progressive),
    ))
    .parse_next(i)
}

fn compound_tail(i: &mut Input<'_>) -> Parsed<LetValue> {
    terminated(
        keyword(COMPOUND_TAIL_WORD),
        cut_err(peek((multispace0, eof)).context(StrContext::Label(NO_ARGUMENT))),
    )
    .value(LetValue::CompoundTail)
    .parse_next(i)
}

fn branch(i: &mut Input<'_>) -> Parsed<Box<StemExpr>> {
    delimited(
        ('{', multispace0),
        cut_err(stem_expr.map(Box::new).context(expect(BRANCH_EXPECTED))),
        cut_err((multispace0, '}').context(expect_char('}'))),
    )
    .parse_next(i)
}

fn select_body(i: &mut Input<'_>) -> Parsed<SelectExpr> {
    (
        preceded(multispace1, chain_cond),
        preceded(multispace1, branch),
        preceded((multispace0, "else", multispace0), branch),
    )
        .map(|(cond, then, otherwise)| SelectExpr { cond, then, otherwise })
        .parse_next(i)
}

fn select_expr(i: &mut Input<'_>) -> Parsed<SelectExpr> {
    preceded(keyword("if"), cut_err(select_body)).parse_next(i)
}

fn let_value(i: &mut Input<'_>) -> Parsed<LetValue> {
    alt((
        compound_tail,
        hook_expr.map(LetValue::Hook),
        stem_expr.map(LetValue::Stem),
        select_expr.map(LetValue::Select),
        chain_cond.map(LetValue::Cond),
    ))
    .parse_next(i)
}

pub(super) fn let_line(i: &mut Input<'_>) -> Parsed<(Word, LetValue)> {
    preceded(
        (multispace0, keyword(LET_WORD), multispace1),
        cut_err((
            binding_name,
            preceded(multispace1, '='.context(expect_char('='))),
            preceded(multispace1, let_value),
        ))
        .map(|(name, _, value)| (name, value)),
    )
    .parse_next(i)
}

fn ops_word<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    take_while(1.., |c: char| c.is_ascii_alphanumeric() || c == '_').parse_next(i)
}

fn ops_var(i: &mut Input<'_>) -> Parsed<OpsVar> {
    preceded(
        '$',
        cut_err(
            ops_word
                .verify_map(|name: &str| OpsVar::ALL.into_iter().find(|var| var.word() == name))
                .context(StrContext::Label(UNKNOWN_OPS_VARIABLE)),
        ),
    )
    .parse_next(i)
}

fn concat_mark(i: &mut Input<'_>) -> Parsed<()> {
    (multispace0, CONCAT_MARK, multispace0).void().parse_next(i)
}

fn lhs_end(i: &mut Input<'_>) -> Parsed<()> {
    peek(alt((multispace1.void(), "->".void()))).parse_next(i)
}

fn ops_lhs(i: &mut Input<'_>) -> Parsed<OpsLhs> {
    alt((
        terminated("e", lhs_end).value(OpsLhs::Empty),
        terminated("x", lhs_end).value(OpsLhs::Whole),
        separated(1.., ops_var, concat_mark).map(OpsLhs::Vars),
    ))
    .parse_next(i)
}

fn ops_apply_inner(i: &mut Input<'_>) -> Parsed<OpsExpr> {
    nested(
        ('(', multispace0).void(),
        cut_err(terminated(
            ops_expr,
            (multispace0, ')').context(expect_char(')')),
        )),
    )
    .parse_next(i)
}

fn ops_term(i: &mut Input<'_>) -> Parsed<OpsTerm> {
    alt((
        ops_var.map(OpsTerm::Var),
        (
            ops_word.with_span(),
            opt(preceded(multispace0, ops_apply_inner)),
        )
            .verify_map(|((name, span), inner): ((&str, Range<usize>), _)| match (name, inner) {
                (name, Some(inner)) => Some(OpsTerm::Apply {
                    name: spanned_word((name, span)),
                    inner,
                }),
                ("e", None) => Some(OpsTerm::Empty),
                ("x", None) => Some(OpsTerm::Whole),
                _ => None,
            })
            .context(StrContext::Label(UNKNOWN_OPS_WORD)),
    ))
    .parse_next(i)
}

fn ops_expr(i: &mut Input<'_>) -> Parsed<OpsExpr> {
    separated(1.., ops_term, concat_mark)
        .map(OpsExpr)
        .parse_next(i)
}

pub(super) struct OpsParts {
    pub outcome: OpsOutcome,
    pub lhs: OpsLhs,
    pub lhs_span: ColumnSpan,
    pub rhs: OpsExpr,
    pub rhs_span: ColumnSpan,
}

pub(super) fn ops_line(i: &mut Input<'_>) -> Parsed<OpsParts> {
    preceded(
        (multispace0, keyword(OPS_WORD), multispace1),
        cut_err((
            alt((
                "apply".value(OpsOutcome::Apply),
                "done".value(OpsOutcome::Done),
            ))
            .context(expect("`apply` or `done`")),
            preceded(multispace0, ':'.context(expect_char(':'))),
            preceded(multispace0, ops_lhs.with_span()),
            preceded(multispace0, "->".context(expect("`->`"))),
            preceded(multispace0, ops_expr.with_span()),
        ))
        .map(|(outcome, _, (lhs, lhs_span), _, (rhs, rhs_span))| OpsParts {
            outcome,
            lhs,
            lhs_span: column_span(lhs_span),
            rhs,
            rhs_span: column_span(rhs_span),
        }),
    )
    .parse_next(i)
}

pub(super) fn outcome_kind(i: &mut Input<'_>) -> Parsed<OutcomeKind> {
    alt((
        keyword(OutcomeWord::Fail.word()).value(OutcomeKind::Fail),
        keyword(OutcomeWord::NoMatch.word()).value(OutcomeKind::NoMatch),
        keyword(OutcomeWord::Reject.word()).value(OutcomeKind::Reject),
        keyword(OutcomeWord::Pass.word()).value(OutcomeKind::Pass),
        preceded(keyword(OutcomeWord::Try.word()), cut_err(arg)).map(OutcomeKind::Try),
        preceded(keyword(OutcomeWord::Frame.word()), cut_err(arg)).map(OutcomeKind::Frame),
        preceded(keyword(OutcomeWord::Extern.word()), cut_err(arg)).map(OutcomeKind::Extern),
    ))
    .parse_next(i)
}

pub(super) fn outcome_line(i: &mut Input<'_>) -> Parsed<OutcomeKind> {
    preceded(multispace0, outcome_kind.context(expect(STATEMENT_HEADS))).parse_next(i)
}
