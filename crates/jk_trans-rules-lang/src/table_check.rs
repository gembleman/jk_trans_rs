use jk_trans_rules_ir::generate_schema::{
    DetachedAfter, DetachedFlag, DetachedHost, DetachedReading, EnumValue, MergeStart, SchemaEnum,
};
use jk_trans_rules_ir::table_ir::{
    BoundaryMark, CellIR, CellShape, ColumnIR, DetachedTail, ResultIR, ResultType, RowIR, SelectPolicy, StepIR,
    TailForms,
};
use crate::table_rules::{FIXED_TAIL_CATEGORY_COLUMN, FIXED_TAIL_FORM_COLUMN};
use std::collections::HashMap;

const NO_FORMS: TailForms = TailForms { with_coda: "", without_coda: "", predicate: "", plain: "" };
const FIXED_TAIL_ENUM_COLUMNS: [(usize, &str); 2] =
    [(FIXED_TAIL_CATEGORY_COLUMN, "first column (category)"), (FIXED_TAIL_FORM_COLUMN, "second column (form)")];
const MERGE_START_COLUMN: &str = "start";
const MERGE_RUN_COLUMN: &str = "run";
const START_LAST_TOKEN: usize = 1;
const START_LAST_TWO_TOKENS: usize = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blame {
    Head,
    Cells,
    Result,
}

#[derive(Debug)]
pub struct Fault {
    pub blame: Blame,
    pub message: String,
}

fn head_fault(message: String) -> Fault {
    Fault { blame: Blame::Head, message }
}

fn cells_fault(message: String) -> Fault {
    Fault { blame: Blame::Cells, message }
}

fn result_fault(message: String) -> Fault {
    Fault { blame: Blame::Result, message }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum ReadingClass {
    Plain,
    Late,
    Nominalizer,
}

impl ReadingClass {
    fn of(reading: DetachedReading) -> ReadingClass {
        match reading {
            DetachedReading::Main | DetachedReading::LastResort => ReadingClass::Plain,
            DetachedReading::Late => ReadingClass::Late,
            DetachedReading::Nominalizer => ReadingClass::Nominalizer,
        }
    }
}

type ClaimKey<'s> = (&'s str, &'static str, ReadingClass);

struct DetachedColumns {
    tail: usize,
    reading: usize,
    after: usize,
    hosts: usize,
    flags: usize,
}

pub struct DetachedChecker<'s> {
    columns: DetachedColumns,
    claimed: HashMap<ClaimKey<'s>, &'s str>,
}

pub struct FixedTailChecker<'s> {
    claimed: HashMap<(u8, u8), &'s str>,
}

pub struct ConstructionMergeChecker {
    table: String,
    start: usize,
    run: usize,
}

pub enum RowChecker<'s> {
    Unchecked,
    Detached(DetachedChecker<'s>),
    FixedTail(FixedTailChecker<'s>),
    ConstructionMerge(ConstructionMergeChecker),
}

fn fixed_tail_pair<'r>(row: &'r RowIR) -> Result<(EnumValue, &'r [EnumValue]), Fault> {
    let category = match row.cells.get(FIXED_TAIL_CATEGORY_COLUMN) {
        Some(CellIR::Enum([category])) => *category,
        _ => return Err(cells_fault("the first cell (category) of a FixedTail row is one enum value".to_string())),
    };
    match row.cells.get(FIXED_TAIL_FORM_COLUMN) {
        Some(CellIR::Enum(forms)) if !forms.is_empty() => Ok((category, *forms)),
        _ => Err(cells_fault("the second cell (form) of a FixedTail row is an enum value".to_string())),
    }
}

impl<'s> FixedTailChecker<'s> {
    fn new(columns: &[ColumnIR]) -> Result<FixedTailChecker<'s>, Fault> {
        for (column, name) in FIXED_TAIL_ENUM_COLUMNS {
            if !matches!(columns.get(column), Some(ColumnIR { shape: CellShape::Enum(_), .. })) {
                return Err(head_fault(format!("{name} of a FixedTail table must be an enum type")));
            }
        }
        Ok(FixedTailChecker { claimed: HashMap::new() })
    }

    fn check(&mut self, row: &RowIR<'s>) -> Result<(), Fault> {
        let (category, forms) = fixed_tail_pair(row)?;
        for form in forms {
            if let Some(first) = self.claimed.insert((category.index, form.index), row.id) {
                return Err(cells_fault(format!(
                    "category {} and form {} duplicate row {first} (one row per pair)",
                    category.name(),
                    form.name()
                )));
            }
        }
        Ok(())
    }
}

