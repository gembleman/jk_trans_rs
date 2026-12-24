use super::{INDEXES_STATIC, SCHEMA, TABLES_STATIC};
use crate::rust_ident::{self, EmittedNames, SHAPE_COLUMN_COUNT_CONST};
use jk_trans_rules_ir::bindings::{FIXED_TAIL_CATEGORY_COLUMN, FIXED_TAIL_FORM_COLUMN, TableBinding, TailRowBinding};
use jk_trans_rules_ir::chain_ir::TailFamily;
use jk_trans_rules_ir::generate_schema::{EnumKind, EnumValue};
use jk_trans_rules_ir::table_ir::{CellShape, ColumnRole, ResultType, TableCaps};
use std::collections::HashSet;

pub(super) struct ShapedTable<'a> {
    pub(super) shape: &'a str,
    pub(super) binding: &'a TableBinding,
}

const COLUMN: &str = "column";
const COLUMN_HANDLE: &str = "ShapeColumn";
const COLUMN_ROLE: &str = "ColumnRole";
const TWO_PHASE_SHAPE: &str = "jk_trans_rules_ir::table_ref::TwoPhaseShape";
const TWO_PHASE_INPUTS: &str = "TwoPhaseInputs";
const PHASED_INPUT: &str = "PhasedIn";
const MARKED_INPUT: &str = "Marked";
const OWN_LIFETIME: &str = "'a";
const ANONYMOUS_LIFETIME: &str = "'_";
const NAMED_TAIL_ROW_HANDLE: &str = "NamedTailRow";
const MEANING_MODULE: &str = "meaning";
const EXACT_KEYED: &str = "crate::transfer::table_eval::ExactKeyed";

pub(super) const SKELETON_PRELUDE: &str = "use crate::transfer::table_eval::columns as column;\nuse column::ColumnIn;\nuse crate::transfer::table_eval::handle::{ShapeColumn, TableRef};\nuse jk_trans_rules_ir::table_ir::{ColumnRole, result_kind};\nuse jk_trans_rules_ir::table_ref::{Shape, col};\n\n";
const PRELUDE_NAMES: [&str; 7] =
    [COLUMN, "ColumnIn", COLUMN_ROLE, "result_kind", "Shape", COLUMN_HANDLE, "TableRef"];
const PRELUDE_ORIGIN: &str = "name imported by SKELETON_PRELUDE";
const TAIL_FAMILY_MODULE: &str = "tail_family";
const FAMILY_TABLE_HANDLE: &str = "FamilyTable";
const CHAIN_IR: &str = "jk_trans_rules_ir::chain_ir";
const SCHEMA_IR: &str = "jk_trans_rules_ir::generate_schema";
const MARKER_MODULE: &str = "col";
const FIXED_MODULES: [&str; 2] = ["col", TAIL_FAMILY_MODULE];
const FIXED_MODULE_ORIGIN: &str = "fixed module";
const GENERATED_STATICS: [&str; 2] = [TABLES_STATIC, INDEXES_STATIC];
const GENERATED_STATIC_ORIGIN: &str = "static value of the generated data";
const STD_PRELUDE_NAMES: [&str; 2] = ["Option", "FnOnce"];
const STD_PRELUDE_ORIGIN: &str = "std prelude name used without a path";
const TAIL_MODULE_IMPORTS: [&str; 1] = [NAMED_TAIL_ROW_HANDLE];
const TAIL_MODULE_IMPORT_ORIGIN: &str = "name imported by the tail row module";
const EXTERN_CRATE_ROOTS: [&str; 1] = ["jk_trans_rules_ir"];
const EXTERN_CRATE_ORIGIN: &str = "crate name used as the first path segment";

pub(super) fn skeleton_names() -> EmittedNames {
    let mut names = EmittedNames::new();
    names.reserve(&PRELUDE_NAMES, PRELUDE_ORIGIN);
    names.reserve(&STD_PRELUDE_NAMES, STD_PRELUDE_ORIGIN);
    names.reserve(&TAIL_MODULE_IMPORTS, TAIL_MODULE_IMPORT_ORIGIN);
    names.reserve(&EXTERN_CRATE_ROOTS, EXTERN_CRATE_ORIGIN);
    names.reserve(&FIXED_MODULES, FIXED_MODULE_ORIGIN);
    names.reserve(&GENERATED_STATICS, GENERATED_STATIC_ORIGIN);
    names
}

