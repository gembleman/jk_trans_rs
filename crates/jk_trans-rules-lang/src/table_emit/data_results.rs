use super::{SCHEMA, text};
use jk_trans_rules_ir::table_data::FollowFrame;

const DATA: &str = "jk_trans_rules_ir::table_data";

pub(super) fn follow_frame(found: &FollowFrame) -> String {
    let path = format!("{DATA}::FollowFrame");
    match found {
        FollowFrame::Focus(particle) => format!("{path}::Focus({SCHEMA}::Particle::{particle:?})"),
        FollowFrame::Fixed { text: word, mode } => {
            format!("{path}::Fixed {{ text: {}, mode: {SCHEMA}::FixedMode::{mode:?} }}", text(word))
        }
    }
}
