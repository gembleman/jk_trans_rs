use jk_trans_rules_ir::generate_ir::Origin;
use jk_trans_rules_ir::text_ir::{
    AtomIR, AtomKindIR, CharSetIR, CondIR, Direction, ElementIR, LookIR, RepeatIR, ResultPartIR, RowIR, TableRoleIR,
    TextTableIR,
};

use crate::rust_ident;
use crate::rust_text::{list, text};

pub(crate) const TEXT_TABLES_STATIC: &str = "TEXT_TABLES";
const IR: &str = "text_ir";
const HANDLE: &str = "TopTextTable";
const CLASS: &str = "char_class::CharClass";

fn origin(origin: &Origin) -> String {
    format!(
        "jk_trans_rules_ir::generate_ir::Origin {{ file: {}, line: {}, column: {} }}",
        text(origin.file),
        origin.line,
        origin.column
    )
}

pub(crate) fn handle_source(tables: &[TextTableIR<'_>]) -> Result<String, String> {
    let mut handles = String::new();
    let tops = tables.iter().enumerate().filter(|(_, table)| matches!(table.role, TableRoleIR::Top { .. }));
    for (index, table) in tops {
        let name = rust_ident::const_name(table.id).map_err(|reason| {
            let Origin { file, line, column } = table.origin;
            format!("{file}:{line}:{column}: table name: {reason}")
        })?;
        handles.push_str(&format!("    #[allow(dead_code)]\n    pub const {name}: {HANDLE} = {HANDLE}({index});\n"));
    }
    Ok(format!("#[derive(Clone, Copy)]\npub struct {HANDLE}(usize);\n\nimpl {HANDLE} {{\n{handles}}}\n"))
}

fn char_set(set: &CharSetIR) -> String {
    match set {
        CharSetIR::Class(class) => format!("{IR}::CharSetIR::Class(jk_trans_rules_ir::{CLASS}::{class:?})"),
        CharSetIR::Chars(chars) => format!("{IR}::CharSetIR::Chars({})", text(chars)),
        CharSetIR::Except(kept, removed) => {
            format!("{IR}::CharSetIR::Except(&{}, &{})", char_set(kept), char_set(removed))
        }
    }
}

fn repeat(repeat: &RepeatIR) -> String {
    format!("{IR}::RepeatIR {{ min: {}, max: {:?} }}", repeat.min, repeat.max)
}

fn atom(atom: &AtomIR) -> String {
    let kind = match atom.kind {
        AtomKindIR::Text(literal) => format!("{IR}::AtomKindIR::Text({})", text(literal)),
        AtomKindIR::Set(set) => format!("{IR}::AtomKindIR::Set({})", char_set(&set)),
        AtomKindIR::Call(table) => format!("{IR}::AtomKindIR::Call({table})"),
    };
    format!("{IR}::AtomIR {{ kind: {kind}, repeat: {} }}", repeat(&atom.repeat))
}

fn direction(direction: &Direction) -> String {
    match direction {
        Direction::Ahead => format!("{IR}::Direction::Ahead"),
        Direction::Behind(window) => {
            format!("{IR}::Direction::Behind({IR}::WindowIR {{ min: {}, max: {} }})", window.min, window.max)
        }
    }
}

fn cond(cond: &CondIR) -> String {
    format!(
        "{IR}::CondIR {{ name: {}, alts: {} }}",
        text(cond.name),
        list(cond.alts, |alt| list(alt, look))
    )
}

fn look(look: &LookIR) -> String {
    match look {
        LookIR::Peek { negated, direction: way, atoms } => format!(
            "{IR}::LookIR::Peek {{ negated: {negated}, direction: {}, atoms: {} }}",
            direction(way),
            list(atoms, atom)
        ),
        LookIR::Cond { negated, cond: found } => {
            format!("{IR}::LookIR::Cond {{ negated: {negated}, cond: &{} }}", cond(found))
        }
    }
}

fn element(element: &ElementIR) -> String {
    match element {
        ElementIR::Take(taken) => format!("{IR}::ElementIR::Take({})", atom(taken)),
        ElementIR::Look(found) => format!("{IR}::ElementIR::Look({})", look(found)),
    }
}

fn result_part(part: &ResultPartIR) -> String {
    match part {
        ResultPartIR::Text(literal) => format!("{IR}::ResultPartIR::Text({})", text(literal)),
        ResultPartIR::Call(table) => format!("{IR}::ResultPartIR::Call({table})"),
    }
}

fn row(row: &RowIR) -> String {
    format!(
        "{IR}::RowIR {{ id: {}, origin: {}, elements: {}, result: {} }}",
        text(row.id),
        origin(&row.origin),
        list(row.elements, element),
        list(row.result, result_part)
    )
}

fn role(role: &TableRoleIR) -> String {
    match role {
        TableRoleIR::Top { log_kind, gate } => format!(
            "{IR}::TableRoleIR::Top {{ log_kind: {}, gate: {} }}",
            text(log_kind),
            list(gate, |literal| text(literal))
        ),
        TableRoleIR::Part => format!("{IR}::TableRoleIR::Part"),
    }
}

fn table(table: &TextTableIR) -> String {
    format!(
        "{IR}::TextTableIR {{ id: {}, origin: {}, role: {}, rows: {} }}",
        text(table.id),
        origin(&table.origin),
        role(&table.role),
        list(table.rows, row)
    )
}

pub(crate) fn rust_source(tables: &[TextTableIR]) -> String {
    let mut out = format!(
        "use jk_trans_rules_ir::text_ir as {IR};\n\n#[allow(dead_code)]\npub static {TEXT_TABLES_STATIC}: &[{IR}::TextTableIR] = &[\n"
    );
    for found in tables {
        out.push_str(&table(found));
        out.push_str(",\n");
    }
    out.push_str("];\n");
    out
}
