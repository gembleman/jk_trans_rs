use jk_trans_rules_ir::generate_ir::{FrameElem, Param, PayloadPat, Table};
use jk_trans_rules_ir::generate_schema::{EnumValue, ParamKind};

use crate::rust_ident::{self, EmittedNames};
use crate::rust_text::{list, option_text, text};

const TABLES_STATIC: &str = "GENERATE_TABLES";
const IR: &str = "ir";
const SCHEMA: &str = "schema";
const ENTRY: &str = "entry";
const INPUT_SUFFIX: &str = "In";
const FRAME_TYPE_PATH: &str = "crate::transfer::ir::Frame";
const FRAMES_LIFETIME: &str = "'f";
const TEXT_LIFETIME: &str = "'s";
const SKELETON_PRELUDE: &str = "use crate::transfer::generate_entry as entry;\nuse jk_trans_rules_ir::generate_schema as schema;\n\n";
const PRELUDE_NAMES: [&str; 2] = [ENTRY, SCHEMA];
const PRELUDE_ORIGIN: &str = "name imported by SKELETON_PRELUDE";
const TABLES_STATIC_ORIGIN: &str = "static value of the generated data";

pub fn enum_value(value: &EnumValue) -> String {
    format!("{SCHEMA}::EnumValue::new({SCHEMA}::EnumKind::{}, {})", value.kind.name(), value.index)
}

fn payload(pat: &PayloadPat) -> String {
    match pat {
        PayloadPat::Any => format!("{IR}::PayloadPat::Any"),
        PayloadPat::Absent => format!("{IR}::PayloadPat::Absent"),
        PayloadPat::Enum(values) => format!("{IR}::PayloadPat::Enum({})", list(values, enum_value)),
        PayloadPat::Str(texts) => format!("{IR}::PayloadPat::Str({})", list(texts, |value| text(value))),
    }
}

pub fn elem(elem: &FrameElem) -> String {
    format!(
        "{IR}::FrameElem {{ bind: {}, tag: {SCHEMA}::FrameTag::{}, payload: {} }}",
        option_text(elem.bind),
        elem.tag.name(),
        list(elem.payload, payload)
    )
}

struct EntryNames {
    constant: String,
    input: String,
}

fn entry_names(table_name: &str) -> EntryNames {
    let words: String = table_name
        .split('_')
        .filter(|word| !word.is_empty())
        .map(|word| word.chars().next().map(|first| first.to_ascii_uppercase().to_string() + &word[1..]).unwrap_or_default())
        .collect();
    EntryNames { constant: table_name.to_uppercase(), input: format!("{words}{INPUT_SUFFIX}") }
}

pub(crate) fn skeleton_names() -> EmittedNames {
    let mut names = EmittedNames::new();
    names.reserve(&PRELUDE_NAMES, PRELUDE_ORIGIN);
    names.reserve(&[TABLES_STATIC], TABLES_STATIC_ORIGIN);
    names
}

pub(crate) fn claim_entry_names(names: &mut EmittedNames, table: &Table) -> Result<(), String> {
    let place = format!("{}:{}", table.origin.file, table.origin.line);
    for param in table.params {
        let named = |reason: String| format!("argument name of table `{}`: {reason}", table.name);
        rust_ident::field_name(param.name).map_err(named)?;
    }
    let EntryNames { constant, input } = entry_names(table.name);
    names.claim(&constant, format!("entry constant of table `{}` ({place})", table.name))?;
    names.claim(&input, format!("input type of table `{}` ({place})", table.name))
}

fn borrows_frames(kind: ParamKind) -> bool {
    matches!(kind, ParamKind::Frames | ParamKind::Frame)
}

fn borrows_text(kind: ParamKind) -> bool {
    matches!(kind, ParamKind::Text)
}

fn borrowed_lifetimes(table: &Table) -> Vec<&'static str> {
    let uses = |borrows: fn(ParamKind) -> bool| table.params.iter().any(|param| borrows(param.kind));
    [(FRAMES_LIFETIME, uses(borrows_frames)), (TEXT_LIFETIME, uses(borrows_text))]
        .into_iter()
        .filter_map(|(lifetime, used)| used.then_some(lifetime))
        .collect()
}

fn field_type(kind: ParamKind) -> String {
    match kind {
        ParamKind::Frames => format!("&{FRAMES_LIFETIME} [{FRAME_TYPE_PATH}]"),
        ParamKind::Frame => format!("&{FRAMES_LIFETIME} {FRAME_TYPE_PATH}"),
        ParamKind::Bool => "bool".to_owned(),
        ParamKind::Text => format!("&{TEXT_LIFETIME} str"),
        ParamKind::Enum(kind) => format!("{SCHEMA}::{}", kind.name()),
    }
}

fn arg_expr(param: &Param) -> String {
    let field = format!("self.{}", param.name);
    match param.kind {
        ParamKind::Frames => format!("{ENTRY}::Arg::Frames({field})"),
        ParamKind::Frame => format!("{ENTRY}::Arg::Frames(std::slice::from_ref({field}))"),
        ParamKind::Bool => format!("{ENTRY}::Arg::Bool({field})"),
        ParamKind::Text => format!("{ENTRY}::Arg::Text(std::borrow::Cow::Borrowed({field}))"),
        ParamKind::Enum(_) => format!("{ENTRY}::Arg::Enum({SCHEMA}::EnumValue::of({field}))"),
    }
}

fn entry_items(table: &Table) -> String {
    let EntryNames { constant, input: name } = entry_names(table.name);
    let lifetimes = borrowed_lifetimes(table);
    let generics = if lifetimes.is_empty() { String::new() } else { format!("<{}>", lifetimes.join(", ")) };
    let subject = format!("{name}{generics}");
    let fields: String = table
        .params
        .iter()
        .map(|param| format!("    pub {}: {},\n", param.name, field_type(param.kind)))
        .collect();
    let args: Vec<String> = table.params.iter().map(arg_expr).collect();
    let marker = format!("{:?}Entry", table.context);
    format!(
        "pub struct {name}{generics} {{\n{fields}}}\n\nimpl<{FRAMES_LIFETIME}, {TEXT_LIFETIME}> {ENTRY}::EntryIn<{FRAMES_LIFETIME}, {TEXT_LIFETIME}> for {subject} {{\n    const TABLE: usize = {constant};\n    type Args = [{ENTRY}::Arg<{FRAMES_LIFETIME}, {TEXT_LIFETIME}>; {}];\n\n    fn args(self) -> Self::Args {{\n        [{}]\n    }}\n}}\n\nimpl<{FRAMES_LIFETIME}, {TEXT_LIFETIME}> {ENTRY}::{marker}<{FRAMES_LIFETIME}, {TEXT_LIFETIME}> for {subject} {{}}\n",
        table.params.len(),
        args.join(", ")
    )
}

fn entry_tables<'t, 'a>(tables: &'t [Table<'a>]) -> impl Iterator<Item = (usize, &'t Table<'a>)> {
    tables.iter().enumerate().filter(|(_, found)| found.entry)
}

pub fn rust_source(tables: &[Table]) -> String {
    let mut skeleton = SKELETON_PRELUDE.to_owned();
    for (index, found) in entry_tables(tables) {
        let EntryNames { constant, .. } = entry_names(found.name);
        skeleton.push_str(&format!("pub const {constant}: usize = {index};\n"));
    }
    for (_, found) in entry_tables(tables) {
        skeleton.push('\n');
        skeleton.push_str(&entry_items(found));
    }
    skeleton
}