fn position(columns: &[ColumnIR], name: &str) -> Result<usize, Fault> {
    columns
        .iter()
        .position(|column| column.name == name)
        .ok_or_else(|| cells_fault(format!("a detached_tail table must have a `{name}` column")))
}

fn forms_of<'s>(result: &ResultIR<'s>) -> TailForms<'s> {
    match result {
        ResultIR::DetachedTail(
            DetachedTail::Forms(spoken) | DetachedTail::Formal { spoken, .. } | DetachedTail::Asked { spoken, .. },
        ) => *spoken,
        _ => NO_FORMS,
    }
}

fn is_relation(result: &ResultIR) -> bool {
    matches!(result, ResultIR::DetachedTail(DetachedTail::Relation(_)))
}

fn enum_cell<T: SchemaEnum>(row: &RowIR, column: usize, name: &str) -> Result<Vec<T>, Fault> {
    match row.cells[column] {
        CellIR::Enum(values) => Ok(values.iter().filter_map(|value| value.get::<T>()).collect()),
        _ => Err(cells_fault(format!("{name} cell needs a value, not `_`"))),
    }
}

struct Filled {
    pair: bool,
    without: bool,
    predicate: bool,
    plain: bool,
}

impl Filled {
    fn of(row: &RowIR) -> Filled {
        let forms = forms_of(&row.result);
        let (with, without) = (!forms.with_coda.is_empty(), !forms.without_coda.is_empty());
        Filled {
            pair: with && without,
            without,
            predicate: !forms.predicate.is_empty() || is_relation(&row.result),
            plain: !forms.plain.is_empty(),
        }
    }

    fn host_ready(&self, host: DetachedHost) -> bool {
        match host {
            DetachedHost::None => true,
            DetachedHost::Noun => self.pair,
            DetachedHost::Adjn => self.without,
            DetachedHost::Pred => self.predicate,
            DetachedHost::Start | DetachedHost::Lone | DetachedHost::Any => self.plain,
        }
    }

    fn flag_ready(&self, flag: DetachedFlag) -> bool {
        match flag {
            DetachedFlag::None | DetachedFlag::Dash => true,
            DetachedFlag::Attach | DetachedFlag::Gap => self.pair,
            DetachedFlag::Nom => self.without,
            DetachedFlag::Bare => self.predicate,
        }
    }
}

