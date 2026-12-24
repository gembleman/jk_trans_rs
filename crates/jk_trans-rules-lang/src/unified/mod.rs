mod act_clause;
mod admit;
mod admit_chain;
mod admit_common;
mod admit_declarations;
mod admit_rewrite;
mod admit_context;
mod admit_generate;
mod admit_guards;
mod admit_tables;
mod admit_text;
mod chain_body;
mod chain_call;
pub(crate) mod chain_cond_parse;
pub mod chain_hir;
mod chain_parse;
pub mod chain_stmt_hir;
mod chain_stmt_parse;
mod cursor;
mod declarations;
mod declared;
mod error;
mod file_entries;
pub mod hir;
pub(crate) mod lexer;
mod lower;
mod lower_chain;
mod fork_check;
mod lower_class;
pub mod lower_fact;
pub mod fact_emit;
pub mod guard_emit;
mod guard_lower;
mod lower_common;
mod lower_generate;
mod lower_rewrite;
mod lower_rewrite_input;
mod lower_tables;
mod lower_text;
mod parser;
mod table_stmt_parse;
mod pattern;
pub mod names;

pub use declarations::{
    DeclarationDefs, Declarations, declare_source, load_declarations, load_declarations_under,
};
pub use error::{FileError, Place, Span, UnifiedError};
pub(crate) use lower_chain::{ChainBlock, lower_chain_source};
pub(crate) use lower_common::{CellInput, CommonBodyInput, CommonDeclInput, CommonEntry, CommonFile};
pub use lower_rewrite_input::{
    ActCell, RewriteCtxInput, RewriteCtxItemInput, RewriteLineInput, RewriteRuleInput, RewriteSlotInput, RuleCell,
};
pub(crate) use lower_rewrite_input::RewriteFile;
pub(crate) use lower_tables::TableFile;
pub(crate) use lower_text::TextEntry;
pub use parser::{parse_file, reject_byte_order_mark};

use crate::generate_parse::TableInput as GenerateTableInput;
use crate::session::CompileSession;
use crate::sources::SourceNode;
use crate::syntax::{SyntaxError, SyntaxErrors};
use jk_trans_rules_ir::reader::Phase;
use std::rc::Rc;

const PHASE_WORD: &str = "phase";

fn first_code_line(source: &str) -> Option<&str> {
    source.lines().map(str::trim).find(|line| !line.is_empty() && !line.starts_with('#'))
}

pub fn is_unified_text(source: &str) -> bool {
    first_code_line(source).is_some_and(|line| line.split_whitespace().next() == Some(PHASE_WORD))
}

pub(crate) fn file_syntax_errors(errors: Vec<FileError>) -> SyntaxErrors {
    SyntaxErrors(errors.into_iter().map(FileError::into_syntax).collect())
}

pub(crate) fn syntax_errors(path: &str, errors: Vec<UnifiedError>) -> SyntaxErrors {
    file_syntax_errors(errors.into_iter().map(|error| error.in_file(path)).collect())
}

fn require_phase(path: &str, file: &hir::File, phase: Phase) -> Result<(), SyntaxError> {
    if file.header.phase == phase {
        return Ok(());
    }
    let message = format!("stage must be {}: {}", phase.name(), file.header.phase.name());
    Err(UnifiedError::at(file.header.name_at, message).in_file(path).into_syntax())
}

pub(super) fn parse_phase_file(path: &str, source: &str, phase: Phase) -> Result<Rc<hir::File>, SyntaxErrors> {
    let file = CompileSession::parse(path, source).map_err(|error| SyntaxErrors(vec![error.into_syntax()]))?;
    require_phase(path, &file, phase)?;
    Ok(file)
}

pub(crate) fn lower_generate_source(node: &SourceNode) -> Result<Vec<GenerateTableInput>, SyntaxErrors> {
    require_phase(&node.label, &node.file, Phase::Generate)?;
    let lowered = lower_generate::lower_generate_file(node.text, &node.file);
    lowered.map_err(|errors| syntax_errors(&node.label, errors))
}

pub(crate) fn lower_tables_source(node: &SourceNode) -> Result<TableFile, SyntaxErrors> {
    require_phase(&node.label, &node.file, Phase::Tables)?;
    let lowered = lower_tables::lower_tables_file(node.text, &node.file);
    lowered.map_err(|errors| syntax_errors(&node.label, errors))
}

pub(crate) fn lower_text_source(node: &SourceNode) -> Result<Vec<TextEntry>, SyntaxErrors> {
    require_phase(&node.label, &node.file, Phase::Text)?;
    lower_text::lower_text_file(&node.file).map_err(|errors| syntax_errors(&node.label, errors))
}

pub(crate) fn lower_common_source(path: &str, source: &str) -> Result<CommonFile, SyntaxErrors> {
    let file = parse_phase_file(path, source, Phase::Common)?;
    lower_common::lower_common_file(source, &file).map_err(|errors| syntax_errors(path, errors))
}

pub(crate) fn lower_rewrite_source(path: &str, file_index: u32, source: &str) -> Result<RewriteFile, SyntaxErrors> {
    let file = CompileSession::parse(path, source).map_err(|error| SyntaxErrors(vec![error.into_syntax()]))?;
    let rules = lower_rewrite_input::lower_rewrite_file(source, file_index, &file).map_err(|errors| syntax_errors(path, errors))?;
    Ok(RewriteFile { rules, file })
}
