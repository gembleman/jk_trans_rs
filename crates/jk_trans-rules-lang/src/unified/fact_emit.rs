use std::fmt::Write;

use jk_trans_rules_ir::fact_ir::{
    Anchor, EnumDecl, EnumId, Expr, FactTable, FactTy, HitSeq, NativeDecl, NativeKind, NativeRead, Part, Pick, Rel, ScanDef,
    ScanResult, SeqMode, TokAll, TokTest, WalkRule,
};
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::CondIR;

use super::error::FileError;
use super::lower_fact::{FactSource, lower_facts};
use jk_trans_rules_ir::reader::Reader;
use super::names::camel_case;
use crate::cell_parse::Lists;
use crate::rust_text::{RustSplit, list};
use crate::sources::{SourceTree, walk};
use crate::grammar_base::is_name_char;
use crate::table_emit;

const ITEM_VISIBILITY: &str = "pub(super)";
const DATA_VISIBILITY: &str = "pub(crate)";
const ENUM_DERIVES: &str = "#[derive(Clone, Copy, Debug, PartialEq, Eq)]";
const FACT: &str = "fact";
const FACT_IR_PATH: &str = "jk_trans_rules_ir::fact_ir";
const NO_SEG_SLOT: &str = "u16::MAX";
const ENCODE_PLAIN: &str = "value.ordinal()";
const ENCODE_OPTIONAL: &str = "optional_ordinal(value)";
const CAPABILITY: &str = "ReadCapability";
const SEG_TARGET: &str = "Option<usize>";

struct ReadingFamily {
    kind: NativeKind,
    trait_name: &'static str,
    dispatch: &'static str,
    native_enum: &'static str,
    result: &'static str,
}

const READING_FAMILIES: [ReadingFamily; 2] = [
    ReadingFamily {
        kind: NativeKind::SegFact,
        trait_name: "ReadingSegNatives",
        dispatch: "reading_seg_native",
        native_enum: "ContextSegNative",
        result: "bool",
    },
    ReadingFamily {
        kind: NativeKind::SegValue,
        trait_name: "ReadingEnumNatives",
        dispatch: "reading_enum_native",
        native_enum: "ContextEnumNative",
        result: "u8",
    },
];
const DATA_IMPORTS: [(&str, &str); 3] = [
    (FACT, FACT_IR_PATH),
    ("cond", "jk_trans_rules_ir::rewrite_syntax::token_cond"),
    ("ir", "jk_trans_rules_ir::table_ir"),
];

pub fn lower_context_facts<'s>(
    store: Store<'s>,
    tree: &SourceTree<'_>,
    lists: &Lists<'s>,
) -> Result<FactTable<'s>, Vec<FileError>> {
    let files = walk(Reader::Context, tree)?.labelled_files();
    let sources: Vec<FactSource<'_>> = files.iter().map(|(label, file)| FactSource { label, file }).collect();
    lower_facts(&sources, lists, store)
}

fn rel(rel: jk_trans_rules_ir::fact_ir::Rel) -> String {
    match rel {
        Rel::Ref(id) => format!("{FACT}::Rel::Ref({id})"),
        Rel::Scan(id) => format!("{FACT}::Rel::Scan({id})"),
        fixed => format!("{FACT}::Rel::{}", <&str>::from(fixed)),
    }
}

fn part(part: Part) -> String {
    format!("{FACT}::Part::{}", <&str>::from(part))
}

fn pick(pick: Pick) -> String {
    match pick {
        Pick::First => format!("{FACT}::Pick::First"),
        Pick::Last => format!("{FACT}::Pick::Last"),
        Pick::At(n) => format!("{FACT}::Pick::At({n})"),
        Pick::FromEnd(n) => format!("{FACT}::Pick::FromEnd({n})"),
        Pick::Before(n) => format!("{FACT}::Pick::Before({n})"),
        Pick::Back(n) => format!("{FACT}::Pick::Back({n})"),
    }
}

fn anchor(anchor: &Anchor) -> String {
    format!("{FACT}::Anchor {{ rel: {}, part: {}, pick: {} }}", rel(anchor.rel), part(anchor.part), pick(anchor.pick))
}

