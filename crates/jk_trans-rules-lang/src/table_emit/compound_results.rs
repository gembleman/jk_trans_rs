use super::{IR, SCHEMA};
use crate::rust_text::{list, option_text, text};
use jk_trans_rules_ir::table_ir::{CompoundParticleIR, CompoundSuffixIR};

fn compound_suffix(found: &CompoundSuffixIR) -> String {
    format!(
        "{IR}::CompoundSuffixIR {{ shapes: {}, lead: {SCHEMA}::CparticleLead::{:?}, text: {}, passive_text: {}, focus: {} }}",
        list(found.shapes, |shape| format!("{SCHEMA}::CparticleShape::{shape:?}")),
        found.lead,
        text(found.text),
        option_text(found.passive_text),
        found.focus
    )
}

pub(super) fn compound_particle(found: &CompoundParticleIR) -> String {
    let kind = match found.kind {
        Some(kind) => format!("Some({SCHEMA}::CparticleKind::{kind:?})"),
        None => "None".to_string(),
    };
    format!(
        "{IR}::CompoundParticleIR {{ kind: {kind}, forms: {}, flags: {}, suffixes: {} }}",
        list(found.forms, |form| format!("{SCHEMA}::CparticleForm::{form:?}")),
        list(found.flags, |flag| format!("{SCHEMA}::CparticleFlag::{flag:?}")),
        list(found.suffixes, compound_suffix)
    )
}