fn tokens_input_type(caps: TableCaps) -> String {
    let plain = if caps.gaps { "TokensWithGapsIn" } else { "TokensIn" };
    if caps.marks {
        format!("{MARKED_INPUT}<{OWN_LIFETIME}, {COLUMN}::{plain}<{OWN_LIFETIME}>>")
    } else {
        format!("{plain}<{OWN_LIFETIME}>")
    }
}

fn input_type(shape: CellShape, caps: TableCaps) -> Option<String> {
    let plain = |name: &str| Some(format!("{name}<{OWN_LIFETIME}>"));
    match shape {
        CellShape::PrefixTokens | CellShape::WholeTokens => Some(tokens_input_type(caps)),
        CellShape::Tokens => plain("ChainIn"),
        CellShape::SurfaceRun | CellShape::Surface => plain("RunIn"),
        CellShape::Token => plain("TokenIn"),
        CellShape::OptionalToken { .. } => None,
        CellShape::Frames => plain("FramesIn"),
        CellShape::Enum(kind) => Some(format!("EnumIn<{OWN_LIFETIME}, {SCHEMA_IR}::{}>", kind.name())),
        CellShape::DerivedEnum { kind, .. } => {
            Some(format!("EnumAfterIn<{OWN_LIFETIME}, {SCHEMA_IR}::{}>", kind.name()))
        }
        CellShape::Facts(kind) => {
            Some(format!("FactsIn<{OWN_LIFETIME}, {SCHEMA_IR}::{}>", kind.name()))
        }
        CellShape::Lexeme => plain("LexemeIn"),
        CellShape::TextKey(_) => plain("TextIn"),
    }
}

fn column_kind(shape: CellShape) -> String {
    let marker = |name: &str| format!("{MARKER_MODULE}::{name}");
    match shape {
        CellShape::PrefixTokens => marker("PrefixTokens"),
        CellShape::WholeTokens => marker("WholeTokens"),
        CellShape::Tokens => marker("Tokens"),
        CellShape::SurfaceRun => marker("SurfaceRun"),
        CellShape::Surface => marker("Surface"),
        CellShape::Token => marker("Token"),
        CellShape::OptionalToken { .. } => marker("OptionalToken"),
        CellShape::Frames => marker("Frames"),
        CellShape::Lexeme => marker("Lexeme"),
        CellShape::Enum(kind) => format!("{}<{SCHEMA_IR}::{}>", marker("Enum"), kind.name()),
        CellShape::DerivedEnum { kind, .. } => format!("{}<{SCHEMA_IR}::{}>", marker("DerivedEnum"), kind.name()),
        CellShape::Facts(kind) => format!("{}<{SCHEMA_IR}::{}>", marker("Facts"), kind.name()),
        CellShape::TextKey(mode) => format!("{}<{}>", marker("Text"), marker(&format!("{mode:?}"))),
    }
}

pub(super) fn handle_const(table: &ShapedTable, index: usize) -> Result<String, String> {
    let handle = rust_ident::handle_name(&table.binding.id)?;
    let shape = rust_ident::type_name(table.shape)?;
    Ok(format!("#[allow(dead_code)]\npub const {handle}: TableRef<{shape}> = TableRef::new({index});\n"))
}

fn enum_kind_of(table: &ShapedTable, column: usize) -> Result<EnumKind, String> {
    match table.binding.columns.get(column).map(|found| found.shape) {
        Some(CellShape::Enum(kind)) => Ok(kind),
        _ => Err(format!("column {column} of tail table `{}` is not an enum", table.binding.id)),
    }
}

fn meaning_const(
    row_const: &str,
    row: &TailRowBinding,
    category: EnumKind,
    form: EnumKind,
) -> String {
    let forms: Vec<String> = row.forms.iter().map(|value| format!("{SCHEMA}::{}::{}", form.name(), value.name())).collect();
    format!(
        "        pub const {row_const}: ({SCHEMA}::{}, &[{SCHEMA}::{}]) = ({SCHEMA}::{}::{}, &[{}]);\n",
        category.name(),
        form.name(),
        category.name(),
        row.category.name(),
        forms.join(", ")
    )
}

