use super::error::{UnifiedError, not_lowered};
use super::hir::Item;

pub(super) fn reject_item(item: &Item, phase: &str, errors: &mut Vec<UnifiedError>) {
    errors.push(not_lowered(item.head(), &format!("{} of the {phase} stage", <&str>::from(item))));
}

pub(super) fn reject_kind(
    item: &Item,
    phase: &str,
    allowed: &str,
    errors: &mut Vec<UnifiedError>,
) {
    let kind = <&str>::from(item);
    errors.push(UnifiedError::at(item.head(), format!("the {phase} stage uses only {allowed} ({kind})")));
}
