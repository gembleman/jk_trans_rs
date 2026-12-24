use std::fmt::Write;

use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::reader::Reader;

use super::error::FileError;
use super::guard_lower::{LoweredBlock, LoweredRow, lower_guards};
use crate::sources::{SourceTree, walk};

const MODULE_ATTRIBUTE: &str = "#[deny(dead_code)]";
const ITEM_VISIBILITY: &str = "pub(crate)";
const SEM_CLASS_PATH: &str = "SemClass";

fn emit_row(out: &mut String, context: &str, row: &LoweredRow) {
    let name = row.name.to_ascii_uppercase();
    let atoms = row.atoms.join(", ");
    let _ = writeln!(out, "    {ITEM_VISIBILITY} const {name}: GuardRow<{context}, {SEM_CLASS_PATH}> = GuardRow {{");
    let label = &row.label;
    let _ = writeln!(out, "        label: \"{label}\",\n        atoms: &[{atoms}],\n    }};\n");
}

fn emit_block(out: &mut String, block: &LoweredBlock) {
    let _ = writeln!(out, "{MODULE_ATTRIBUTE}\n{ITEM_VISIBILITY} mod {} {{", block.name);
    out.push_str("    use super::*;\n\n");
    for row in &block.rows {
        emit_row(out, block.context, row);
    }
    out.push_str("}\n\n");
}

pub fn generate_nominal_guards(
    tree: &SourceTree<'_>,
    classes: &ClassProgram,
) -> Result<String, Vec<FileError>> {
    let files = walk(Reader::Nominal, tree)?.labelled_files();
    let blocks = lower_guards(&files, classes)?;
    let mut out = String::new();
    for block in &blocks {
        emit_block(&mut out, block);
    }
    Ok(out)
}
