use super::fixed_tail::categorized_layer;
use crate::transfer::table_eval::static_tables::{AbilityTailRow, tail_family};
use crate::conjugate::{NegKind, PredKind};
use crate::transfer::table_eval::handle::TailRow;
use crate::layer::{Ability, Layer, LayerOp};
use jk_trans_rules_ir::chain_ir::{AbilityTail, FamilyRow};

fn layer_op_of(ability: Ability) -> LayerOp {
    match ability {
        Ability::Can => LayerOp::Potential { sahen: false },
        Ability::Cannot => LayerOp::Negate(NegKind::Ji),
    }
}

fn pred_kind_of(ability: Ability) -> PredKind {
    match ability {
        Ability::Can => PredKind::Existence,
        Ability::Cannot => PredKind::Action,
    }
}

fn derived_of(ability: Ability) -> (LayerOp, PredKind) {
    (layer_op_of(ability), pred_kind_of(ability))
}

pub fn ability_layer(handle: TailRow<AbilityTailRow>) -> Layer {
    categorized_layer(handle.row(), AbilityTailRow::ABILITY, derived_of)
}

pub fn ability_layer_at(row: FamilyRow<AbilityTail>) -> Layer {
    ability_layer(tail_family::ABILITY.row(row))
}

pub mod named {
    use crate::layer::{Ability, AbilityForm};
    use crate::transfer::table_eval::handle::{TailRow, named_tail_row};
    use crate::transfer::table_eval::static_tables::{AbilityTailRow, ability_tail};

    pub const CAN_PLAIN: TailRow<AbilityTailRow> =
        named_tail_row!(ability_tail::CAN_PLAIN is Ability::Can, [AbilityForm::Plain]);
    pub const CAN_HONORIFIC: TailRow<AbilityTailRow> =
        named_tail_row!(ability_tail::CAN_HONORIFIC is Ability::Can, [AbilityForm::Honorific]);
    pub const CANNOT_JI_MOT: TailRow<AbilityTailRow> =
        named_tail_row!(ability_tail::CANNOT_JI_MOT is Ability::Cannot, [AbilityForm::JiMot]);
}