impl<'s> DetachedChecker<'s> {
    fn new(columns: &[ColumnIR]) -> Result<DetachedChecker<'s>, Fault> {
        let columns = DetachedColumns {
            tail: position(columns, "tail")?,
            reading: position(columns, "reading")?,
            after: position(columns, "after")?,
            hosts: position(columns, "hosts")?,
            flags: position(columns, "flags")?,
        };
        Ok(DetachedChecker { columns, claimed: HashMap::new() })
    }

    fn check(&mut self, row: &RowIR<'s>) -> Result<(), Fault> {
        let readings = enum_cell::<DetachedReading>(row, self.columns.reading, "reading")?;
        let [reading] = readings[..] else {
            return Err(cells_fault("a reading cell is one value".to_string()));
        };
        let afters = enum_cell::<DetachedAfter>(row, self.columns.after, "after")?;
        let hosts = enum_cell::<DetachedHost>(row, self.columns.hosts, "hosts")?;
        let flags = enum_cell::<DetachedFlag>(row, self.columns.flags, "flags")?;
        let filled = Filled::of(row);
        Self::check_values_filled(&filled, &hosts, &flags)?;
        Self::check_reading(row, reading, &afters, &hosts, &flags, &filled)?;
        self.claim(row, reading, &afters)
    }

    fn check_values_filled(filled: &Filled, hosts: &[DetachedHost], flags: &[DetachedFlag]) -> Result<(), Fault> {
        if let Some(host) = hosts.iter().find(|host| !filled.host_ready(**host)) {
            return Err(result_fault(format!("value cell required by hosts {} is empty", host.name())));
        }
        match flags.iter().find(|flag| !filled.flag_ready(**flag)) {
            Some(flag) => Err(result_fault(format!("value cell required by flags {} is empty", flag.name()))),
            None => Ok(()),
        }
    }

    fn check_reading(
        row: &RowIR,
        reading: DetachedReading,
        afters: &[DetachedAfter],
        hosts: &[DetachedHost],
        flags: &[DetachedFlag],
        filled: &Filled,
    ) -> Result<(), Fault> {
        if reading == DetachedReading::Nominalizer {
            if !filled.without {
                return Err(result_fault("a Nominalizer row must have a without form".to_string()));
            }
            let alone = hosts == [DetachedHost::None] && flags == [DetachedFlag::None];
            let anchored = afters.iter().all(|after| matches!(after, DetachedAfter::Boundary | DetachedAfter::Any));
            if !alone || !anchored {
                return Err(cells_fault("a Nominalizer row has hosts and flags None and after Boundary or Any".to_string()));
            }
        }
        if reading == DetachedReading::Late && flags.iter().any(|flag| !matches!(flag, DetachedFlag::None | DetachedFlag::Dash)) {
            return Err(cells_fault("flags of a Late row are only None or Dash".to_string()));
        }
        let related = is_relation(&row.result);
        if related && !(reading == DetachedReading::Late && hosts == [DetachedHost::Pred] && afters == [DetachedAfter::Boundary]) {
            return Err(cells_fault("a Relation row uses only Late, Pred and Boundary".to_string()));
        }
        Ok(())
    }

    fn claim(&mut self, row: &RowIR<'s>, reading: DetachedReading, afters: &[DetachedAfter]) -> Result<(), Fault> {
        let CellIR::Surface(tails) = row.cells[self.columns.tail] else {
            return Err(cells_fault("a tail cell is a quoted string".to_string()));
        };
        for (tail, after) in tails.iter().flat_map(|tail| afters.iter().map(move |after| (*tail, after))) {
            let key = (tail, after.name(), ReadingClass::of(reading));
            if let Some(first) = self.claimed.insert(key, row.id) {
                return Err(cells_fault(format!("tail {tail:?} and after {} duplicate row {first}", after.name())));
            }
        }
        Ok(())
    }
}

struct SegmentPins {
    groups: usize,
    host_tokens: usize,
}

fn is_segment_mark(step: &StepIR) -> bool {
    !step.peek && matches!(step.mark, Some(BoundaryMark::SegmentStart(_)))
}

fn consumes_mandatory(step: &StepIR) -> bool {
    !step.peek && step.mark.is_none() && step.min > 0
}

impl SegmentPins {
    fn of(steps: &[StepIR]) -> SegmentPins {
        let mut pins = SegmentPins { groups: 0, host_tokens: 0 };
        let mut consumed = 0;
        let mut open_mark: Option<usize> = None;
        for step in steps {
            if is_segment_mark(step) {
                open_mark.get_or_insert(consumed);
            } else if consumes_mandatory(step) {
                consumed += usize::from(step.min);
                if let Some(before_mark) = open_mark.take() {
                    if pins.groups == 0 {
                        pins.host_tokens = before_mark;
                    }
                    pins.groups += 1;
                }
            }
        }
        pins
    }
}

fn is_run_key(shape: CellShape) -> bool {
    matches!(shape, CellShape::PrefixTokens | CellShape::SurfaceRun | CellShape::TextKey(_))
}

fn merge_column(table: &str, columns: &[ColumnIR], name: &str, shape: CellShape) -> Result<usize, Fault> {
    let mut named = columns.iter().enumerate().filter(|(_, column)| column.name == name);
    match (named.next(), named.next()) {
        (Some((index, column)), None) if column.shape == shape => Ok(index),
        _ => {
            let message = format!("table {table}: a ConstructionMerge table must have one `{name}` column of type {shape:?}");
            Err(head_fault(message))
        }
    }
}

