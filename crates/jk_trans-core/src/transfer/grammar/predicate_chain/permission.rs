use super::site::SiteCtx;
use super::*;

const RULE_PERMISSION_TE: &str = "chain.permission_te";
const RULE_TE_YOKATTA: &str = "chain.te_yokatta";
const PERMISSION_CONDITIONAL_SPAN: usize = 2;
const PERMISSION_CONDITIONAL_AFTER_MO_SPAN: usize = 3;
const TE_YOKATTA_SPAN: usize = 2;
const TE_YOKATTA_PAST_SPAN: usize = 3;

pub(super) fn permission_conditional(ctx: SiteCtx<'_, '_>, mo_yoroshii: bool) -> Proposal {
    let state = ctx.state;
    let permitted = Stem::layered(
        &state.baked_stem(),
        Layer::phrase(Join::A, "도 괜찮", PredKind::Descriptive).with_pred(PredOp::Permission),
    );
    let consumed = if mo_yoroshii { PERMISSION_CONDITIONAL_AFTER_MO_SPAN } else { PERMISSION_CONDITIONAL_SPAN };
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Stem(permitted),
        Edit::Other(RULE_PERMISSION_TE),
    ];
    Proposal::apply(state, ctx.input, consumed, edits, "PermissionTe")
}

pub(super) fn te_yokatta(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    if regrets_after(ctx, TE_YOKATTA_PAST_SPAN) {
        return regretted_permission(ctx);
    }
    let relieved = Stem::layered(&state.baked_stem(), Layer::phrase(Join::A, "서 다행이", PredKind::Copula));
    let consumed = if ctx.ta_aux_after(2) { TE_YOKATTA_PAST_SPAN } else { TE_YOKATTA_SPAN };
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Stem(relieved),
        Edit::Other(RULE_TE_YOKATTA),
    ];
    Proposal::apply(state, ctx.input, consumed, edits, "TeYokatta")
}

fn regrets_after(ctx: SiteCtx<'_, '_>, offset: usize) -> bool {
    let (Some(first), second) = (ctx.token_after(offset), ctx.token_after(offset + 1)) else {
        return false;
    };
    if !ctx.ta_aux_after(offset - 1) {
        return false;
    }
    let after = if first.is_surface(pos::CONJUNCTIVE_PARTICLE, "のに") {
        second
    } else if first.is_surface(pos::NOMINALIZING_PARTICLE, "の")
        && second.is_some_and(|particle| particle.is_surface(pos::PARTICLE, "に"))
    {
        ctx.token_after(offset + 2)
    } else {
        return false;
    };
    after.is_none() && !ctx.input.ctx.next.is_comma()
        || after.is_some_and(|token| token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::COMMA))
}

fn regretted_permission(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let permitted = Stem::layered(
        &state.baked_stem(),
        Layer::phrase(Join::A, "도 되", PredKind::Action).with_pred(PredOp::Permission),
    );
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Stem(permitted),
        Edit::Other(RULE_PERMISSION_TE),
    ];
    Proposal::apply(state, ctx.input, TE_YOKATTA_SPAN, edits, "PermissionTe")
}
