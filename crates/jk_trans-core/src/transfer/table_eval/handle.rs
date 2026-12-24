use super::columns::{ShapeInputs, ShapeProbe, TwoPhaseInputs};
use super::{Lookup, Selection};
use crate::token::Token;
use super::static_tables::LOOKUP_TABLES;
use jk_trans_rules_ir::chain_ir::{Family, FamilyRow};
use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum};
use jk_trans_rules_ir::table_ir::fixed::{AtomIR, CellIR, Origin, RowIR, TableIR};
use jk_trans_rules_ir::table_ir::{ColumnRole, ResultKind};
use jk_trans_rules_ir::table_ref::{OutOf, Shape, col};
use std::fmt;
use std::marker::PhantomData;

const RESULT_BOUND_AT_RELOAD: &str = "the result type is a binding line, checked when rules are loaded";
const ROW_OF_ITS_TABLE: &str = "a row handle points into the table its handle names";

pub struct TableRef<S: Shape> {
    table: usize,
    shape: PhantomData<fn() -> S>,
}

impl<S: Shape> TableRef<S> {
    pub(in crate::transfer::table_eval) const fn new(table: usize) -> TableRef<S> {
        TableRef { table, shape: PhantomData }
    }
}

impl<S: Shape> Clone for TableRef<S> {
    fn clone(&self) -> TableRef<S> {
        *self
    }
}

impl<S: Shape> Copy for TableRef<S> {}

pub struct ShapeColumn<S: Shape, K> {
    index: usize,
    role: ColumnRole,
    shape: PhantomData<fn() -> (S, K)>,
}

impl<S: Shape, K> ShapeColumn<S, K> {
    pub(in crate::transfer::table_eval) const fn new(index: usize, role: ColumnRole) -> ShapeColumn<S, K> {
        ShapeColumn { index, role, shape: PhantomData }
    }

    pub const fn index(&self) -> usize {
        self.index
    }

    pub const fn role(&self) -> ColumnRole {
        self.role
    }
}

impl<S: Shape, K> Clone for ShapeColumn<S, K> {
    fn clone(&self) -> ShapeColumn<S, K> {
        *self
    }
}

impl<S: Shape, K> Copy for ShapeColumn<S, K> {}

pub struct TailRow<S: Shape> {
    table: TableRef<S>,
    index: usize,
}

impl<S: Shape> TailRow<S> {
    pub(in crate::transfer::table_eval) const fn new(table: TableRef<S>, index: usize) -> TailRow<S> {
        TailRow { table, index }
    }

    pub fn row(self) -> Row<S> {
        row_at(self.table, self.index)
    }
}

pub struct NamedTailRow<S: Shape> {
    table: TableRef<S>,
    index: usize,
}

impl<S: Shape> NamedTailRow<S> {
    pub(in crate::transfer::table_eval) const fn new(table: TableRef<S>, index: usize) -> NamedTailRow<S> {
        NamedTailRow { table, index }
    }

    #[doc(hidden)]
    pub const fn named_into_tail_row(self) -> TailRow<S> {
        TailRow::new(self.table, self.index)
    }
}

macro_rules! named_tail_row {
    ($module:ident :: $row:ident is $category:pat, [$($forms:tt)*]) => {{
        const _: () = assert!(
            matches!($module::meaning::$row, ($category, [$($forms)*])),
            concat!("tail row ", stringify!($module::$row), " does not mean what its consumer says")
        );
        $module::$row.named_into_tail_row()
    }};
}

pub(crate) use named_tail_row;

macro_rules! require_tail_pair {
    ($module:ident : $category:pat, $form:pat) => {
        const _: () = {
            let pairs = $module::PAIRS;
            let mut index = 0;
            let mut admitted = false;
            while index < pairs.len() {
                admitted |= matches!(pairs[index], ($category, $form));
                index += 1;
            }
            assert!(
                admitted,
                concat!(
                    "no row of ",
                    stringify!($module),
                    " admits ",
                    stringify!($category),
                    " with ",
                    stringify!($form)
                )
            );
        };
    };
}

pub(crate) use require_tail_pair;

