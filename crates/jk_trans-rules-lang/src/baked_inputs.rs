use std::collections::BTreeMap;
use std::path::Path;

use jk_trans_rules_ir::bindings::Bindings;
use jk_trans_rules_ir::ir_codec::text_hash;
use jk_trans_rules_ir::lexicon_table::is_hot_module;
use jk_trans_rules_ir::reader::{InputFormat, Reader, Reload};

use crate::session::CompileSession;
use crate::sources::{SourceTree, load_graph};

pub fn baked_bindings(root: &Path) -> Result<Bindings, String> {
    let mut hashes = BTreeMap::new();
    for reader in Reader::ALL.into_iter().filter(|reader| reader.spec().reload == Reload::BakedOnly) {
        for (path, text) in baked_sources(reader, root)? {
            if !is_hot_module(&path) {
                hashes.insert(path, text_hash([text]));
            }
        }
    }
    let files: Vec<(String, u64)> = hashes.into_iter().collect();
    Ok(Bindings::of_baked(&files))
}

fn baked_sources(reader: Reader, root: &Path) -> Result<Vec<(String, &'static str)>, String> {
    if reader.spec().input == InputFormat::ChainOrder {
        let read = CompileSession::store().read_file(&root.join(reader.root()));
        let text = read.map_err(|error| error.to_string())?;
        return Ok(vec![(reader.root().to_owned(), text)]);
    }
    let graph = load_graph(reader, &SourceTree::at(root)).map_err(|error| error.to_string())?;
    Ok(graph.nodes.into_iter().map(|node| (node.relative, node.text)).collect())
}
