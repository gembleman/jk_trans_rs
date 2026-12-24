use std::collections::HashMap;

use jk_trans_rules_ir::generate_ir::{
    Arm, ArgValue, Branch, BridgeArg, Cond, FrameElem, FramesAlt, FramesMatch, Leave, Outcome, Param, PayloadPat,
    RegisterArg, Row, StemExpr, Subject, Suffix, Table, TableCall, TenseArg, TextExpr,
};
use jk_trans_rules_ir::generate_schema::{EnumValue, ParamKind};

use crate::rust_ident::{self, EmittedNames};
use crate::rust_text::{RustSplit, list, option_text, text};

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

fn subject(subject: &Subject) -> String {
    match subject {
        Subject::Param(index) => format!("{IR}::Subject::Param({index})"),
        Subject::StemKind => format!("{IR}::Subject::StemKind"),
        Subject::StemKoreanKind => format!("{IR}::Subject::StemKoreanKind"),
        Subject::StemHumble => format!("{IR}::Subject::StemHumble"),
        Subject::TypedSplitNext => format!("{IR}::Subject::TypedSplitNext"),
        Subject::Tense => format!("{IR}::Subject::Tense"),
        Subject::Register => format!("{IR}::Subject::Register"),
    }
}

fn cond(cond: &Cond) -> String {
    match cond {
        Cond::Flag(flag) => format!("{IR}::Cond::Flag({SCHEMA}::TypedFlag::{flag:?})"),
        Cond::Past => format!("{IR}::Cond::Past"),
        Cond::NegatedPerfect => format!("{IR}::Cond::NegatedPerfect"),
        Cond::Is { subject: of, value } => {
            format!("{IR}::Cond::Is {{ subject: {}, value: {} }}", subject(of), enum_value(value))
        }
        Cond::In { subject: of, values } => {
            format!("{IR}::Cond::In {{ subject: {}, values: {} }}", subject(of), list(values, enum_value))
        }
        Cond::Bool(index) => format!("{IR}::Cond::Bool({index})"),
        Cond::Const(value) => format!("{IR}::Cond::Const({value})"),
        Cond::TextIs { param, text: found } => {
            format!("{IR}::Cond::TextIs {{ param: {param}, text: {} }}", text(found))
        }
        Cond::TextEnds { param, text: found } => {
            format!("{IR}::Cond::TextEnds {{ param: {param}, text: {} }}", text(found))
        }
        Cond::TextEndsClass { param, class } => {
            format!("{IR}::Cond::TextEndsClass {{ param: {param}, class: {} }}", text(class))
        }
        Cond::TextStarts { param, text: found } => {
            format!("{IR}::Cond::TextStarts {{ param: {param}, text: {} }}", text(found))
        }
        Cond::StemIs(pred) => format!("{IR}::Cond::StemIs({SCHEMA}::StemPred::{pred:?})"),
        Cond::FoldedIs(pred) => format!("{IR}::Cond::FoldedIs({SCHEMA}::StemPred::{pred:?})"),
        Cond::FixedTextIs { elem, text: found } => {
            format!("{IR}::Cond::FixedTextIs {{ elem: {elem}, text: {} }}", text(found))
        }
        Cond::Starts { param, elems } => {
            format!("{IR}::Cond::Starts {{ param: {param}, elems: {} }}", list(elems, elem))
        }
        Cond::Not(inner) => format!("{IR}::Cond::Not(&{})", self::cond(inner)),
        Cond::And(items) => format!("{IR}::Cond::And({})", list(items, self::cond)),
        Cond::Or(items) => format!("{IR}::Cond::Or({})", list(items, self::cond)),
    }
}

fn branch<T>(branch: &Branch<T>, side: impl Fn(&T) -> String) -> String {
    format!(
        "&{IR}::Branch {{ cond: {}, then: {}, otherwise: {} }}",
        cond(&branch.cond),
        side(&branch.then),
        side(&branch.otherwise)
    )
}

