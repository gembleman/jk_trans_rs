use super::site::SiteCtx;
use super::*;

const RULE_CONSTRUCTION: &str = "chain.construction";
const RULE_KI_GA_SURU: &str = "chain.ki_ga_suru";
const RULE_SEEMING_DE_YOKATTA: &str = "chain.seeming_de_yokatta";
const RULE_APPEARANCE_DE_YOKATTA: &str = "chain.appearance_de_yokatta";
const KI_GA_SURU_SPAN: usize = 3;
const KI_GA_SURU_TE_KURU_SPAN: usize = 5;
const SEEMING_ONLY_SPAN: usize = 1;
const APPEARANCE_DE_YOKATTA_SPAN: usize = 4;
const SEEMING_DE_YOKATTA_SPAN: usize = 2;
const SEEMING_DE_YOKATTA_PAST_SPAN: usize = 3;

pub(super) fn ki_ga_suru(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let was_past = state.tense.effective() == Tense::Past;
    let baked = state.baked_stem();
    let plain_past_potential = was_past
        && state.head_is_potential_like
        && !matches!(state.stem.aux(), Some(AuxLayer::Potential { .. }));
    let base = if plain_past_potential { potential_stem(&baked) } else { baked };
    let honorific_progressive = state.stem.outer_layer().is_some_and(|layer| layer.op == LayerOp::ProgressiveHonorific);
    let negated_present = state.negated_teiru.is_some_and(|negated| negated.reading == TeiruNegReading::Present);
    let present_state = state.last == ChainTag::Progressive || honorific_progressive || negated_present;
    let join = if base.kind == PredKind::Action && !was_past && !present_state {
        Join::Eu
    } else {
        Join::Adnominal { past: was_past }
    };
    let seem = Stem::layered_regular(&base, seems_layer(join)).inherit_source(&base);
    let comes_to = ctx.token_after(KI_GA_SURU_SPAN).is_some_and(Token::is_te_de)
        && ctx
            .token_after(KI_GA_SURU_SPAN + 1)
            .is_some_and(|token| token.is_lemma(pos::VERB_NON_INDEPENDENT, "来る"));
    let (seem, span) = if comes_to {
        let become_so = Layer::phrase(Join::A, "지", PredKind::Action);
        (Stem::layered(&seem, become_so), KI_GA_SURU_TE_KURU_SPAN)
    } else {
        (seem, KI_GA_SURU_SPAN)
    };
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Stem(seem),
        Edit::Tense(Tense::NonPast),
        Edit::Other(RULE_KI_GA_SURU),
    ];
    Proposal::apply(state, ctx.input, span, edits, "KiGaSuru")
}

pub(super) fn seeming_only(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let dated = state.baked_tensed_stem();
    let is_limit = ctx.input.tokens[state.cursor].is_lemma(pos::ADVERBIAL_PARTICLE, "だけ");
    let measure = if is_limit { "ㄹ 뿐이" } else { "ㄹ 정도이" };
    let limited = Stem::layered_regular(&dated, Layer::phrase(Join::Eu, measure, PredKind::Copula));
    let edits = vec![
        Edit::Stem(limited),
        Edit::Tense(Tense::NonPast),
        Edit::Polarity(Polarity::Affirmative),
        Edit::Other(RULE_CONSTRUCTION),
    ];
    Proposal::apply(state, ctx.input, SEEMING_ONLY_SPAN, edits, "Seeming")
}

pub(super) fn seeming_de_yokatta(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let relieved = Stem::layered(&state.stem, Layer::phrase(Join::A, "서 다행이", PredKind::Copula));
    let consumed = if ctx.ta_aux_after(2) { SEEMING_DE_YOKATTA_PAST_SPAN } else { SEEMING_DE_YOKATTA_SPAN };
    let edits = vec![Edit::Stem(relieved), Edit::Other(RULE_SEEMING_DE_YOKATTA)];
    Proposal::apply(state, ctx.input, consumed, edits, "SeemingDeYokatta")
}

pub(super) fn appearance_de_yokatta(ctx: SiteCtx<'_, '_>) -> Proposal {
    let state = ctx.state;
    let base = state.baked_stem();
    let relieved = if base.kind == PredKind::Descriptive {
        Stem::layered(&base, Layer::phrase(Join::A, " 보여서 다행이", PredKind::Copula))
    } else {
        let appearance = Stem::layered_regular(&base, seems_layer(Join::Eu)).inherit_source(&base);
        Stem::layered(&appearance, Layer::phrase(Join::A, "서 다행이", PredKind::Copula))
    };
    let edits = vec![
        Edit::Polarity(Polarity::Affirmative),
        Edit::Stem(relieved),
        Edit::Other(RULE_APPEARANCE_DE_YOKATTA),
    ];
    Proposal::apply(state, ctx.input, APPEARANCE_DE_YOKATTA_SPAN, edits, "AppearanceDeYokatta")
}
