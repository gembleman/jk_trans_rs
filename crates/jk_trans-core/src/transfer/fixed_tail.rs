use super::table_eval::columns::ShapeInputs;
use super::table_eval::handle::{Row, ShapeColumn, ShapeLookup, TableRef, select};
use crate::conjugate::PredKind;
use crate::layer::{Join, Layer, LayerOp};
use jk_trans_rules_ir::generate_schema::{SchemaEnum, TailJoin};
use jk_trans_rules_ir::table_ir::result_kind;
use jk_trans_rules_ir::table_ref::{Shape, col};

pub trait TailShape: Shape<Result = result_kind::FixedTail> {}

impl<S: Shape<Result = result_kind::FixedTail>> TailShape for S {}

const CELL_CHECKED_AT_LOWERING: &str = "a FixedTail row's category and form cells are enum values, checked when the table is lowered";

fn join_of(join: TailJoin) -> Join {
    match join {
        TailJoin::A => Join::A,
        TailJoin::Go => Join::Go,
        TailJoin::Eu => Join::Eu,
        TailJoin::Text => Join::Text,
        TailJoin::Copula => Join::Copula,
        TailJoin::Special => Join::Special,
        TailJoin::Adnominal => Join::Adnominal { past: false },
        TailJoin::Gi => Join::Gi { past: false },
        TailJoin::EmbeddedQuestion => Join::EmbeddedQuestion { past: false },
        TailJoin::Prospective => Join::Prospective { past: false },
    }
}

pub fn selected_tail_row<'a, S: TailShape>(table: TableRef<S>, input: &S::In<'a>) -> Option<Row<S>>
where
    S::In<'a>: ShapeInputs,
{
    match select(table, input) {
        ShapeLookup::Selected(chosen) => Some(chosen.row),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

pub fn tail_row_layer<S: TailShape>(row: Row<S>, op: LayerOp, kind: PredKind) -> Layer {
    let tail = row.out();
    Layer::new(op, join_of(tail.join), tail.text, kind)
}

pub fn categorized_layer<S: TailShape, E: SchemaEnum>(
    row: Row<S>,
    column: ShapeColumn<S, col::Enum<E>>,
    derive: impl FnOnce(E) -> (LayerOp, PredKind),
) -> Layer {
    let value = row.enums(column).first().expect(CELL_CHECKED_AT_LOWERING);
    let (op, kind) = derive(value);
    tail_row_layer(row, op, kind)
}