fn stem(stem: &StemExpr) -> String {
    match stem {
        StemExpr::Stem => format!("{IR}::StemExpr::Stem"),
        StemExpr::Folded => format!("{IR}::StemExpr::Folded"),
        StemExpr::PastStem => format!("{IR}::StemExpr::PastStem"),
        StemExpr::NegatedCopula => format!("{IR}::StemExpr::NegatedCopula"),
        StemExpr::CopulaPast(param) => format!("{IR}::StemExpr::CopulaPast({param})"),
        StemExpr::If(inner) => format!("{IR}::StemExpr::If({})", branch(inner, self::stem)),
    }
}

fn suffix(suffix: &Suffix) -> String {
    match suffix {
        Suffix::Literal(literal) => format!("{IR}::Suffix::Literal({})", text(literal)),
        Suffix::FixedText(elem) => format!("{IR}::Suffix::FixedText({elem})"),
    }
}

fn option_suffix(found: &Option<Suffix>) -> String {
    match found {
        Some(found) => format!("Some({})", suffix(found)),
        None => "None".to_string(),
    }
}

fn arg_value(value: &ArgValue, indexes: &TableIndexes) -> String {
    match value {
        ArgValue::Frame(elem) => format!("{IR}::ArgValue::Frame({elem})"),
        ArgValue::Payload { elem, kind } => {
            format!("{IR}::ArgValue::Payload {{ elem: {elem}, kind: {SCHEMA}::EnumKind::{} }}", kind.name())
        }
        ArgValue::Param(index) => format!("{IR}::ArgValue::Param({index})"),
        ArgValue::Tail => format!("{IR}::ArgValue::Tail"),
        ArgValue::Bool(found) => format!("{IR}::ArgValue::Bool({})", cond(found)),
        ArgValue::Enum(value) => format!("{IR}::ArgValue::Enum({})", enum_value(value)),
        ArgValue::Text(expr) => format!("{IR}::ArgValue::Text({})", text_expr(expr, indexes)),
    }
}

type TableIndexes<'a> = HashMap<&'a str, usize>;

fn table_index(indexes: &TableIndexes, name: &str) -> usize {
    *indexes.get(name).expect("the loader checked that every called table exists")
}

fn table_call(call: &TableCall, indexes: &TableIndexes) -> String {
    let stem_override = match &call.stem {
        Some(found) => format!("Some({})", stem(found)),
        None => "None".to_string(),
    };
    let args = list(call.args, |arg| {
        format!("{IR}::CallArg {{ param: {}, value: {} }}", text(arg.param), arg_value(&arg.value, indexes))
    });
    format!(
        "&{IR}::TableCall {{ origin: {}, table: {}, index: {}, stem: {stem_override}, tense: {}, \
         register: {}, args: {args} }}",
        origin(&call.origin),
        text(call.table),
        table_index(indexes, call.table),
        tense_arg(&call.tense),
        register_arg(&call.register)
    )
}