impl ConstructionMergeChecker {
    fn new(
        table: &str,
        columns: &[ColumnIR],
        policies: &[SelectPolicy],
    ) -> Result<ConstructionMergeChecker, Fault> {
        let start = merge_column(table, columns, MERGE_START_COLUMN, CellShape::Enum(MergeStart::KIND))?;
        let run = merge_column(table, columns, MERGE_RUN_COLUMN, CellShape::PrefixTokens)?;
        let measured_elsewhere = policies.iter().any(|policy| match policy {
            SelectPolicy::LongestTokens { column } => usize::from(*column) != run,
            _ => false,
        });
        if measured_elsewhere || columns.iter().filter(|column| is_run_key(column.shape)).count() != 1 {
            return Err(head_fault(format!(
                "table {table}: the only column of a ConstructionMerge table that measures the consumed length must be `{MERGE_RUN_COLUMN}` (with two such columns, which one the host width proof looks at is undefined)"
            )));
        }
        Ok(ConstructionMergeChecker { table: table.to_string(), start, run })
    }

    fn admitted_starts(&self, row: &RowIR) -> Result<Vec<MergeStart>, Fault> {
        match row.cells[self.start] {
            CellIR::Free => Ok(MergeStart::ALL.to_vec()),
            CellIR::Enum(values) => Ok(values.iter().filter_map(|value| value.get::<MergeStart>()).collect()),
            _ => {
                let message = format!("table {} row {}: a start cell is `_` or a MergeStart value", self.table, row.id);
                Err(cells_fault(message))
            }
        }
    }

    fn proven_host_tokens(start: MergeStart, pins: &SegmentPins, segments: usize) -> usize {
        match start {
            MergeStart::HostLast => START_LAST_TOKEN,
            MergeStart::HostLastTwo => START_LAST_TWO_TOKENS,
            MergeStart::NextFirst => 0,
            MergeStart::HostContent | MergeStart::HostFunction => {
                if pins.groups >= segments { pins.host_tokens } else { 0 }
            }
        }
    }

    fn check(&self, row: &RowIR) -> Result<(), Fault> {
        let ResultIR::ConstructionMerge(merge) = &row.result else { return Ok(()) };
        let Some(record) = merge.record else { return Ok(()) };
        let width = usize::from(record.host_width());
        if width == 0 {
            return Ok(());
        }
        let steps: &[StepIR] = match &row.cells[self.run] {
            CellIR::Window(steps) => steps,
            _ => &[],
        };
        let pins = SegmentPins::of(steps);
        let segments = usize::from(merge.segments);
        for start in self.admitted_starts(row)? {
            let proven = Self::proven_host_tokens(start, &pins, segments);
            if proven >= width {
                continue;
            }
            let place = format!("table {} row {}: start {}", self.table, row.id, start.name());
            let pinned_by_groups = matches!(start, MergeStart::HostContent | MergeStart::HostFunction);
            if pinned_by_groups && pins.groups < segments {
                return Err(cells_fault(format!(
                    "{place} does not pin the host end with `@seg` groups (Merge({segments}) needs {segments} groups with a mandatory token after `@seg`, but has {})",
                    pins.groups
                )));
            }
            return Err(cells_fault(format!(
                "{place} guarantees only {proven} host tokens (record {record:?} reads {width} back from the host end)"
            )));
        }
        Ok(())
    }
}

impl<'s> RowChecker<'s> {
    pub fn for_table(
        table: &str,
        result_type: ResultType,
        columns: &[ColumnIR],
        policies: &[SelectPolicy],
    ) -> Result<RowChecker<'s>, Fault> {
        match result_type {
            ResultType::DetachedTail => DetachedChecker::new(columns).map(RowChecker::Detached),
            ResultType::FixedTail => FixedTailChecker::new(columns).map(RowChecker::FixedTail),
            ResultType::ConstructionMerge => {
                ConstructionMergeChecker::new(table, columns, policies).map(RowChecker::ConstructionMerge)
            }
            _ => Ok(RowChecker::Unchecked),
        }
    }

    pub fn check(&mut self, row: &RowIR<'s>) -> Result<(), Fault> {
        match self {
            RowChecker::Unchecked => Ok(()),
            RowChecker::Detached(checker) => checker.check(row),
            RowChecker::FixedTail(checker) => checker.check(row),
            RowChecker::ConstructionMerge(checker) => checker.check(row),
        }
    }
}
