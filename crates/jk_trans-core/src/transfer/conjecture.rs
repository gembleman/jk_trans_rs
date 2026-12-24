use super::fixed_tail::categorized_layer;
use crate::transfer::table_eval::static_tables::{ConjectureTailRow, tail_family};
use crate::conjugate::{LexVia, PredKind, Stem};
use crate::transfer::table_eval::handle::TailRow;
use crate::layer::{Conjecture, Join, Layer, LayerOp};
use jk_trans_rules_ir::chain_ir::{ConjectureTail, FamilyRow};

fn layer_op_of(conjecture: Conjecture) -> LayerOp {
    match conjecture {
        Conjecture::Seems => LayerOp::Appearance,
        Conjecture::Unsure => LayerOp::Unsure,
        Conjecture::SeemsBecome | Conjecture::AsIf => LayerOp::Phrase,
    }
}

fn pred_kind_of(conjecture: Conjecture) -> PredKind {
    match conjecture {
        Conjecture::Seems | Conjecture::AsIf => PredKind::Descriptive,
        Conjecture::SeemsBecome | Conjecture::Unsure => PredKind::Action,
    }
}

fn derived_of(conjecture: Conjecture) -> (LayerOp, PredKind) {
    (layer_op_of(conjecture), pred_kind_of(conjecture))
}

pub fn conjecture_layer(handle: TailRow<ConjectureTailRow>) -> Layer {
    categorized_layer(handle.row(), ConjectureTailRow::CONJECTURE, derived_of)
}

pub fn conjecture_layer_at(row: FamilyRow<ConjectureTail>) -> Layer {
    conjecture_layer(tail_family::CONJECTURE.row(row))
}

fn looks_layer() -> Layer {
    Layer::new(LayerOp::Appearance, Join::A, " 보이", PredKind::Action)
}

fn has_adjective_source(base: &Stem) -> bool {
    base.source.as_ref().is_some_and(|source| {
        matches!(source.via, LexVia::Dictionary) && source.lemma.ends_with('い')
    })
}

pub fn appearance_sou_layer(base: &Stem, join: Join) -> Layer {
    match base.kind {
        PredKind::Descriptive => looks_layer(),
        PredKind::Existence if has_adjective_source(base) => looks_layer(),
        PredKind::Existence | PredKind::Action | PredKind::Copula => seems_layer(join),
    }
}

pub fn seems_layer(join: Join) -> Layer {
    let row = if matches!(join, Join::Eu) { named::SEEMS_PLAIN } else { named::SEEMS_ADNOMINAL };
    Layer { join, ..conjecture_layer(row) }
}

pub mod named {
    use crate::layer::{Conjecture, ConjectureForm};
    use crate::transfer::table_eval::handle::{TailRow, named_tail_row};
    use crate::transfer::table_eval::static_tables::{ConjectureTailRow, conjecture_tail};

    pub const SEEMS_PLAIN: TailRow<ConjectureTailRow> =
        named_tail_row!(conjecture_tail::SEEMS_PLAIN is Conjecture::Seems, [ConjectureForm::Plain]);
    pub const SEEMS_ADNOMINAL: TailRow<ConjectureTailRow> =
        named_tail_row!(conjecture_tail::SEEMS_ADNOMINAL is Conjecture::Seems, [ConjectureForm::Adnominal]);
    pub const UNSURE_KAMO: TailRow<ConjectureTailRow> =
        named_tail_row!(conjecture_tail::UNSURE_KAMO is Conjecture::Unsure, [ConjectureForm::Kamo]);
}
