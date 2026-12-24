use crate::syntax::SyntaxError;
use crate::unified::chain_hir::ColumnSpan;
use crate::unified::chain_stmt_hir::{OpsExpr, OpsLhs, OpsOutcome, OpsStmt, OpsTerm};
use jk_trans_rules_ir::chain_ops::{Decl, Lhs, Term, Var};
use jk_trans_rules_ir::op_names;
use jk_trans_rules_ir::store::Store;

struct OpsFail {
    span: ColumnSpan,
    message: String,
}

impl OpsFail {
    fn at(span: ColumnSpan, message: String) -> Self {
        OpsFail { span, message }
    }
}

fn lhs_of<'s>(lhs: &OpsLhs, store: Store<'s>) -> Lhs<'s> {
    match lhs {
        OpsLhs::Empty => Lhs::Empty,
        OpsLhs::Whole => Lhs::Whole,
        OpsLhs::Vars(vars) => {
            let bound: Vec<Var> = vars.iter().map(|var| var.bound()).collect();
            Lhs::Vars(store.slice(&bound))
        }
    }
}

fn check_distinct(lhs: &Lhs, span: ColumnSpan) -> Result<(), OpsFail> {
    let Lhs::Vars(vars) = lhs else {
        return Ok(());
    };
    let repeats = vars.iter().enumerate().any(|(at, var)| vars[..at].contains(var));
    if repeats {
        return Err(OpsFail::at(span, format!("left side `{lhs}`: duplicate variable")));
    }
    Ok(())
}

fn term_of<'s>(term: &OpsTerm, store: Store<'s>) -> Result<Term<'s>, OpsFail> {
    Ok(match term {
        OpsTerm::Empty => Term::Empty,
        OpsTerm::Whole => Term::Var(Var::Whole),
        OpsTerm::Var(var) => Term::Var(var.bound()),
        OpsTerm::Apply { name, inner } => {
            let Some(op) = op_names::OP_NAMES.iter().find(|op| **op == name.text) else {
                let message = format!("operator `{}` is not a name in enum Op", name.text);
                return Err(OpsFail::at(name.span, message));
            };
            Term::Op(op, expr_of(inner, store)?)
        }
    })
}

fn expr_of<'s>(expr: &OpsExpr, store: Store<'s>) -> Result<&'s [Term<'s>], OpsFail> {
    let terms = expr.0.iter().map(|term| term_of(term, store)).collect::<Result<Vec<_>, _>>()?;
    Ok(store.slice(&terms))
}

fn first_unbound(terms: &[Term], lhs: &Lhs) -> Option<Var> {
    terms.iter().find_map(|term| match term {
        Term::Empty => None,
        Term::Var(var) => (!lhs.binds(*var)).then_some(*var),
        Term::Op(_, inner) => first_unbound(inner, lhs),
    })
}

fn declaration<'s>(group: &'s str, stmt: &OpsStmt, store: Store<'s>) -> Result<Decl<'s>, OpsFail> {
    let lhs = lhs_of(&stmt.lhs, store);
    check_distinct(&lhs, stmt.lhs_span)?;
    let rhs = expr_of(&stmt.rhs, store)?;
    if let Some(var) = first_unbound(rhs, &lhs) {
        let message = format!("variable `{}` on the right side is not on the left side `{lhs}`", var.word());
        return Err(OpsFail::at(stmt.rhs_span, message));
    }
    let done = stmt.outcome == OpsOutcome::Done;
    Ok(Decl { line: stmt.span.line, group, done, lhs, rhs })
}

pub(crate) fn declare_ops<'s>(
    path: &str,
    group: &str,
    stmts: &[OpsStmt],
    declared: &mut Vec<Decl<'s>>,
    store: Store<'s>,
) -> Result<(), SyntaxError> {
    let group = store.text(group);
    for stmt in stmts {
        let line = stmt.span.line;
        let located = |span: ColumnSpan, message: String| {
            SyntaxError::new(path, line, (span.column, span.len), message)
        };
        let decl = declaration(group, stmt, store).map_err(|fail| located(fail.span, fail.message))?;
        if let Some(first) = declared.iter().find(|known| known.repeats(&decl)) {
            let span = ColumnSpan { column: stmt.span.column, len: stmt.span.len };
            return Err(located(span, format!("same declaration as line {}", first.line)));
        }
        declared.push(decl);
    }
    Ok(())
}
