use super::fixed_tail::categorized_layer;
use crate::transfer::table_eval::static_tables::{DesireTailRow, tail_family};
use crate::conjugate::PredKind;
use crate::transfer::table_eval::handle::TailRow;
use crate::layer::{DesireForm, Layer, LayerOp};
use jk_trans_rules_ir::chain_ir::{DesireTail, FamilyRow};

fn layer_op_of(form: DesireForm) -> LayerOp {
    match form {
        DesireForm::Tai => LayerOp::Want,
        DesireForm::TeHoshikunaru => LayerOp::Desire,
        DesireForm::TeHoshikunai | DesireForm::NaideHoshiiGyeot | DesireForm::TeHoshiiGyeot | DesireForm::HoshiiGyeot => {
            LayerOp::Gyeot
        }
        _ => LayerOp::Hope,
    }
}

fn pred_kind_of(op: LayerOp) -> PredKind {
    match op {
        LayerOp::Hope => PredKind::Action,
        _ => PredKind::Descriptive,
    }
}

fn derived_of(form: DesireForm) -> (LayerOp, PredKind) {
    let op = layer_op_of(form);
    (op, pred_kind_of(op))
}

pub fn desire_layer(handle: TailRow<DesireTailRow>) -> Layer {
    categorized_layer(handle.row(), DesireTailRow::FORM, derived_of)
}

pub fn desire_layer_at(row: FamilyRow<DesireTail>) -> Layer {
    desire_layer(tail_family::DESIRE.row(row))
}

pub mod named {
    use crate::layer::{Desire, DesireForm};
    use crate::transfer::table_eval::handle::{TailRow, named_tail_row};
    use crate::transfer::table_eval::static_tables::{DesireTailRow, desire_tail};

    pub const HOPE_TE_HOSHII: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHII is Desire::Hope, [DesireForm::TeHoshii]);
    pub const HOPE_TE_HOSHIGARU: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHIGARU is Desire::Hope, [DesireForm::TeHoshigaru]);
    pub const HOPE_TE_HOSHIGARU_SPACED: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHIGARU_SPACED is Desire::Hope, [DesireForm::TeHoshigaruSpaced]);
    pub const HOPE_TE_HOSHIGARU_BARE: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHIGARU_BARE is Desire::Hope, [DesireForm::TeHoshigaruBare]);
    pub const HOPE_TE_HOSHIKUNAI: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHIKUNAI is Desire::Hope, [DesireForm::TeHoshikunai]);
    pub const HOPE_TE_HOSHIKUNARU: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHIKUNARU is Desire::Hope, [DesireForm::TeHoshikunaru]);
    pub const HOPE_NAIDE_HOSHII: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_NAIDE_HOSHII is Desire::Hope, [DesireForm::NaideHoshii]);
    pub const HOPE_NAIDE_HOSHII_GYEOT: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_NAIDE_HOSHII_GYEOT is Desire::Hope, [DesireForm::NaideHoshiiGyeot]);
    pub const HOPE_TE_HOSHII_GYEOT: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_TE_HOSHII_GYEOT is Desire::Hope, [DesireForm::TeHoshiiGyeot]);
    pub const HOPE_HOSHII_TA: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_HOSHII_TA is Desire::Hope, [DesireForm::HoshiiTa]);
    pub const HOPE_HOSHII_GYEOT: TailRow<DesireTailRow> =
        named_tail_row!(desire_tail::HOPE_HOSHII_GYEOT is Desire::Hope, [DesireForm::HoshiiGyeot]);
}
