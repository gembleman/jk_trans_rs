use std::collections::BTreeMap;
use std::path::Path;

use jk_trans_rules_ir::generate_ir::{Cond, Table};
use jk_trans_rules_ir::reader::{Reader, rewrite_readers};
use jk_trans_rules_ir::store::{Bump, Store};
use jk_trans_rules_ir::table_ir::{CellIR, CloseEnding, FrameOutcome, ResultIR, TableIR};
use jk_trans_rules_ir::text_ir::{CondIR, ElementIR, LookIR, ResultPartIR, RowIR, TextTableIR};

use crate::census;
use crate::session::CompileSession;
use crate::sources::SourceTree;
use crate::unified::load_declarations;
use crate::diag;
use crate::{cst, frontend, generate_rules, rewrite_walk, table_rules, text_rules};

pub const UNMEASURED: [&str; 6] = [
    "R5-6 input tree walk: the visit count and stack depth at run time belong to the jk_trans-core execution path, so this tool cannot count them",
    "R5-6 parser depth: measures the parsed PatItem nesting (Look, Group, HeadGroup), not the parser call depth; the parser stops this nesting at NESTING_LIMIT",
    "R4-8 starts: walks only Cond::Starts in row guards (not conditions inside output branches or TextExpr::If); the number of pushes when running Frames cannot be counted",
    "R5-5 the common stage list (frontend::to_lists) and the class size after parent inheritance are not measured",
    "M2 joined copy cost: counts only up to the number of variants and the stage total",
    "R5-3 shared size: the same condition is built once per file and shared, but the value measured here is the size of the expanded tree",
];

pub fn measure(root: &Path) -> Result<(), String> {
    CompileSession::scope(|| {
        let shown = |error: &dyn std::fmt::Display| format!("{}: {error}", root.display());
        let tree = SourceTree::at(root);
        let declared = load_declarations(&tree);
        let declarations = declared.map_err(|errors| shown(&diag::report(root, errors)))?;
        let modules = cst::load_modules(Reader::Common, &tree).map_err(|error| shown(&error))?;
        let resolved = frontend::resolve_common_modules(&modules, &declarations.classes);
        let common = resolved.map_err(|errors| shown(&diag::report(root, errors)))?;
        let registry = frontend::registry_of(&modules);
        let bump = Bump::new();
        let lists = frontend::to_lists(&common);
        let loaded = table_rules::load(Store::new(&bump), Reader::Tables, &tree, &lists, &registry);
        measure_tables(&loaded.map_err(|error| shown(&error))?.tables);
        let text = text_rules::load(Store::new(&bump), Reader::Text, &tree).map_err(|error| shown(&error))?;
        measure_text(&text.tables);
        let classes = &declarations.classes;
        let generate = generate_rules::load(Store::new(&bump), Reader::Generate, &tree, classes);
        measure_generate(&generate.map_err(|error| shown(&error))?.tables());
        measure_rewrite(root, &common)
    })
}

fn measure_rewrite(root: &Path, common: &frontend::CommonIR) -> Result<(), String> {
    for (kind, rewrite_reader) in rewrite_readers() {
        let path = rewrite_reader.root();
        let loaded = cst::load_modules(rewrite_reader, &SourceTree::at(root));
        let modules = loaded.map_err(|error| format!("{path}: {error}"))?;
        let walked = rewrite_walk::walk_modules(&modules);
        let tree = walked.map_err(|failure| frontend::rewrite_walk_error(path, kind, *failure, common).to_string())?;
        frontend::resolve_rewrite(path, kind, &tree, common).map_err(|error| format!("{path}: {error}"))?;
    }
    Ok(())
}

fn measure_tables(tables: &[TableIR<'_>]) {
    for table in tables {
        for row in table.rows {
            let at = || format!("{} {}:{}", row.id, row.origin.file, row.origin.line);
            for cell in row.cells {
                if let CellIR::Frames(elems) = cell {
                    census::limit(census::FRAMES_TABLE_CELL, elems.len(), at);
                }
            }
            if let ResultIR::ConstructionFrame(frame) = row.result
                && let FrameOutcome::Close { ending: CloseEnding::Frames(elems), .. } = frame.outcome
            {
                census::limit(census::FRAMES_TABLE_CLOSE, elems.len(), at);
            }
        }
    }
}

struct CondShape {
    height: usize,
    nodes: usize,
    looks: usize,
}

fn cond_shape(cond: &CondIR<'_>) -> CondShape {
    let mut shape = CondShape { height: 1, nodes: 1, looks: 0 };
    for look in cond.alts.iter().flat_map(|alt| alt.iter()) {
        shape.looks += 1;
        if let LookIR::Cond { cond: inner, .. } = look {
            let inner = cond_shape(inner);
            shape.height = shape.height.max(inner.height + 1);
            shape.nodes += inner.nodes;
            shape.looks += inner.looks;
        }
    }
    shape
}

fn measure_text(tables: &[TextTableIR<'_>]) {
    for table in tables {
        for row in table.rows {
            measure_text_row(row);
        }
    }
}

fn measure_text_row(row: &RowIR<'_>) {
    let at = || format!("{} {}:{}", row.id, row.origin.file, row.origin.line);
    let mut row_looks = 0;
    for element in row.elements {
        let ElementIR::Look(look) = element else { continue };
        row_looks += 1;
        let LookIR::Cond { cond, .. } = look else { continue };
        let shape = cond_shape(cond);
        census::limit(census::TEXT_COND_HEIGHT, shape.height, at);
        census::limit(census::TEXT_COND_NODES, shape.nodes, at);
        census::limit(census::TEXT_COND_LOOKS, shape.looks, at);
        row_looks += shape.looks;
    }
    census::limit(census::TEXT_ROW_LOOKS, row_looks, at);
    let mut references: BTreeMap<usize, usize> = BTreeMap::new();
    for part in row.result {
        if let ResultPartIR::Call(target) = part {
            *references.entry(*target).or_default() += 1;
        }
    }
    census::limit(census::TEXT_RESULT_PARTS, row.result.len(), at);
    census::limit(census::TEXT_RESULT_TARGET_REFS, references.values().copied().max().unwrap_or(0), at);
}

fn measure_generate(tables: &[Table<'_>]) {
    for table in tables {
        for row in table.rows {
            let at = || format!("{} {}:{}", row.id, row.origin.file, row.origin.line);
            if let Some(frames) = row.frames {
                for alt in frames.alts {
                    census::limit(census::FRAMES_GENERATE_MATCH, alt.elems.len(), at);
                }
            }
            for guard in row.guards {
                measure_starts(guard, at);
            }
        }
    }
}

fn measure_starts(cond: &Cond<'_>, at: impl Fn() -> String + Copy) {
    match cond {
        Cond::Starts { elems, .. } => census::limit(census::FRAMES_GENERATE_STARTS, elems.len(), at),
        Cond::Not(inner) => measure_starts(inner, at),
        Cond::And(parts) | Cond::Or(parts) => parts.iter().for_each(|part| measure_starts(part, at)),
        _ => {}
    }
}
