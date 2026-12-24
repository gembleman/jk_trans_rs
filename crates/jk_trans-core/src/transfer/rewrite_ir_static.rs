use std::sync::OnceLock;

use jk_trans_rules_ir::ir_codec::{OwnedCommonView, decode_common, decode_validated_stage};

use crate::rewrite_ir::{CommonView, OwnedRewriteIR, RewriteIR, StageKind};
use crate::rules_data::baked_rules_data;

const EMBEDDED_IR: &str = "the IR bytes embedded in the build are read and verified";

static LEXICAL: OnceLock<RewriteIR<'static>> = OnceLock::new();
static ANALYSIS: OnceLock<RewriteIR<'static>> = OnceLock::new();
static GRAMMAR: OnceLock<RewriteIR<'static>> = OnceLock::new();
static BRANCH: OnceLock<RewriteIR<'static>> = OnceLock::new();
static COMMON: OnceLock<CommonView<'static>> = OnceLock::new();

fn decoded_stage(bytes: &[u8]) -> RewriteIR<'static> {
    let owned: &'static OwnedRewriteIR = Box::leak(Box::new(decode_validated_stage(bytes).expect(EMBEDDED_IR)));
    owned.view()
}

fn decoded_common(bytes: &[u8]) -> CommonView<'static> {
    let owned: &'static OwnedCommonView = Box::leak(Box::new(decode_common(bytes).expect(EMBEDDED_IR)));
    owned.view()
}

fn stage_bytes(stage: StageKind) -> &'static [u8] {
    let data = baked_rules_data();
    match stage {
        StageKind::Lexical => data.rewrite_lexical,
        StageKind::Analysis => data.rewrite_analysis,
        StageKind::Grammar => data.rewrite_grammar,
        StageKind::Branch => data.rewrite_branch,
    }
}

pub fn baked_stage_view(stage: StageKind) -> &'static RewriteIR<'static> {
    let view = match stage {
        StageKind::Lexical => &LEXICAL,
        StageKind::Analysis => &ANALYSIS,
        StageKind::Grammar => &GRAMMAR,
        StageKind::Branch => &BRANCH,
    };
    view.get_or_init(|| decoded_stage(stage_bytes(stage)))
}

pub fn with_released_baked_stage<R>(
    stage: StageKind,
    read: impl FnOnce(&'static str, &RewriteIR<'_>) -> R,
) -> R {
    let mut owned = decode_validated_stage(stage_bytes(stage)).expect(EMBEDDED_IR);
    let pool: &'static str = Box::leak(std::mem::take(&mut owned.pool).into_boxed_str());
    read(pool, &RewriteIR { pool, ..owned.view() })
}

pub fn baked_common_view() -> &'static CommonView<'static> {
    COMMON.get_or_init(|| decoded_common(baked_rules_data().rewrite_common))
}
