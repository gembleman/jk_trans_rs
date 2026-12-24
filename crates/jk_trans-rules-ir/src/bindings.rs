use std::collections::BTreeSet;

use crate::chain_ir::ChainGroup;
use crate::class_ir::ClassProgram;
use crate::generate_ir::{ENTRY_KEYWORD, Table};
use crate::generate_schema::EnumValue;
use crate::table_ir::{CellIR, CellShape, ColumnIR, ColumnRole, ResultType, RowIR, TableCaps, TableIR};
use crate::text_ir::{TableRoleIR, TextTableIR};

const CLASS_TAG: &str = "class";
const TABLE_TAG: &str = "table";
const TAIL_ROW_TAG: &str = "tail-row";
const CHAIN_TAG: &str = "chain";
const CONTEXT_TAG: &str = "context";
const TEXT_TAG: &str = "text";
const GENERATE_TAG: &str = "generate";
const GUARD_TAG: &str = "guard";
const BAKED_TAG: &str = "baked";
const BINDINGS_STATIC: &str = "BINDINGS";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Bindings {
    lines: Vec<String>,
}

pub enum Difference<'a> {
    Line { index: usize, compiled: &'a str, loaded: &'a str },
    Count { compiled: usize, loaded: usize },
}

fn tagged<'a>(tag: &'static str, names: impl Iterator<Item = &'a str>) -> impl Iterator<Item = String> {
    names.map(move |name| format!("{tag} {name}"))
}