fn seq_mode(mode: SeqMode) -> String {
    format!("{FACT}::SeqMode::{}", <&str>::from(mode))
}

fn cond(found: &CondIR) -> String {
    table_emit::cond(found)
}

pub fn expr(found: &Expr) -> String {
    match found {
        Expr::Const(value) => format!("{FACT}::Expr::Const({value})"),
        Expr::Fact(id) => format!("{FACT}::Expr::Fact({id})"),
        Expr::Exists(at) => format!("{FACT}::Expr::Exists({})", rel(*at)),
        Expr::Kind { rel: at, mask } => {
            format!("{FACT}::Expr::Kind {{ rel: {}, mask: {FACT}::KindMask({}) }}", rel(*at), mask.0)
        }
        Expr::Empty { rel: at, part: of, empty } => {
            format!("{FACT}::Expr::Empty {{ rel: {}, part: {}, empty: {empty} }}", rel(*at), part(*of))
        }
        Expr::Tok { anchor: at, cond: found } => {
            format!("{FACT}::Expr::Tok {{ anchor: {}, cond: {} }}", anchor(at), cond(found))
        }
        Expr::TokGuard { anchor: at, guard } => {
            format!("{FACT}::Expr::TokGuard {{ anchor: {}, guard: {guard} }}", anchor(at))
        }
        Expr::Seq { rel: at, part: of, mode, conds, optional } => format!(
            "{FACT}::Expr::Seq {{ rel: {}, part: {}, mode: {}, conds: {}, optional: {optional} }}",
            rel(*at),
            part(*of),
            seq_mode(*mode),
            list(conds, cond)
        ),
        Expr::Any { rel: at, part: of, cond: found } => {
            format!("{FACT}::Expr::Any {{ rel: {}, part: {}, cond: {} }}", rel(*at), part(*of), cond(found))
        }
        Expr::SegNative { rel: at, native } => format!("{FACT}::Expr::SegNative {{ rel: {}, native: {native} }}", rel(*at)),
        Expr::EnumNative { rel: at, native } => format!("{FACT}::Expr::EnumNative {{ rel: {}, native: {native} }}", rel(*at)),
        Expr::Scan { scan } => format!("{FACT}::Expr::Scan {{ scan: {scan} }}"),
        Expr::SegOf(at) => format!("{FACT}::Expr::SegOf({})", rel(*at)),
        Expr::SegNone => format!("{FACT}::Expr::SegNone"),
        Expr::SegIf { cond, then, other } => {
            format!("{FACT}::Expr::SegIf {{ cond: &{}, then: &{}, other: &{} }}", expr(cond), expr(then), expr(other))
        }
        Expr::Not(inner) => format!("{FACT}::Expr::Not(&{})", expr(inner)),
        Expr::And(items) => format!("{FACT}::Expr::And({})", list(items, expr)),
        Expr::Or(items) => format!("{FACT}::Expr::Or({})", list(items, expr)),
    }
}

fn walk_rule(rule: &WalkRule) -> String {
    match rule {
        WalkRule::Stop(found) => format!("{FACT}::WalkRule::Stop({})", expr(found)),
        WalkRule::Skip { when, once } => format!("{FACT}::WalkRule::Skip {{ when: {}, once: {once} }}", expr(when)),
        WalkRule::Find(found) => format!("{FACT}::WalkRule::Find({})", expr(found)),
    }
}

fn tok_test(found: &TokTest) -> String {
    match found {
        TokTest::Cond(found) => format!("{FACT}::TokTest::Cond({})", cond(found)),
        TokTest::Guard(id) => format!("{FACT}::TokTest::Guard({id})"),
        TokTest::NotGuard(id) => format!("{FACT}::TokTest::NotGuard({id})"),
    }
}

fn tok_all(found: &TokAll) -> String {
    list(found, tok_test)
}

fn hit_seq(found: &HitSeq) -> String {
    format!("{FACT}::HitSeq {{ elems: {}, anchor: {} }}", list(found.elems, tok_all), found.anchor)
}