pub struct FamilyTable<F: Family, S: Shape> {
    table: TableRef<S>,
    family: PhantomData<fn() -> F>,
}

impl<F: Family, S: Shape> FamilyTable<F, S> {
    pub(in crate::transfer::table_eval) const fn new(table: TableRef<S>) -> FamilyTable<F, S> {
        FamilyTable { table, family: PhantomData }
    }

    pub fn row(self, row: FamilyRow<F>) -> TailRow<S> {
        TailRow::new(self.table, row.index())
    }
}

impl<S: Shape> Clone for TailRow<S> {
    fn clone(&self) -> TailRow<S> {
        *self
    }
}

impl<S: Shape> Copy for TailRow<S> {}

pub struct Row<S: Shape> {
    table: &'static TableIR,
    raw: &'static RowIR,
    shape: PhantomData<fn() -> S>,
}

impl<S: Shape> Clone for Row<S> {
    fn clone(&self) -> Row<S> {
        *self
    }
}

impl<S: Shape> Copy for Row<S> {}

impl<S: Shape> PartialEq for Row<S> {
    fn eq(&self, other: &Row<S>) -> bool {
        std::ptr::eq(self.raw, other.raw)
    }
}

impl<S: Shape> fmt::Debug for Row<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_tuple("Row").field(&self.raw.id).finish()
    }
}

#[derive(Clone, Copy)]
pub struct EnumCell<E: SchemaEnum> {
    values: Option<&'static [EnumValue]>,
    value: PhantomData<fn() -> E>,
}

impl<E: SchemaEnum> EnumCell<E> {
    pub fn lists(self, value: E) -> bool {
        self.values.is_some_and(|values| values.contains(&EnumValue::of(value)))
    }

    pub fn allows(self, value: E) -> bool {
        self.values.is_none_or(|values| values.contains(&EnumValue::of(value)))
    }

    pub fn first(self) -> Option<E> {
        self.values?.first()?.get::<E>()
    }

    pub fn sole(self) -> Option<E> {
        match self.values? {
            [only] => only.get::<E>(),
            _ => None,
        }
    }
}

fn fact_terms(cell: &'static CellIR) -> &'static [&'static [AtomIR]] {
    match cell {
        CellIR::Facts(cond) => cond.terms,
        _ => &[],
    }
}

impl<S: Shape> Row<S> {
    pub(super) fn in_table(table: &'static TableIR, raw: &'static RowIR) -> Row<S> {
        Row { table, raw, shape: PhantomData }
    }

    pub fn id(&self) -> &'static str {
        self.raw.id
    }

    pub fn atoms(self) -> impl Iterator<Item = &'static AtomIR> {
        self.raw.cells.iter().flat_map(|cell| fact_terms(cell)).flat_map(|term| term.iter())
    }

    fn raw_cell<K>(self, column: ShapeColumn<S, K>) -> &'static CellIR {
        &self.raw.cells[column.index()]
    }

    pub fn enums<E: SchemaEnum>(self, column: ShapeColumn<S, col::Enum<E>>) -> EnumCell<E> {
        let values = match self.raw_cell(column) {
            CellIR::Enum(values) => Some(*values),
            _ => None,
        };
        EnumCell { values, value: PhantomData }
    }

    pub fn surface_keys<K: col::SurfaceKeys>(self, column: ShapeColumn<S, K>) -> &'static [&'static str] {
        match self.raw_cell(column) {
            CellIR::Surface(keys) => keys,
            _ => &[],
        }
    }

    pub fn longest_text_match<M: col::TextMode>(self, column: ShapeColumn<S, col::Text<M>>, input: &str) -> usize {
        self.surface_keys(column).iter().filter_map(|key| M::MODE.matched_chars(key, input)).max().unwrap_or(0)
    }

    pub fn atom_terms<K: col::AtomCells>(self, column: ShapeColumn<S, K>) -> &'static [&'static [AtomIR]] {
        fact_terms(self.raw_cell(column))
    }

    pub fn is_free<K>(self, column: ShapeColumn<S, K>) -> bool {
        matches!(self.raw_cell(column), CellIR::Free)
    }

    pub fn origin(&self) -> Origin {
        self.raw.origin
    }

    pub(crate) fn trace_position(&self) -> (&'static TableIR, usize) {
        let index = self.table.rows.element_offset(self.raw).expect(ROW_OF_ITS_TABLE);
        (self.table, index)
    }

    pub fn out(&self) -> OutOf<S> {
        let found = <S::Result as ResultKind>::payload(&self.raw.result);
        found.unwrap_or_else(|| panic!("row {}: {RESULT_BOUND_AT_RELOAD}", self.raw.id))
    }
}