fn pair_entries(row: &TailRowBinding, category: EnumKind, form: EnumKind) -> String {
    let entry = |value: &EnumValue| {
        format!(
            "        ({SCHEMA}::{}::{}, {SCHEMA}::{}::{}),\n",
            category.name(),
            row.category.name(),
            form.name(),
            value.name()
        )
    };
    row.forms.iter().map(entry).collect()
}

pub(super) fn tail_row_module(table: &ShapedTable) -> Result<String, String> {
    let table_ref = rust_ident::handle_name(&table.binding.id)?;
    let shape = rust_ident::type_name(table.shape)?;
    let category = enum_kind_of(table, FIXED_TAIL_CATEGORY_COLUMN)?;
    let form = enum_kind_of(table, FIXED_TAIL_FORM_COLUMN)?;
    let mut module = format!(
        "#[allow(dead_code)]\npub mod {} {{\n    use super::{shape};\n    use crate::transfer::table_eval::handle::{NAMED_TAIL_ROW_HANDLE};\n    use jk_trans_rules_ir::generate_schema as {SCHEMA};\n\n",
        rust_ident::module_name(&table.binding.id)?
    );
    let mut pairs = String::new();
    let mut meanings = format!("    pub mod {MEANING_MODULE} {{\n        use super::{SCHEMA};\n\n");
    for (index, row) in table.binding.tail_rows.iter().enumerate() {
        let row_const = rust_ident::tail_row_const_name(&row.id)?;
        module.push_str(&format!(
            "    pub const {row_const}: {NAMED_TAIL_ROW_HANDLE}<{shape}> = {NAMED_TAIL_ROW_HANDLE}::new(super::{table_ref}, {index});\n"
        ));
        pairs.push_str(&pair_entries(row, category, form));
        meanings.push_str(&meaning_const(&row_const, row, category, form));
    }
    meanings.push_str("    }\n");
    module.push_str(&format!(
        "    pub const {}: &[({SCHEMA}::{}, {SCHEMA}::{})] = &[\n{pairs}    ];\n",
        rust_ident::TAIL_PAIRS_CONST,
        category.name(),
        form.name()
    ));
    module.push_str(&meanings);
    module.push_str("}\n");
    Ok(module)
}

fn family_table<'t>(tables: &'t [ShapedTable<'t>], family: TailFamily) -> Result<&'t ShapedTable<'t>, String> {
    let table_id = family.table_id();
    let found = tables.iter().find(|table| table.binding.id == table_id);
    let table = found.ok_or_else(|| format!("table `{table_id}` of tail family {} does not exist", family.name()))?;
    if table.binding.result != ResultType::FixedTail {
        return Err(format!("result type of table `{table_id}` of tail family {} is not FixedTail", family.name()));
    }
    Ok(table)
}

pub(super) fn tail_family_module(tables: &[ShapedTable], place: &dyn Fn(&str) -> String) -> Result<String, String> {
    let mut module = format!(
        "#[allow(dead_code)]\npub mod {TAIL_FAMILY_MODULE} {{\n    use crate::transfer::table_eval::handle::{FAMILY_TABLE_HANDLE};\n\n"
    );
    for family in TailFamily::ALL {
        let found = family_table(tables, family);
        let table = found.map_err(|reason| format!("{}: {reason}", place(family.table_id())))?;
        module.push_str(&format!(
            "    pub const {}: {FAMILY_TABLE_HANDLE}<{CHAIN_IR}::{}, super::{}> = {FAMILY_TABLE_HANDLE}::new(super::{});\n",
            rust_ident::family_const_name(family.name())?,
            rust_ident::type_name(family.marker())?,
            rust_ident::type_name(table.shape)?,
            rust_ident::handle_name(&table.binding.id)?
        ));
    }
    module.push_str("}\n");
    Ok(module)
}

fn plain_field(text: String) -> String {
    text
}

fn optional_field(text: String) -> String {
    format!("Option<{text}>")
}

#[derive(Clone, Copy)]
enum Phase {
    Whole,
    Choose,
    Require,
}

fn in_phase(confirmed_later: bool, phase: Phase) -> bool {
    match phase {
        Phase::Whole => true,
        Phase::Choose => !confirmed_later,
        Phase::Require => confirmed_later,
    }
}

struct InputColumn {
    field: String,
    kind: Option<String>,
    confirmed_later: bool,
}

impl InputColumn {
    fn holds_input_in(&self, phase: Phase) -> bool {
        self.kind.is_some() && in_phase(self.confirmed_later, phase)
    }