fn text_expr(expr: &TextExpr, indexes: &TableIndexes) -> String {
    match expr {
        TextExpr::Literal(literal) => format!("{IR}::TextExpr::Literal({})", text(literal)),
        TextExpr::Space => format!("{IR}::TextExpr::Space"),
        TextExpr::FixedText(elem) => format!("{IR}::TextExpr::FixedText({elem})"),
        TextExpr::TextParam(index) => format!("{IR}::TextExpr::TextParam({index})"),
        TextExpr::Josa { base, with_coda, without_coda } => format!(
            "{IR}::TextExpr::Josa {{ base: &{}, with_coda: {}, without_coda: {} }}",
            text_expr(base, indexes),
            text(with_coda),
            text(without_coda)
        ),
        TextExpr::WordTail { frames } => format!("{IR}::TextExpr::WordTail {{ frames: {} }}", leave(frames)),
        TextExpr::Concat(parts) => format!("{IR}::TextExpr::Concat({})", list(parts, |part| text_expr(part, indexes))),
        TextExpr::Op { op, stem: of, suffix } => format!(
            "{IR}::TextExpr::Op {{ op: {SCHEMA}::TextOp::{op:?}, stem: {}, suffix: {} }}",
            stem(of),
            option_suffix(suffix)
        ),
        TextExpr::DeclarativePlainText(of) => format!("{IR}::TextExpr::DeclarativePlainText({})", stem(of)),
        TextExpr::Adnominal { stem: of, tense } => {
            format!("{IR}::TextExpr::Adnominal {{ stem: {}, tense: {} }}", stem(of), tense_arg(tense))
        }
        TextExpr::QuotativeDeclarativePlain(of) => {
            format!("{IR}::TextExpr::QuotativeDeclarativePlain({})", stem(of))
        }
        TextExpr::EmbeddedQuestion { stem: of, prospective } => format!(
            "{IR}::TextExpr::EmbeddedQuestion {{ stem: {}, prospective: {prospective} }}",
            stem(of)
        ),
        TextExpr::JosaRo(inner) => format!("{IR}::TextExpr::JosaRo(&{})", text_expr(inner, indexes)),
        TextExpr::Call(call) => format!("{IR}::TextExpr::Call({})", table_call(call, indexes)),
        TextExpr::ReplaceEnd { text: inner, from, to } => format!(
            "{IR}::TextExpr::ReplaceEnd {{ text: &{}, from: {}, to: {} }}",
            text_expr(inner, indexes),
            text(from),
            text(to)
        ),
        TextExpr::If(inner) => {
            format!("{IR}::TextExpr::If({})", branch(inner, |side| text_expr(side, indexes)))
        }
    }
}

fn arm(arm: &Arm, indexes: &TableIndexes) -> String {
    let cond = match &arm.cond {
        Some(found) => format!("Some({})", self::cond(found)),
        None => "None".to_string(),
    };
    format!(
        "{IR}::Arm {{ registers: {}, cond: {cond}, text: {} }}",
        list(arm.registers, enum_value),
        text_expr(&arm.text, indexes)
    )
}

fn leave(leave: &Leave) -> String {
    match leave {
        Leave::Param(index) => format!("{IR}::Leave::Param({index})"),
        Leave::Tail => format!("{IR}::Leave::Tail"),
        Leave::Consumed => format!("{IR}::Leave::Consumed"),
    }
}

fn outcome(outcome: &Outcome, indexes: &TableIndexes) -> String {
    match outcome {
        Outcome::Emit { text, leave: after } => {
            format!("{IR}::Outcome::Emit {{ text: {}, leave: {} }}", text_expr(text, indexes), leave(after))
        }
        Outcome::Text(found) => format!("{IR}::Outcome::Text({})", text_expr(found, indexes)),
        Outcome::Select(arms) => {
            format!("{IR}::Outcome::Select({})", list(arms, |found| arm(found, indexes)))
        }
        Outcome::Bridge { function, args } => format!(
            "{IR}::Outcome::Bridge {{ function: {SCHEMA}::Bridge::{function:?}, args: {} }}",
            list(args, |found| bridge_arg(found, indexes))
        ),
        Outcome::Delegate(call) => format!("{IR}::Outcome::Delegate({})", table_call(call, indexes)),
        Outcome::Fail => format!("{IR}::Outcome::Fail"),
    }
}

fn bridge_arg(arg: &BridgeArg, indexes: &TableIndexes) -> String {
    match arg {
        BridgeArg::Frames(after) => format!("{IR}::BridgeArg::Frames({})", leave(after)),
        BridgeArg::Text(found) => format!("{IR}::BridgeArg::Text({})", text_expr(found, indexes)),
        BridgeArg::Tense(tense) => format!("{IR}::BridgeArg::Tense({})", tense_arg(tense)),
        BridgeArg::Register(register) => {
            format!("{IR}::BridgeArg::Register({})", register_arg(register))
        }
    }
}