pub struct Chosen<S: Shape> {
    pub row: Row<S>,
    pub consumed: usize,
}

pub enum ShapeLookup<S: Shape> {
    Selected(Chosen<S>),
    NoCandidate,
    RequireRejected,
}

impl<S: Shape> ShapeLookup<S> {
    fn of(table: &'static TableIR, found: Lookup) -> ShapeLookup<S> {
        match found {
            Lookup::Selected(Selection { row, consumed }) => {
                ShapeLookup::Selected(Chosen { row: Row::in_table(table, row), consumed })
            }
            Lookup::NoCandidate => ShapeLookup::NoCandidate,
            Lookup::RequireRejected => ShapeLookup::RequireRejected,
        }
    }
}

pub struct Admitted<S: Shape> {
    table: TableRef<S>,
    mask: Vec<bool>,
}

pub struct CandidateTables {
    tables: &'static [TableIR],
}

impl CandidateTables {
    pub(in crate::transfer) fn reloaded(tables: &'static [TableIR]) -> CandidateTables {
        CandidateTables { tables }
    }
}

pub(super) fn table_of<S: Shape>(table: TableRef<S>) -> &'static TableIR {
    &LOOKUP_TABLES[table.table]
}

fn row_at<S: Shape>(table: TableRef<S>, index: usize) -> Row<S> {
    let table = table_of(table);
    Row::in_table(table, &table.rows[index])
}

pub(crate) fn traced_row<S: Shape>(table: TableRef<S>, index: usize) -> Row<S> {
    row_at(table, index)
}

pub fn admit<S: Shape>(table: TableRef<S>, keep: impl FnMut(Row<S>) -> bool) -> Admitted<S> {
    let mask = rows(table).map(keep).collect();
    Admitted { table, mask }
}

pub fn select<'a, S: Shape>(table: TableRef<S>, input: &S::In<'a>) -> ShapeLookup<S>
where
    S::In<'a>: ShapeInputs,
{
    let table = table_of(table);
    input.with_columns(|columns| {
        ShapeLookup::of(table, super::lookup(table, columns.inputs()))
    })
}

pub fn select_admitted<'a, S: Shape>(
    table: TableRef<S>,
    input: &S::In<'a>,
    admitted: &Admitted<S>,
    possible: impl Fn(usize) -> bool,
) -> ShapeLookup<S>
where
    S::In<'a>: ShapeInputs,
{
    assert_eq!(admitted.table.table, table.table, "a mask is built from the table it selects");
    let table = table_of(table);
    input.with_columns(|columns| {
        let admits = |at: usize| admitted.mask[at] && possible(at);
        ShapeLookup::of(table, super::lookup_admitted(table, columns.inputs(), admits))
    })
}

pub fn select_unconfirmed<S: TwoPhaseInputs>(
    table: TableRef<S>,
    choose: &S::Choose<'_>,
    admits: impl Fn(usize) -> bool,
) -> Option<Chosen<S>> {
    let table = table_of(table);
    S::with_choose(choose, |columns| {
        let Selection { row, consumed } = super::unconfirmed_selection(table, columns.inputs(), admits)?;
        Some(Chosen { row: Row::in_table(table, row), consumed })
    })
}

pub fn requires_hold<S: TwoPhaseInputs>(
    chosen: Row<S>,
    choose: &S::Choose<'_>,
    require: &S::Require<'_>,
) -> bool {
    S::with_both(choose, require, |columns| {
        super::row_requires_hold(chosen.table, chosen.raw, columns.inputs())
    })
}