fn scan_result(result: &ScanResult) -> String {
    match result {
        ScanResult::First { rules, end } => {
            format!("{FACT}::ScanResult::First {{ rules: {}, end: {end} }}", list(rules, walk_rule))
        }
        ScanResult::Latest { hits, stop } => {
            format!("{FACT}::ScanResult::Latest {{ hits: {}, stop: {} }}", list(hits, hit_seq), list(stop, hit_seq))
        }
        ScanResult::Target { rules } => format!("{FACT}::ScanResult::Target {{ rules: {} }}", list(rules, walk_rule)),
    }
}

fn scan(found: &ScanDef) -> String {
    let limit = match found.limit {
        Some(limit) => format!("Some({limit})"),
        None => "None".to_owned(),
    };
    format!(
        "{FACT}::ScanDef {{ name: {:?}, scope: {FACT}::Scope::{:?}, dir: {FACT}::Dir::{}, from: {}, limit: {limit}, result: {} }}",
        found.name,
        found.scope,
        <&str>::from(found.dir),
        rel(found.from),
        scan_result(&found.result)
    )
}

fn fact_ty(ty: FactTy) -> String {
    match ty {
        FactTy::Bool => format!("{FACT}::FactTy::Bool"),
        FactTy::Enum(id) => format!("{FACT}::FactTy::Enum({id})"),
        FactTy::OptEnum(id) => format!("{FACT}::FactTy::OptEnum({id})"),
        FactTy::Seg => format!("{FACT}::FactTy::Seg"),
    }
}

fn emit_value_enum(out: &mut String, decl: &EnumDecl) {
    let path = &decl.path;
    let _ = writeln!(out, "impl FactEnum for {path} {{");
    let _ = writeln!(out, "    fn from_ordinal(ordinal: u8) -> Self {{\n        match ordinal {{");
    for (ordinal, variant) in decl.variants.iter().enumerate() {
        let _ = writeln!(out, "            {ordinal} => {path}::{variant},");
    }
    let _ = writeln!(out, "            _ => unreachable!(\"{} ordinal {{ordinal}}\"),\n        }}\n    }}\n", decl.name);
    let _ = writeln!(out, "    fn ordinal(self) -> u8 {{\n        match self {{");
    for (ordinal, variant) in decl.variants.iter().enumerate() {
        let _ = writeln!(out, "            {path}::{variant} => {ordinal},");
    }
    let _ = writeln!(out, "        }}\n    }}\n}}\n");
}

fn emit_native_encoders(out: &mut String, table: &FactTable) {
    let value_natives = table.natives.iter().filter(|native| native.kind == NativeKind::SegValue);
    for native in value_natives {
        let (value_type, encode) = match native.ty {
            FactTy::Enum(id) => (table.enums[usize::from(id)].path.clone(), ENCODE_PLAIN),
            FactTy::OptEnum(id) => (format!("Option<{}>", table.enums[usize::from(id)].path), ENCODE_OPTIONAL),
            FactTy::Bool | FactTy::Seg => unreachable!("value native {} returns {:?}", native.name, native.ty),
        };
        let name = &native.name;
        let _ = writeln!(out, "{ITEM_VISIBILITY} fn encode_{name}(value: {value_type}) -> u8 {{\n    {encode}\n}}\n");
    }
}

fn emit_enum(out: &mut String, name: &str, variants: &[String]) {
    emit_enum_when(out, name, variants, false);
}

fn emit_enum_when(out: &mut String, name: &str, variants: &[String], even_if_empty: bool) {
    if variants.is_empty() && !even_if_empty {
        return;
    }
    let _ = writeln!(out, "#[allow(dead_code)]\n{ENUM_DERIVES}\n{ITEM_VISIBILITY} enum {name} {{");
    for variant in variants {
        let _ = writeln!(out, "    {variant},");
    }
    let _ = writeln!(out, "}}\n");
    let _ = writeln!(out, "impl {name} {{\n    #[allow(dead_code)]\n    {ITEM_VISIBILITY} const ALL: [{name}; {}] = [", variants.len());
    for variant in variants {
        let _ = writeln!(out, "        {name}::{variant},");
    }
    let _ = writeln!(out, "    ];\n}}\n");
}

