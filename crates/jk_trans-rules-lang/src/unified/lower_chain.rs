use super::admit_chain::admit_chain;
use super::chain_hir::ChainStmt;
use super::hir::ChainBlockDecl;
use super::{parse_phase_file, syntax_errors};
use crate::syntax::SyntaxErrors;
use jk_trans_rules_ir::reader::{FileRole, Phase};

pub(crate) struct ChainBlock {
    pub line: usize,
    pub id: String,
    pub head_column: usize,
    pub head_len: usize,
    pub id_column: usize,
    pub body: Vec<ChainStmt>,
}

fn lower_chain_block(block: &ChainBlockDecl) -> ChainBlock {
    ChainBlock {
        line: block.line,
        id: block.id.clone(),
        head_column: block.head_column,
        head_len: block.head_len,
        id_column: block.id_column,
        body: block.body.clone(),
    }
}

pub(crate) fn lower_chain_source(
    path: &str,
    source: &str,
) -> std::result::Result<Vec<ChainBlock>, SyntaxErrors> {
    let file = parse_phase_file(path, source, Phase::Chain)?;
    let blocks = admit_chain(FileRole::Root, &file).map_err(|errors| syntax_errors(path, errors))?;
    Ok(blocks.into_iter().map(lower_chain_block).collect())
}
