use jk_trans_text::data_source::{embedded_text, file};

use super::{Origin, Rule, diag, slot_key_values};
use crate::diag::{Diagnostic, ProofStatus, Severity};
use crate::head_inventory::KANA_CONJ_TYPE_MAP;
use crate::rewrite_ir::{ActionIR, CaptureRef, EditId, EditPlanIR, FieldValueIR, RewriteIR};

const CODE: &str = "row-derivation";

fn row_kana() -> &'static [String] {
    static KANA: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    KANA.get_or_init(|| {
        let declared = crate::unified::declare_source(file::KANA_ROW, embedded_text(file::KANA_ROW)).unwrap_or_else(|errors| {
            let shown: Vec<String> = errors.iter().map(ToString::to_string).collect();
            panic!("{}", shown.join("\n"))
        });
        let map = declared
            .maps
            .map_named(KANA_CONJ_TYPE_MAP)
            .unwrap_or_else(|| panic!("{} has no map {KANA_CONJ_TYPE_MAP}", file::KANA_ROW));
        map.entries.iter().map(|(kana, _)| kana.clone()).collect()
    })
}

fn derivable(stem: &str) -> bool {
    let Some(last) = stem.chars().next_back() else { return false };
    row_kana().iter().any(|kana| kana.chars().eq([last]))
}

fn plans<'v>(view: &'v RewriteIR<'v>, action: &ActionIR) -> Vec<&'v EditPlanIR> {
    let plan = |id: &EditId| &view.edits[id.0 as usize];
    match action {
        ActionIR::Keep | ActionIR::Blank { .. } | ActionIR::Copy { edit: None, .. } => Vec::new(),
        ActionIR::Edit(id) | ActionIR::Copy { edit: Some(id), .. } | ActionIR::Merge { edit: id, .. } => {
            vec![plan(id)]
        }
        ActionIR::Split { pieces, .. } => view.slice(*pieces).iter().collect(),
    }
}

fn row_warnings(row: &Rule) -> Vec<Diagnostic> {
    let view = row.view;
    let mut found = Vec::new();
    for action in row.actions.iter().flatten() {
        for plan in plans(view, &action.action) {
            let FieldValueIR::RefRow { at: CaptureRef::Slot(slot), col } = plan.conj_type else { continue };
            let Some(source) = row.slots.get((slot.0 - row.rule.slots.start) as usize) else { continue };
            let Some(values) = slot_key_values(view, source, col) else { continue };
            let rowless: Vec<&str> = values.into_iter().filter(|value| !derivable(value)).collect();
            if rowless.is_empty() {
                continue;
            }
            let message = format!("t=…|row has values with no derivable inflection row, so rules do not match those values: {}", rowless.join("|"));
            found.push(diag(CODE, Severity::Warning, ProofStatus::Proven, row, message));
        }
    }
    found
}

pub fn diagnostics<'v>(view: &'v RewriteIR<'v>, _origin: &Origin) -> Vec<Diagnostic> {
    view.rules.iter().map(|rule| Rule::new(view, rule)).flat_map(|row| row_warnings(&row)).collect()
}