struct Handle {
    name: String,
    variant: String,
}

impl Handle {
    fn of(name: &str) -> Self {
        Handle { name: name.to_ascii_uppercase(), variant: camel_case(name) }
    }
}

fn fact_handles(table: &FactTable, ty_fits: impl Fn(FactTy) -> bool) -> Vec<Handle> {
    let readable = table.facts.iter().filter(|def| ty_fits(def.ty));
    readable.map(|def| Handle::of(def.name)).collect()
}

fn scan_handles(table: &FactTable, seg_valued: bool) -> Vec<Handle> {
    let readable = table.scans.iter();
    let readable = readable.filter(|def| def.is_seg_valued() == seg_valued);
    readable.map(|def| Handle::of(def.name)).collect()
}

fn emit_handles(out: &mut String, owner: &str, source: &str, handles: &[Handle]) {
    if handles.is_empty() {
        return;
    }
    let _ = writeln!(out, "#[allow(dead_code)]\nimpl {owner} {{");
    for Handle { name, variant } in handles {
        let item = format!("{ITEM_VISIBILITY} const {name}: Self = Self::new({source}::{variant});");
        let _ = writeln!(out, "    {item}");
    }
    let _ = writeln!(out, "}}\n");
}

fn emit_fact_handles(out: &mut String, table: &FactTable) {
    emit_handles(out, "BoolFact", "ContextFact", &fact_handles(table, |ty| ty == FactTy::Bool));
    emit_handles(out, "SegFact", "ContextFact", &fact_handles(table, |ty| ty == FactTy::Seg));
    for (index, decl) in table.enums.iter().enumerate() {
        let is_decl = |id: u16| usize::from(id) == index;
        let values = fact_handles(table, |ty| matches!(ty, FactTy::Enum(id) if is_decl(id)));
        emit_handles(out, &format!("EnumFact<{}>", decl.path), "ContextFact", &values);
        let optionals = fact_handles(table, |ty| matches!(ty, FactTy::OptEnum(id) if is_decl(id)));
        emit_handles(out, &format!("OptFact<{}>", decl.path), "ContextFact", &optionals);
    }
    emit_handles(out, "BoolScan", "ContextScan", &scan_handles(table, false));
    emit_handles(out, "SegScan", "ContextScan", &scan_handles(table, true));
}

fn check_rel(table: &FactTable, rel: Rel) {
    match rel {
        Rel::Ref(id) => {
            assert!(table.facts.get(usize::from(id)).is_some_and(|def| def.ty == FactTy::Seg), "ref fact index {id}")
        }
        Rel::Scan(id) => {
            assert!(table.scans.get(usize::from(id)).is_some_and(|def| def.is_seg_valued()), "ref scan index {id}")
        }
        _ => {}
    }
}

fn expr_rel(found: &Expr) -> Option<Rel> {
    match found {
        Expr::SegOf(at)
        | Expr::Exists(at)
        | Expr::Kind { rel: at, .. }
        | Expr::Empty { rel: at, .. }
        | Expr::Seq { rel: at, .. }
        | Expr::Any { rel: at, .. }
        | Expr::SegNative { rel: at, .. }
        | Expr::EnumNative { rel: at, .. } => Some(*at),
        Expr::Tok { anchor, .. } | Expr::TokGuard { anchor, .. } => Some(anchor.rel),
        _ => None,
    }
}

fn reading_natives<'t>(table: &'t FactTable) -> Vec<&'t NativeDecl> {
    let of_kind = |kind: NativeKind| table.natives.iter().filter(move |native| native.kind == kind);
    READING_FAMILIES.iter().flat_map(|family| of_kind(family.kind)).collect()
}

fn read_key(read: &NativeRead) -> (u8, usize) {
    match read {
        NativeRead::Fact(id) => (0, usize::from(*id)),
        NativeRead::Scan(id) => (1, usize::from(*id)),
    }
}

