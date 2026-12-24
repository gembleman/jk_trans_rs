use jk_trans_rules_ir::ir_codec::{
    decode_common, decode_stage, encode_common, encode_stage, validate_common, validate_stage,
};

use crate::rewrite_ir::{CommonView, RewriteIR};

pub struct ModuleStats {
    pub module: String,
    pub pool_bytes: usize,
    pub arenas: Vec<(&'static str, usize)>,
}

pub struct EmittedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn file_name(module: &str) -> String {
    format!("rewrite_ir_{module}.bin")
}

fn stage_file(name: &str, ir: &RewriteIR<'_>) -> Result<(EmittedFile, ModuleStats), String> {
    validate_stage(name, ir)?;
    let bytes = encode_stage(ir);
    let decoded = decode_stage(&bytes)?;
    if let Some(arena) = decoded.view().first_difference(ir) {
        return Err(format!("IR byte sequence round-trip check failed {name}: {arena}"));
    }
    let stats = ModuleStats { module: name.to_string(), pool_bytes: ir.pool.len(), arenas: ir.arena_sizes() };
    Ok((EmittedFile { name: file_name(name), bytes }, stats))
}

fn common_file(common: &CommonView<'_>) -> Result<(EmittedFile, ModuleStats), String> {
    validate_common(common)?;
    let bytes = encode_common(common);
    let decoded = decode_common(&bytes)?;
    if let Some(arena) = decoded.view().first_difference(common) {
        return Err(format!("IR byte sequence round-trip check failed common: {arena}"));
    }
    let mut arenas = common.ir.arena_sizes();
    arenas.push(("decls", common.decls.len()));
    arenas.push(("spans", common.spans.len()));
    let stats = ModuleStats { module: "common".to_string(), pool_bytes: common.ir.pool.len(), arenas };
    Ok((EmittedFile { name: file_name("common"), bytes }, stats))
}

pub fn emit(stages: [(&str, RewriteIR<'_>); 4], common: CommonView<'_>) -> Result<(Vec<EmittedFile>, Vec<ModuleStats>), String> {
    let mut files = Vec::new();
    let mut stats = Vec::new();
    for (name, ir) in &stages {
        let (file, module_stats) = stage_file(name, ir)?;
        files.push(file);
        stats.push(module_stats);
    }
    let (file, module_stats) = common_file(&common)?;
    files.push(file);
    stats.push(module_stats);
    Ok((files, stats))
}