    fn field_line(&self, phase: Phase, wrap: fn(String) -> String) -> Option<String> {
        let kind = self.kind.as_ref().filter(|_| in_phase(self.confirmed_later, phase))?;
        Some(format!("    pub {}: {},\n", self.field, wrap(format!("{COLUMN}::{kind}"))))
    }

    fn input_read(&self, owners: &[(Phase, &str)]) -> String {
        match owners.iter().find(|(phase, _)| self.holds_input_in(*phase)) {
            Some((_, owner)) => format!("{owner}.{}.input()", self.field),
            None => format!("{COLUMN}::ColumnInput::Derived"),
        }
    }

    fn probe_read(&self) -> String {
        match self.kind {
            Some(_) => format!("self.{}.as_ref().map(|field| field.input())", self.field),
            None => "None".to_owned(),
        }
    }
}

fn input_columns(binding: &TableBinding) -> Result<Vec<InputColumn>, String> {
    binding
        .columns
        .iter()
        .map(|column| {
            Ok(InputColumn {
                field: rust_ident::field_name(&column.name)?,
                kind: input_type(column.shape, binding.caps),
                confirmed_later: column.role == ColumnRole::Require
                    && !matches!(column.shape, CellShape::DerivedEnum { .. }),
            })
        })
        .collect()
}

fn struct_fields(columns: &[InputColumn], phase: Phase, wrap: fn(String) -> String) -> String {
    columns.iter().filter_map(|column| column.field_line(phase, wrap)).collect()
}

fn input_reads(columns: &[InputColumn], owners: &[(Phase, &str)]) -> String {
    let reads: Vec<String> = columns.iter().map(|column| column.input_read(owners)).collect();
    reads.join(", ")
}

struct InputItems {
    structs: String,
    input_type: String,
    impls: String,
}

fn whole_inputs(columns: &[InputColumn], types: &rust_ident::ShapeTypes) -> InputItems {
    let input = &types.input;
    let fields = struct_fields(columns, Phase::Whole, plain_field);
    let reads = input_reads(columns, &[(Phase::Whole, "self")]);
    InputItems {
        structs: format!("#[allow(dead_code)]\npub struct {input}<'a> {{\n{fields}}}\n\n"),
        input_type: format!("{input}<'a>"),
        impls: format!(
            "impl<'a> {COLUMN}::ShapeInputs for {input}<'a> {{\n    fn with_columns<'s, R>(&'s self, read: impl FnOnce(&{COLUMN}::Columns<'s, '_>) -> R) -> R {{\n        read(&{COLUMN}::Columns::new(&[{reads}]))\n    }}\n}}\n\n"
        ),
    }
}

struct PhaseStruct {
    name: String,
    fields: String,
}

impl PhaseStruct {
    fn of(name: &str, columns: &[InputColumn], phase: Phase) -> PhaseStruct {
        PhaseStruct { name: name.to_owned(), fields: struct_fields(columns, phase, plain_field) }
    }

    fn named(&self, lifetime: &str) -> String {
        if self.fields.is_empty() {
            self.name.clone()
        } else {
            format!("{}<{lifetime}>", self.name)
        }
    }

    fn declaration(&self) -> String {
        format!("#[allow(dead_code)]\npub struct {} {{\n{}}}\n\n", self.named(OWN_LIFETIME), self.fields)
    }
}

