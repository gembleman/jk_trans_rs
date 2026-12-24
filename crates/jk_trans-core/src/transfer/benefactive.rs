use super::fixed_tail::categorized_layer;
use crate::transfer::table_eval::static_tables::BenefactiveTailRow;
use crate::conjugate::PredKind;
use crate::transfer::table_eval::handle::TailRow;
use crate::layer::{Benefactive, Layer, LayerOp};

fn layer_op_of(benefactive: Benefactive) -> LayerOp {
    match benefactive {
        Benefactive::Give => LayerOp::Benefactive,
        Benefactive::GiveHonorific => LayerOp::BenefactiveHonorific,
        Benefactive::GiveHumble => LayerOp::Humble,
        Benefactive::Receive | Benefactive::Request => LayerOp::Receive,
    }
}

fn derived_of(benefactive: Benefactive) -> (LayerOp, PredKind) {
    (layer_op_of(benefactive), PredKind::Action)
}

pub fn benefactive_layer(handle: TailRow<BenefactiveTailRow>) -> Layer {
    categorized_layer(handle.row(), BenefactiveTailRow::BENEFACTIVE, derived_of)
}

pub mod named {
    use crate::layer::{Benefactive, BenefactiveForm};
    use crate::transfer::table_eval::handle::{TailRow, named_tail_row};
    use crate::transfer::table_eval::static_tables::{BenefactiveTailRow, benefactive_tail};

    pub const GIVE_TE: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::GIVE_TE is Benefactive::Give, [BenefactiveForm::Te]);
    pub const GIVE_TE_RESPACED: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::GIVE_TE_RESPACED is Benefactive::Give, [BenefactiveForm::TeRespaced]);
    pub const HONORIFIC_TE_KUDASARU: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::HONORIFIC_TE_KUDASARU is Benefactive::GiveHonorific, [BenefactiveForm::TeKudasaru]);
    pub const HUMBLE_GO_SURU: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::HUMBLE_GO_SURU is Benefactive::GiveHumble, [BenefactiveForm::GoSuru]);
    pub const HUMBLE_GO_SURU_NOUN: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::HUMBLE_GO_SURU_NOUN is Benefactive::GiveHumble, [BenefactiveForm::GoSuruNoun]);
    pub const HUMBLE_GO_SURU_AFTER_JU: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::HUMBLE_GO_SURU_AFTER_JU is Benefactive::GiveHumble, [BenefactiveForm::GoSuruAfterJu]);
    pub const RECEIVE_TE_MORAU: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::RECEIVE_TE_MORAU is Benefactive::Receive, [BenefactiveForm::TeMorau]);
    pub const REQUEST_TE_MORAU_DEMAND: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::REQUEST_TE_MORAU_DEMAND is Benefactive::Request, [BenefactiveForm::TeMorauDemand]);
    pub const REQUEST_TE_MORAU_DEMAND_PLAIN: TailRow<BenefactiveTailRow> =
        named_tail_row!(benefactive_tail::REQUEST_TE_MORAU_DEMAND_PLAIN is Benefactive::Request, [BenefactiveForm::TeMorauDemandPlain]);
}