fn tense_arg(tense: &TenseArg) -> String {
    match tense {
        TenseArg::Context => format!("{IR}::TenseArg::Context"),
        TenseArg::Fixed(fixed) => format!("{IR}::TenseArg::Fixed({SCHEMA}::Tense::{fixed:?})"),
    }
}

fn register_arg(register: &RegisterArg) -> String {
    match register {
        RegisterArg::Context => format!("{IR}::RegisterArg::Context"),
        RegisterArg::Fixed(fixed) => format!("{IR}::RegisterArg::Fixed({SCHEMA}::Register::{fixed:?})"),
    }
}

fn origin(origin: &jk_trans_rules_ir::generate_ir::Origin) -> String {
    format!(
        "{IR}::Origin {{ file: {}, line: {}, column: {} }}",
        text(origin.file),
        origin.line,
        origin.column
    )
}

fn frames_alt(alt: &FramesAlt) -> String {
    format!("{IR}::FramesAlt {{ elems: {}, tail: {} }}", list(alt.elems, elem), option_text(alt.tail))
}

fn frames(frames: &FramesMatch) -> String {
    format!("{IR}::FramesMatch {{ param: {}, alts: {} }}", frames.param, list(frames.alts, frames_alt))
}

fn row(row: &Row, indexes: &TableIndexes) -> String {
    let matched = match &row.frames {
        Some(found) => format!("Some({})", frames(found)),
        None => "None".to_string(),
    };
    format!(
        "{IR}::Row {{\n        id: {},\n        origin: {},\n        frames: {matched},\n        guards: {},\n        outcome: {},\n    }}",
        text(row.id),
        origin(&row.origin),
        list(row.guards, cond),
        outcome(&row.outcome, indexes)
    )
}

fn param(param: &Param) -> String {
    let kind = match param.kind {
        ParamKind::Frames => format!("{SCHEMA}::ParamKind::Frames"),
        ParamKind::Frame => format!("{SCHEMA}::ParamKind::Frame"),
        ParamKind::Bool => format!("{SCHEMA}::ParamKind::Bool"),
        ParamKind::Text => format!("{SCHEMA}::ParamKind::Text"),
        ParamKind::Enum(kind) => format!("{SCHEMA}::ParamKind::Enum({SCHEMA}::EnumKind::{})", kind.name()),
    };
    format!("{IR}::Param {{ name: {}, kind: {kind} }}", text(param.name))
}

fn table(table: &Table, indexes: &TableIndexes) -> String {
    let rows: Vec<String> = table.rows.iter().map(|found| format!("    {}", row(found, indexes))).collect();
    format!(
        "{IR}::Table {{\n    name: {},\n    origin: {},\n    context: {IR}::Context::{:?},\n    params: {},\n    returns: {IR}::Returns::{:?},\n    entry: {},\n    rows: &[\n{}\n    ],\n}}",
        text(table.name),
        origin(&table.origin),
        table.context,
        list(table.params, param),
        table.returns,
        table.entry,
        rows.join(",\n")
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

pub fn rust_source(tables: &[Table]) -> RustSplit {
    let mut data = format!(
        "use jk_trans_rules_ir::generate_ir as {IR};\nuse jk_trans_rules_ir::generate_schema as {SCHEMA};\n\npub static {TABLES_STATIC}: &[{IR}::Table] = &[\n"
    );
    let indexes: TableIndexes = tables.iter().enumerate().map(|(index, found)| (found.name, index)).collect();
    for found in tables {
        data.push_str(&table(found, &indexes));
        data.push_str(",\n");
    }
    data.push_str("];\n");
    let mut skeleton = SKELETON_PRELUDE.to_owned();
    for (index, found) in entry_tables(tables) {
        let EntryNames { constant, .. } = entry_names(found.name);
        skeleton.push_str(&format!("pub const {constant}: usize = {index};\n"));
    }
    for (_, found) in entry_tables(tables) {
        skeleton.push('\n');
        skeleton.push_str(&entry_items(found));
    }
    RustSplit { skeleton, data }
}