pub fn first_token_candidate_exists<S: Shape, E: SchemaEnum>(
    table: TableRef<S>,
    partition: (ShapeColumn<S, col::Enum<E>>, E),
    key: ShapeColumn<S, col::PrefixTokens>,
    tokens: &[Token],
    admits: impl Fn(usize) -> bool,
) -> bool {
    let (partition_column, value) = partition;
    super::first_token_candidate_exists(
        table_of(table),
        (partition_column.index(), EnumValue::of(value)),
        key.index(),
        tokens,
        admits,
    )
}

pub fn first_token_run_reach<S: Shape, E: SchemaEnum>(
    table: TableRef<S>,
    partition: (ShapeColumn<S, col::Enum<E>>, E),
    key: ShapeColumn<S, col::PrefixTokens>,
    tokens: &[Token],
    admits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let (partition_column, value) = partition;
    super::first_token_run_reach(
        table_of(table),
        (partition_column.index(), EnumValue::of(value)),
        key.index(),
        tokens,
        admits,
    )
}

pub fn matching<'p, 'a, S: Shape, const N: usize>(
    table: TableRef<S>,
    probe: &'p S::Probe<'a>,
) -> impl Iterator<Item = Row<S>> + 'p
where
    S::Probe<'a>: ShapeProbe<S, N>,
{
    let table = table_of(table);
    super::matching_rows(table, probe.prepare()).map(move |raw| Row::in_table(table, raw))
}

pub fn rows<S: Shape>(table: TableRef<S>) -> impl Iterator<Item = Row<S>> {
    rows_in(table, &LOOKUP_TABLES)
}

pub fn candidate_rows<S: Shape>(
    table: TableRef<S>,
    candidates: &CandidateTables,
) -> impl Iterator<Item = Row<S>> {
    rows_in(table, candidates.tables)
}

fn rows_in<S: Shape>(table: TableRef<S>, tables: &'static [TableIR]) -> impl Iterator<Item = Row<S>> {
    let candidate = &tables[table.table];
    candidate.rows.iter().map(move |raw| Row::in_table(candidate, raw))
}

macro_rules! expect_roles {
    ($shape:ident {
        key: [$($key:ident),* $(,)?],
        choose: [$($choose:ident),* $(,)?],
        require: [$($require:ident),* $(,)?] $(,)?
    }) => {
        $(const _: () = assert!(
            matches!($shape::$key.role(), ::jk_trans_rules_ir::table_ir::ColumnRole::Key),
            concat!(stringify!($shape), "::", stringify!($key), " is not a key column")
        );)*
        $(const _: () = assert!(
            matches!($shape::$choose.role(), ::jk_trans_rules_ir::table_ir::ColumnRole::Choose),
            concat!(stringify!($shape), "::", stringify!($choose), " is not a choose column")
        );)*
        $(const _: () = assert!(
            matches!($shape::$require.role(), ::jk_trans_rules_ir::table_ir::ColumnRole::Require),
            concat!(stringify!($shape), "::", stringify!($require), " is not a require column")
        );)*
        const _: () = assert!(
            <[&str]>::len(&[
                $(stringify!($key),)* $(stringify!($choose),)* $(stringify!($require),)*
            ]) == <$shape as ::jk_trans_rules_ir::table_ref::Shape>::COLUMN_COUNT,
            concat!(stringify!($shape), ": expect_roles! must list every column exactly once")
        );
        const _: () = assert!(
            (0u128 $(| 1u128 << $shape::$key.index())* $(| 1u128 << $shape::$choose.index())*
                $(| 1u128 << $shape::$require.index())*)
                == (1u128 << <$shape as ::jk_trans_rules_ir::table_ref::Shape>::COLUMN_COUNT) - 1,
            concat!(stringify!($shape), ": expect_roles! lists a column twice and leaves another out")
        );
    };
}

pub(crate) use expect_roles;

#[macro_export]
macro_rules! expect_column {
    ($shape:ident::$column:ident: $kind:ty) => {
        const _: $crate::transfer::table_eval::handle::ShapeColumn<$shape, $kind> = $shape::$column;
    };
}

pub use crate::expect_column;