fn canonical_reads(native: &NativeDecl) -> Vec<NativeRead> {
    let mut reads = native.reads.clone();
    reads.sort_by_key(read_key);
    reads.dedup();
    reads
}

fn read_name<'t>(table: &'t FactTable, read: &NativeRead) -> &'t str {
    match read {
        NativeRead::Fact(id) => table.facts[usize::from(*id)].name,
        NativeRead::Scan(id) => table.scans[usize::from(*id)].name,
    }
}

fn read_stem(table: &FactTable, read: &NativeRead) -> String {
    let kind = match read {
        NativeRead::Fact(_) => "Fact",
        NativeRead::Scan(_) => "Scan",
    };
    format!("{}{kind}", camel_case(read_name(table, read)))
}

fn set_stem(table: &FactTable, reads: &[NativeRead]) -> String {
    reads.iter().map(|read| read_stem(table, read)).collect()
}

fn read_sets(table: &FactTable) -> Vec<Vec<NativeRead>> {
    let mut sets: Vec<Vec<NativeRead>> = Vec::new();
    for native in reading_natives(table).into_iter().filter(|native| !native.reads.is_empty()) {
        let reads = canonical_reads(native);
        if !sets.contains(&reads) {
            sets.push(reads);
        }
    }
    sets
}

fn access(result: &str, method: &str, owner: &str, handle: &str) -> (String, String) {
    (result.to_owned(), format!("self.env.{method}({owner}::{handle}, at)"))
}

fn fact_access(table: &FactTable, id: usize) -> (String, String) {
    let def = &table.facts[id];
    let handle = Handle::of(def.name).name;
    let path_of = |decl: EnumId| table.enums[usize::from(decl)].path.as_str();
    match def.ty {
        FactTy::Bool => access("bool", "evaluate_fact", "BoolFact", &handle),
        FactTy::Seg => access(SEG_TARGET, "evaluate_seg_fact", "SegFact", &handle),
        FactTy::Enum(decl) => {
            let owner = format!("EnumFact::<{}>", path_of(decl));
            access(path_of(decl), "evaluate_enum_fact", &owner, &handle)
        }
        FactTy::OptEnum(decl) => {
            let owner = format!("OptFact::<{}>", path_of(decl));
            let result = format!("Option<{}>", path_of(decl));
            access(&result, "evaluate_optional_fact", &owner, &handle)
        }
    }
}

fn scan_access(table: &FactTable, id: usize) -> (String, String) {
    let def = &table.scans[id];
    let handle = Handle::of(def.name).name;
    if def.is_seg_valued() {
        access(SEG_TARGET, "evaluate_seg_scan", "SegScan", &handle)
    } else {
        access("bool", "evaluate_scan", "BoolScan", &handle)
    }
}

fn read_access(table: &FactTable, read: &NativeRead) -> (String, String) {
    match read {
        NativeRead::Fact(id) => fact_access(table, usize::from(*id)),
        NativeRead::Scan(id) => scan_access(table, usize::from(*id)),
    }
}

fn emit_read_capabilities(out: &mut String, table: &FactTable) {
    for reads in read_sets(table) {
        let stem = set_stem(table, &reads);
        let _ = writeln!(out, "#[allow(dead_code)]\n{ITEM_VISIBILITY} enum {stem}Set {{}}\n");
        let reads_type = format!("{CAPABILITY}<'env, 'a, {stem}Set>");
        let alias = format!("{ITEM_VISIBILITY} type {stem}Reads<'env, 'a> = {reads_type};");
        let _ = writeln!(out, "#[allow(dead_code)]\n{alias}\n");
        let _ = writeln!(out, "#[allow(dead_code)]\nimpl {stem}Reads<'_, '_> {{");
        let mut named: Vec<&str> = Vec::new();
        for read in &reads {
            let name = read_name(table, read);
            assert!(!named.contains(&name), "native read set {stem} names {name} twice");
            named.push(name);
            let (result, call) = read_access(table, read);
            let signature = format!("{ITEM_VISIBILITY} fn {name}(&self, at: usize) -> {result}");
            let _ = writeln!(out, "    {signature} {{\n        {call}\n    }}");
        }
        let _ = writeln!(out, "}}\n");
    }
}

