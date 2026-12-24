use super::fixed_tail::{categorized_layer, selected_tail_row, tail_row_layer};
use crate::transfer::table_eval::static_tables::{
    NECESSITY_TAIL_REF, NecessityTailRow, NecessityTailRowIn, tail_family,
};
use crate::conjugate::PredKind;
use crate::transfer::table_eval::columns::EnumIn;
use crate::transfer::table_eval::handle::TailRow;
use crate::layer::{Layer, LayerOp, Necessity, NecessityForm};
use jk_trans_rules_ir::chain_ir::{FamilyRow, NecessityTail};

pub fn necessity_layer(handle: TailRow<NecessityTailRow>, form: NecessityForm) -> Layer {
    let obligation = |necessity| (LayerOp::Obligation(necessity, form), PredKind::Action);
    categorized_layer(handle.row(), NecessityTailRow::NECESSITY, obligation)
}

pub fn necessity_layer_at(row: FamilyRow<NecessityTail>, form: NecessityForm) -> Layer {
    necessity_layer(tail_family::NECESSITY.row(row), form)
}

pub fn necessity_layer_by_pair(necessity: Necessity, form: NecessityForm) -> Option<Layer> {
    let input = NecessityTailRowIn { necessity: EnumIn::Value(necessity), form: EnumIn::Value(form) };
    let row = selected_tail_row(NECESSITY_TAIL_REF, &input)?;
    Some(tail_row_layer(row, LayerOp::Obligation(necessity, form), PredKind::Action))
}

pub mod named {
    use crate::layer::{Necessity, NecessityForm};
    use crate::transfer::table_eval::handle::{TailRow, named_tail_row};
    use crate::transfer::table_eval::static_tables::{NecessityTailRow, necessity_tail};

    pub const MUST_PLAIN: TailRow<NecessityTailRow> = named_tail_row!(
        necessity_tail::MUST_PLAIN is Necessity::Must,
        [
            NecessityForm::Nakereba,
            NecessityForm::Nakute,
            NecessityForm::Naito,
            NecessityForm::Nakya,
            NecessityForm::Beki
        ]
    );
    pub const MUST_DE_NAKEREBA: TailRow<NecessityTailRow> =
        named_tail_row!(necessity_tail::MUST_DE_NAKEREBA is Necessity::Must, [NecessityForm::DeNakereba]);
    pub const MUST_SHARED: TailRow<NecessityTailRow> =
        named_tail_row!(necessity_tail::MUST_SHARED is Necessity::Must, [NecessityForm::Shared]);
    pub const MUST_NOT_TEWA: TailRow<NecessityTailRow> =
        named_tail_row!(necessity_tail::MUST_NOT_TEWA is Necessity::MustNot, [NecessityForm::Tewa]);
    pub const MUST_NOT_BEKARAZU: TailRow<NecessityTailRow> =
        named_tail_row!(necessity_tail::MUST_NOT_BEKARAZU is Necessity::MustNot, [NecessityForm::Bekarazu]);
}