fn role_word(role: &TableRoleIR<'_>) -> &'static str {
    match role {
        TableRoleIR::Top { .. } => "top",
        TableRoleIR::Part => "part",
    }
}

pub const FIXED_TAIL_CATEGORY_COLUMN: usize = 0;
pub const FIXED_TAIL_FORM_COLUMN: usize = 1;
const FIXED_TAIL_ROW_INVARIANT: &str = "lowering admits only an enum category and enum forms in a FixedTail row";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnBinding {
    pub name: String,
    pub role: ColumnRole,
    pub shape: CellShape,
}

impl ColumnBinding {
    fn of(column: &ColumnIR<'_>) -> ColumnBinding {
        ColumnBinding { name: column.name.to_owned(), role: column.role, shape: column.shape }
    }

    fn text(&self) -> String {
        format!("{} {}: {:?}", self.role.keyword(), self.name, self.shape)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TailRowBinding {
    pub id: String,
    pub category: EnumValue,
    pub forms: Vec<EnumValue>,
}

impl TailRowBinding {
    fn of(row: &RowIR<'_>) -> TailRowBinding {
        let cells = (row.cells.get(FIXED_TAIL_CATEGORY_COLUMN), row.cells.get(FIXED_TAIL_FORM_COLUMN));
        let (Some(CellIR::Enum([category])), Some(CellIR::Enum(forms))) = cells else {
            panic!("{FIXED_TAIL_ROW_INVARIANT}: {}", row.id);
        };
        TailRowBinding { id: row.id.to_owned(), category: *category, forms: forms.to_vec() }
    }

    fn line(&self, table: &str, index: usize) -> String {
        let forms: Vec<&str> = self.forms.iter().map(|form| form.name()).collect();
        format!("{TAIL_ROW_TAG} {table} {index} {} {} {}", self.id, self.category.name(), forms.join(" "))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableBinding {
    pub id: String,
    pub caps: TableCaps,
    pub columns: Vec<ColumnBinding>,
    pub result: ResultType,
    pub tail_rows: Vec<TailRowBinding>,
}

impl TableBinding {
    pub fn of(table: &TableIR<'_>) -> TableBinding {
        let columns = table.columns.iter().map(ColumnBinding::of).collect();
        let tail_rows = if table.is_fixed_tail() { table.rows.iter().map(TailRowBinding::of).collect() } else { Vec::new() };
        TableBinding { id: table.id.to_owned(), caps: table.caps, columns, result: table.result_type, tail_rows }
    }

    pub fn same_shape(&self, other: &TableBinding) -> bool {
        self.caps == other.caps && self.result == other.result && self.columns == other.columns
    }

    pub fn shape_text(&self) -> String {
        let caps: String = self.caps.words().map(|word| format!("{word} ")).collect();
        let columns: Vec<String> = self.columns.iter().map(ColumnBinding::text).collect();
        format!("{caps}({}) -> {:?}", columns.join(", "), self.result)
    }

    fn table_line(&self) -> String {
        format!("{TABLE_TAG} {} {}", self.id, self.shape_text())
    }

    pub fn lines(&self) -> Vec<String> {
        let row_lines = self.tail_rows.iter().enumerate().map(|(index, row)| row.line(&self.id, index));
        std::iter::once(self.table_line()).chain(row_lines).collect()
    }
}

fn table_lines(table: &TableIR<'_>) -> Vec<String> {
    TableBinding::of(table).lines()
}

fn generate_line(table: &Table<'_>) -> String {
    let params: Vec<String> = table.params.iter().map(|param| format!("{}: {}", param.name, param.kind.name())).collect();
    let entry = if table.entry { format!(" {ENTRY_KEYWORD}") } else { String::new() };
    format!(
        "{GENERATE_TAG} {} {}{entry} ({}) -> {}",
        table.name,
        table.context.keyword(),
        params.join(", "),
        table.returns.keyword()
    )
}

impl Bindings {
    pub fn new(lines: Vec<String>) -> Bindings {
        Bindings { lines }
    }

    pub fn of_texts(lines: &[&str]) -> Bindings {
        Bindings { lines: lines.iter().map(|line| (*line).to_owned()).collect() }
    }

    pub fn of_rules(
        classes: &ClassProgram,
        tables: &[TableIR<'_>],
        chain: &[ChainGroup<'_>],
        context: &[String],
        text: &[TextTableIR<'_>],
        generate: &[Table<'_>],
    ) -> Bindings {
        let classes = tagged(CLASS_TAG, classes.classes.iter().map(|class| class.name.as_str()));
        let tables = tables.iter().flat_map(table_lines);
        let chain = tagged(CHAIN_TAG, chain.iter().map(|group| group.id));
        let context = tagged(CONTEXT_TAG, context.iter().map(String::as_str));
        let text = text.iter().map(|table| format!("{TEXT_TAG} {} ({})", table.id, role_word(&table.role)));
        let generate = generate.iter().map(generate_line);
        let lines = classes.chain(tables).chain(chain).chain(context).chain(text).chain(generate);
        Bindings { lines: lines.collect() }
    }

    pub fn of_tables(tables: &[TableIR<'_>]) -> Bindings {
        Bindings { lines: tables.iter().flat_map(table_lines).collect() }
    }

    pub fn of_guards<S: AsRef<str>>(guards: &[S]) -> Bindings {
        Bindings { lines: tagged(GUARD_TAG, guards.iter().map(|guard| guard.as_ref())).collect() }
    }

    pub fn of_baked(files: &[(String, u64)]) -> Bindings {
        Bindings { lines: files.iter().map(|(path, hash)| format!("{BAKED_TAG} {path} {hash}")).collect() }
    }

    pub fn only_tables(&self) -> Bindings {
        let is_table = |line: &&String| matches!(line.split(' ').next(), Some(TABLE_TAG | TAIL_ROW_TAG));
        Bindings { lines: self.lines.iter().filter(is_table).cloned().collect() }
    }

    pub fn only_baked(&self) -> Bindings {
        let is_baked = |line: &&String| line.split(' ').next() == Some(BAKED_TAG);
        Bindings { lines: self.lines.iter().filter(is_baked).cloned().collect() }
    }

    pub fn without_baked(&self) -> Bindings {
        let is_baked = |line: &&String| line.split(' ').next() == Some(BAKED_TAG);
        Bindings { lines: self.lines.iter().filter(|line| !is_baked(line)).cloned().collect() }
    }

    pub fn with_lines_of(mut self, other: Bindings) -> Bindings {
        self.lines.extend(other.lines);
        self
    }

    pub fn baked_paths_differing<'a>(&'a self, loaded: &'a Bindings) -> Vec<&'a str> {
        let unmatched = |from: &'a Bindings, to: &'a Bindings| {
            from.lines
                .iter()
                .filter(|line| !to.lines.contains(line))
                .filter_map(|line| line.split(' ').nth(1))
                .collect::<Vec<&str>>()
        };
        let paths: BTreeSet<&str> = unmatched(self, loaded).into_iter().chain(unmatched(loaded, self)).collect();
        paths.into_iter().collect()
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn rust_source(&self) -> String {
        format!("pub(crate) static {BINDINGS_STATIC}: &[&str] = &{:?};\n", self.lines)
    }

    pub fn first_difference<'a>(&'a self, loaded: &'a Bindings) -> Option<Difference<'a>> {
        if self == loaded {
            return None;
        }
        let differing = self.lines.iter().zip(&loaded.lines).position(|(left, right)| left != right);
        Some(match differing {
            Some(index) => Difference::Line {
                index,
                compiled: &self.lines[index],
                loaded: &loaded.lines[index],
            },
            None => Difference::Count { compiled: self.lines.len(), loaded: loaded.lines.len() },
        })
    }

    pub fn first_missing_from(&self, catalogue: &Bindings) -> Option<&str> {
        self.lines.iter().find(|line| !catalogue.lines.contains(line)).map(String::as_str)
    }
}