fn emit_reading_family(out: &mut String, table: &FactTable, family: &ReadingFamily) {
    let ReadingFamily { kind, trait_name, dispatch, native_enum, result } = family;
    let reads_something = |native: &&NativeDecl| native.kind == *kind && !native.reads.is_empty();
    let natives: Vec<&NativeDecl> = table.natives.iter().filter(reads_something).collect();
    let _ = writeln!(out, "#[allow(dead_code)]\n{ITEM_VISIBILITY} trait {trait_name} {{");
    for native in &natives {
        let stem = set_stem(table, &canonical_reads(native));
        let reads = format!("reads: &{stem}Reads<'_, '_>");
        let _ = writeln!(out, "    fn {}({reads}, at: usize) -> {result};", native.name);
    }
    let _ = writeln!(out, "}}\n");
    let params = format!("native: {native_enum}, env: &FactEnv, at: usize");
    let signature = format!("fn {dispatch}<B: {trait_name}>({params}) -> Option<{result}>");
    let _ = writeln!(out, "#[allow(dead_code)]\n{ITEM_VISIBILITY} {signature} {{");
    if natives.is_empty() {
        let _ = writeln!(out, "    let _ = (native, env, at);\n    None");
    } else {
        let _ = writeln!(out, "    match native {{");
        for native in &natives {
            let variant = camel_case(&native.name);
            let body = format!("Some(B::{}(&{CAPABILITY}::new(env), at))", native.name);
            let _ = writeln!(out, "        {native_enum}::{variant} => {body},");
        }
        let _ = writeln!(out, "        _ => None,\n    }}");
    }
    let _ = writeln!(out, "}}\n");
}

fn emit_reading_natives(out: &mut String, table: &FactTable) {
    emit_read_capabilities(out, table);
    for family in &READING_FAMILIES {
        emit_reading_family(out, table, family);
    }
}

fn native_read_item(read: &NativeRead) -> String {
    match read {
        NativeRead::Fact(id) => format!("{FACT_IR_PATH}::NativeRead::Fact({id})"),
        NativeRead::Scan(id) => format!("{FACT_IR_PATH}::NativeRead::Scan({id})"),
    }
}

fn emit_native_reads(out: &mut String, table: &FactTable) {
    let natives = reading_natives(table);
    let _ = writeln!(
        out,
        "#[allow(dead_code)]\n{ITEM_VISIBILITY} static CONTEXT_NATIVE_READS: [{FACT_IR_PATH}::NativeReads<'static>; {}] = [",
        natives.len()
    );
    for native in natives {
        let reads: Vec<String> = native.reads.iter().map(native_read_item).collect();
        let _ = writeln!(out, "    {FACT_IR_PATH}::NativeReads {{ name: {:?}, reads: &[{}] }},", native.name, reads.join(", "));
    }
    let _ = writeln!(out, "];\n");
}

fn check_native_reads(table: &FactTable) {
    for native in table.natives.iter().filter(|native| native.kind == NativeKind::TokGuard) {
        assert!(native.reads.is_empty(), "token guard {} has no environment", native.name);
    }
    for read in table.natives.iter().flat_map(|native| &native.reads) {
        match read {
            NativeRead::Fact(id) => assert!(usize::from(*id) < table.facts.len(), "native read fact index {id}"),
            NativeRead::Scan(id) => assert!(usize::from(*id) < table.scans.len(), "native read scan index {id}"),
        }
    }
}

