use crate::ir_codec::text_hash;

named_enum!(SkeletonFile.file_name {
    Classes = "classes.rs",
    Maps = "maps.rs",
    GenerateIr = "generate_ir.rs",
    TableIr = "table_ir.rs",
    TextTables = "text_tables.rs",
    ContextFacts = "context_facts.rs",
    NominalGuards = "nominal_guards.rs",
    RewriteGuards = "rewrite_guards.rs",
    Bindings = "bindings.rs",
    Lexicon = "lexicon_rules.rs",
    Collocations = "collocation_rows.rs",
});

pub const SKELETON_DIR: &str = "generated/skeleton";

impl SkeletonFile {
    pub fn tree_path(self) -> String {
        format!("{SKELETON_DIR}/{}", self.file_name())
    }

    fn compiled_into_core(self) -> bool {
        self != Self::Collocations
    }
}

const HASH_LINE_PREFIX: &str = "pub(crate) const SKELETON_HASH: u64 = ";
const HASH_LINE_END: &str = ";\n";

pub fn hash_line(signature: u64) -> String {
    format!("{HASH_LINE_PREFIX}{signature}{HASH_LINE_END}")
}

pub fn split_hash_line(classes: &str) -> Option<(&str, u64)> {
    let line_start = classes.rfind(HASH_LINE_PREFIX)?;
    let value = classes[line_start + HASH_LINE_PREFIX.len()..].strip_suffix(HASH_LINE_END)?;
    Some((&classes[..line_start], value.parse().ok()?))
}

pub fn skeleton_signature<T: AsRef<str>, E>(
    text_of: impl FnMut(SkeletonFile) -> Result<T, E>,
) -> Result<u64, E> {
    let texts = SkeletonFile::ALL
        .into_iter()
        .filter(|file| file.compiled_into_core())
        .map(text_of)
        .collect::<Result<Vec<_>, E>>()?;
    Ok(text_hash(texts.iter().map(|text| text.as_ref())))
}