fn phased_inputs(columns: &[InputColumn], types: &rust_ident::ShapeTypes) -> InputItems {
    let shape = &types.shape;
    let choose = PhaseStruct::of(&types.choose_input, columns, Phase::Choose);
    let require = PhaseStruct::of(&types.require_input, columns, Phase::Require);
    let choose_reads = input_reads(columns, &[(Phase::Choose, "choose")]);
    let both_reads = input_reads(columns, &[(Phase::Choose, "choose"), (Phase::Require, "require")]);
    let choose_param = choose.named(ANONYMOUS_LIFETIME);
    let require_param = require.named(ANONYMOUS_LIFETIME);
    let shape_impl = [
        format!("impl {TWO_PHASE_SHAPE} for {shape} {{"),
        format!("    type Choose<'a> = {};", choose.named(OWN_LIFETIME)),
        format!("    type Require<'a> = {};", require.named(OWN_LIFETIME)),
        "}\n\n".to_owned(),
    ];
    let reader_return = format!("read: impl FnOnce(&{COLUMN}::Columns<'s, '_>) -> R,\n    ) -> R {{");
    let inputs_impl = [
        format!("impl {COLUMN}::{TWO_PHASE_INPUTS} for {shape} {{"),
        "    fn with_choose<'s, R>(".to_owned(),
        format!("        choose: &'s {choose_param},"),
        format!("        {reader_return}"),
        format!("        read(&{COLUMN}::Columns::new(&[{choose_reads}]))"),
        "    }\n".to_owned(),
        "    fn with_both<'s, R>(".to_owned(),
        format!("        choose: &'s {choose_param},"),
        format!("        require: &'s {require_param},"),
        format!("        {reader_return}"),
        format!("        read(&{COLUMN}::Columns::new(&[{both_reads}]))"),
        "    }".to_owned(),
        "}\n\n".to_owned(),
    ];
    InputItems {
        structs: format!("{}{}", choose.declaration(), require.declaration()),
        input_type: format!("{COLUMN}::{PHASED_INPUT}<'a, {shape}>"),
        impls: format!("{}{}", shape_impl.join("\n"), inputs_impl.join("\n")),
    }
}

fn exact_keyed_impl(binding: &TableBinding, shape: &str) -> String {
    let exact = match binding.columns.as_slice() {
        [key] => matches!((key.role, key.shape), (ColumnRole::Key, CellShape::Surface)),
        _ => false,
    };
    if exact { format!("impl {EXACT_KEYED} for {shape} {{}}\n\n") } else { String::new() }
}

fn shape_items(table: &ShapedTable) -> Result<String, String> {
    let binding = table.binding;
    let count = binding.columns.len();
    let columns = input_columns(binding)?;
    let types = rust_ident::shape_types(table.shape)?;
    let two_phase = columns.iter().any(|column| column.holds_input_in(Phase::Require));
    let inputs = if two_phase { phased_inputs(&columns, &types) } else { whole_inputs(&columns, &types) };
    let probed: Vec<String> = columns.iter().map(InputColumn::probe_read).collect();
    let (shape, shape_probe, result) = (&types.shape, &types.probe, binding.result);
    let InputItems { structs, input_type, impls } = inputs;
    let exact_keyed = exact_keyed_impl(binding, shape);
    Ok(format!(
        "#[allow(dead_code)]\npub enum {shape} {{}}\n\n{structs}#[allow(dead_code)]\npub struct {shape_probe}<'a> {{\n{}}}\n\nimpl Shape for {shape} {{\n    const {SHAPE_COLUMN_COUNT_CONST}: usize = {count};\n    type In<'a> = {input_type};\n    type Probe<'a> = {shape_probe}<'a>;\n    type Result = result_kind::{result:?};\n}}\n\n{exact_keyed}{impls}impl<'a> {COLUMN}::ShapeProbe<{shape}, {count}> for {shape_probe}<'a> {{\n    fn prepare<'p>(&'p self) -> {COLUMN}::ProbeColumns<'p, {shape}, {count}> {{\n        {COLUMN}::ProbeColumns::of([{}])\n    }}\n}}\n",
        struct_fields(&columns, Phase::Whole, optional_field),
        probed.join(", ")
    ))
}

fn column_consts(table: &ShapedTable) -> Result<String, String> {
    let shape = rust_ident::type_name(table.shape)?;
    let consts: String = table
        .binding
        .columns
        .iter()
        .enumerate()
        .map(|(index, column)| {
            let name = rust_ident::column_const_name(&column.name)?;
            let role = column.role;
            let kind = column_kind(column.shape);
            Ok(format!(
                "    pub const {name}: {COLUMN_HANDLE}<{shape}, {kind}> = {COLUMN_HANDLE}::new({index}, {COLUMN_ROLE}::{role:?});\n"
            ))
        })
        .collect::<Result<_, String>>()?;
    Ok(format!("\n#[allow(dead_code)]\nimpl {shape} {{\n{consts}}}\n"))
}

pub(super) fn shape_section(tables: &[ShapedTable]) -> Result<String, String> {
    let mut emitted: HashSet<&str> = HashSet::new();
    let mut section = String::new();
    for table in tables {
        if emitted.insert(table.shape) {
            section.push('\n');
            section.push_str(&shape_items(table)?);
            section.push_str(&column_consts(table)?);
        }
    }
    Ok(section)
}
