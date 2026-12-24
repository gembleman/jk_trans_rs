use super::{constructor, expect_args, parse_named, parse_quoted};
use crate::syntax::SyntaxError;
use crate::table_parse::{Piece, error_at};
use jk_trans_rules_ir::generate_schema::{FixedMode, Particle, SchemaEnum};
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_data::FollowFrame;

pub(super) fn parse_follow_frame<'s>(store: Store<'s>, piece: Piece) -> Result<FollowFrame<'s>, SyntaxError> {
    let built = constructor(piece)?;
    match built.name.text {
        "Focus" => {
            expect_args(&built, 1)?;
            parse_named(built.args[0], Particle::ALL, SchemaEnum::name, "particle").map(FollowFrame::Focus)
        }
        "Fixed" => {
            expect_args(&built, 2)?;
            let text = parse_quoted(store, built.args[0])?;
            let mode = parse_named(built.args[1], FixedMode::ALL, SchemaEnum::name, "fixing mode")?;
            Ok(FollowFrame::Fixed { text, mode })
        }
        _ => Err(error_at(built.name, "unknown FollowFrame (allowed: Focus·Fixed)")),
    }
}
