use crate::rust_text::{list, text};
use jk_trans_rules_ir::chain_ops::{self, Decl, Lhs, Var};

const OPS: &str = "jk_trans_rules_ir::chain_ops";

fn ops_var(found: &Var) -> String {
    format!("{OPS}::Var::{found:?}")
}

fn ops_term(found: &chain_ops::Term) -> String {
    match found {
        chain_ops::Term::Empty => format!("{OPS}::Term::Empty"),
        chain_ops::Term::Var(var) => format!("{OPS}::Term::Var({})", ops_var(var)),
        chain_ops::Term::Op(name, inner) => format!("{OPS}::Term::Op({}, {})", text(name), list(inner, ops_term)),
    }
}

fn ops_lhs(found: &Lhs) -> String {
    match found {
        Lhs::Empty => format!("{OPS}::Lhs::Empty"),
        Lhs::Whole => format!("{OPS}::Lhs::Whole"),
        Lhs::Vars(vars) => format!("{OPS}::Lhs::Vars({})", list(vars, ops_var)),
    }
}

fn ops_decl(found: &Decl) -> String {
    format!(
        "{OPS}::Decl {{ line: {}, group: {}, done: {}, lhs: {}, rhs: {} }}",
        found.line,
        text(found.group),
        found.done,
        ops_lhs(&found.lhs),
        list(found.rhs, ops_term)
    )
}

pub fn ops_source(decls: &[Decl]) -> String {
    let rows: Vec<String> = decls.iter().map(|found| format!("    {},\n", ops_decl(found))).collect();
    format!("&[\n{}]\n", rows.concat())
}