fn check_indexes(table: &FactTable) {
    check_native_reads(table);
    let count = |kind: NativeKind| table.natives.iter().filter(|native| native.kind == kind).count();
    let (segs, values, toks) = (count(NativeKind::SegFact), count(NativeKind::SegValue), count(NativeKind::TokGuard));
    let mut expressions: Vec<&Expr> = table.facts.iter().map(|def| &def.expr).collect();
    for scan in &table.scans {
        if let ScanResult::First { rules, .. } | ScanResult::Target { rules } = scan.result {
            for rule in rules {
                match rule {
                    WalkRule::Stop(found) | WalkRule::Find(found) => expressions.push(found),
                    WalkRule::Skip { when, .. } => expressions.push(when),
                }
            }
        }
        check_rel(table, scan.from);
    }
    for scan in &table.scans {
        if let ScanResult::Latest { hits, stop } = scan.result {
            let tests = hits.iter().chain(stop.iter()).flat_map(|hit| hit.elems.iter()).flat_map(|all| all.iter());
            for test in tests {
                if let TokTest::Guard(guard) | TokTest::NotGuard(guard) = test {
                    assert!(usize::from(*guard) < toks, "token guard index {guard}");
                }
            }
        }
    }
    let mut pending = expressions;
    while let Some(found) = pending.pop() {
        if let Some(at) = expr_rel(found) {
            check_rel(table, at);
        }
        match found {
            Expr::SegIf { cond, then, other } => pending.extend([*cond, *then, *other]),
            Expr::Fact(id) => assert!(usize::from(*id) < table.facts.len(), "fact index {id}"),
            Expr::Scan { scan } => assert!(usize::from(*scan) < table.scans.len(), "scan index {scan}"),
            Expr::SegNative { native, .. } => assert!(usize::from(*native) < segs, "seg native index {native}"),
            Expr::EnumNative { native, .. } => assert!(usize::from(*native) < values, "enum native index {native}"),
            Expr::TokGuard { guard, .. } => assert!(usize::from(*guard) < toks, "token guard index {guard}"),
            Expr::Not(inner) => pending.push(inner),
            Expr::And(items) | Expr::Or(items) => pending.extend(items.iter()),
            _ => {}
        }
    }
}

fn seg_slots(table: &FactTable) -> (Vec<String>, Vec<String>, usize) {
    let mut next = 0usize;
    let mut slots = |seg_valued: Vec<bool>| -> Vec<String> {
        seg_valued
            .into_iter()
            .map(|seg| {
                if seg {
                    next += 1;
                    (next - 1).to_string()
                } else {
                    NO_SEG_SLOT.to_owned()
                }
            })
            .collect()
    };
    let fact_slots = slots(table.facts.iter().map(|def| def.ty == FactTy::Seg).collect());
    let scan_slots = slots(table.scans.iter().map(|def| def.is_seg_valued()).collect());
    (fact_slots, scan_slots, next)
}

fn emit_seg_slot_data(out: &mut String, table: &FactTable) {
    let (fact_slots, scan_slots, next) = seg_slots(table);
    let _ = writeln!(out, "#[allow(dead_code)]\n{DATA_VISIBILITY} const CONTEXT_SEG_SLOT_COUNT: usize = {next};");
    let _ = writeln!(out, "#[allow(dead_code)]\n{DATA_VISIBILITY} static CONTEXT_SEG_FACT_SLOTS: [u16; {}] = [{}];", fact_slots.len(), fact_slots.join(", "));
    let _ = writeln!(out, "#[allow(dead_code)]\n{DATA_VISIBILITY} static CONTEXT_SEG_SCAN_SLOTS: [u16; {}] = [{}];\n", scan_slots.len(), scan_slots.join(", "));
}

fn native_reads_word(table: &FactTable, native: &NativeDecl) -> String {
    let word = |read: &NativeRead| match read {
        NativeRead::Fact(id) => format!(" reads fact {}", table.facts[usize::from(*id)].name),
        NativeRead::Scan(id) => format!(" reads scan {}", table.scans[usize::from(*id)].name),
    };
    native.reads.iter().map(word).collect()
}

fn fact_ty_word(table: &FactTable, ty: FactTy) -> String {
    match ty {
        FactTy::Bool => "bool".to_owned(),
        FactTy::Seg => "seg".to_owned(),
        FactTy::Enum(id) => format!("enum {}", table.enums[usize::from(id)].name),
        FactTy::OptEnum(id) => format!("optional {}", table.enums[usize::from(id)].name),
    }
}

pub fn context_signature(table: &FactTable) -> Vec<String> {
    let facts = table
        .facts
        .iter()
        .map(|def| format!("fact {} {} {}", def.name, def.scope.word(), fact_ty_word(table, def.ty)));
    let scans = table.scans.iter().map(|def| {
        let result = if def.is_seg_valued() { "seg" } else { "bool" };
        format!("scan {} {} {result}", def.name, def.scope.word())
    });
    let natives = table
        .natives
        .iter()
        .map(|native| {
            format!("native {:?} {} {}{}", native.kind, native.name, fact_ty_word(table, native.ty), native_reads_word(table, native))
        });
    let enums = table.enums.iter().map(|decl| format!("enum {} {} {}", decl.name, decl.path, decl.variants.join(" ")));
    facts.chain(scans).chain(natives).chain(enums).collect()
}

fn data_imports(body: &str) -> String {
    DATA_IMPORTS
        .iter()
        .filter(|(alias, _)| uses_alias(body, alias))
        .map(|(alias, path)| format!("use {path} as {alias};\n"))
        .collect()
}

fn uses_alias(body: &str, alias: &str) -> bool {
    let path = format!("{alias}::");
    body.match_indices(&path).any(|(at, _)| !body[..at].ends_with(is_name_char))
}

pub fn emit_context_facts(table: &FactTable) -> RustSplit {
    check_indexes(table);
    let names = |kind: NativeKind| -> Vec<String> {
        table.natives.iter().filter(|native| native.kind == kind).map(|native| camel_case(&native.name)).collect()
    };
    let mut skeleton = String::new();
    emit_enum(&mut skeleton, "ContextFact", &table.facts.iter().map(|def| camel_case(def.name)).collect::<Vec<_>>());
    emit_enum(&mut skeleton, "ContextScan", &table.scans.iter().map(|def| camel_case(def.name)).collect::<Vec<_>>());
    emit_enum(&mut skeleton, "ContextSegNative", &names(NativeKind::SegFact));
    emit_enum_when(&mut skeleton, "ContextEnumNative", &names(NativeKind::SegValue), true);
    emit_enum(&mut skeleton, "ContextTokGuard", &names(NativeKind::TokGuard));
    emit_native_reads(&mut skeleton, table);
    emit_reading_natives(&mut skeleton, table);
    for decl in &table.enums {
        emit_value_enum(&mut skeleton, decl);
    }
    emit_native_encoders(&mut skeleton, table);
    emit_fact_handles(&mut skeleton, table);
    let _ = writeln!(skeleton, "#[allow(dead_code)]\n{ITEM_VISIBILITY} const CONTEXT_NO_SEG_SLOT: u16 = {NO_SEG_SLOT};");
    let _ = writeln!(skeleton, "#[allow(dead_code)]\n{ITEM_VISIBILITY} const CONTEXT_KIND_NAMES: [&str; {}] = {:?};", jk_trans_rules_ir::fact_ir::KIND_NAMES.len(), jk_trans_rules_ir::fact_ir::KIND_NAMES);
    let mut data = String::new();
    emit_seg_slot_data(&mut data, table);
    let _ = writeln!(data, "#[allow(dead_code)]\n{DATA_VISIBILITY} static CONTEXT_FACTS: [{FACT}::FactDef<'static>; {}] = [", table.facts.len());
    for def in &table.facts {
        let _ = writeln!(
            data,
            "    {FACT}::FactDef {{ name: {:?}, scope: {FACT}::Scope::{:?}, ty: {}, expr: {} }},",
            def.name,
            def.scope,
            fact_ty(def.ty),
            expr(&def.expr)
        );
    }
    let _ = writeln!(data, "];\n");
    let _ = writeln!(data, "#[allow(dead_code)]\n{DATA_VISIBILITY} static CONTEXT_SCANS: [{FACT}::ScanDef<'static>; {}] = [", table.scans.len());
    for def in &table.scans {
        let _ = writeln!(data, "    {},", scan(def));
    }
    let _ = writeln!(data, "];");
    let imports = data_imports(&data);
    RustSplit { skeleton, data: format!("{imports}\n{data}") }
}
