use crate::token::pos;
use super::*;

#[derive(Clone, Copy)]
struct ObligationNegHead {
    len: usize,
    polite: bool,
    past: bool,
}

pub fn follows_progressive_terminal(state: &ChainState, input: &ChainInput<'_>) -> bool {
    (state.cursor == 0 && input.head_is_verb_terminal())
        || input.token_before_or_none(state.cursor).is_some_and(|prev| {
            prev.form.is(JaForm::Terminal)
                && (prev.is_lemma(pos::AUX_VERB, "てる")
                    || (prev.is(pos::VERB) && prev.lemma.as_ref() == "居る"))
        })
}

fn benefactive_giver(stem: &Stem) -> Option<&'static str> {
    if stem.outer_is_benefactive() {
        Some("주")
    } else if stem.outer_is_benefactive_honorific() {
        Some("주시")
    } else {
        None
    }
}

pub fn benefactive_body(stem: &Stem) -> Option<&str> {
    stem.text.strip_suffix(benefactive_giver(stem)?)
}

pub struct KureEnding {
    tail: &'static str,
    spaced_tail: &'static str,
    kind: PredKind,
    asking: bool,
}

impl KureEnding {
    pub const GIVE: Self =
        Self { tail: "줄래", spaced_tail: " 줄래", kind: PredKind::Action, asking: true };
    pub const GIVE_ABILITY: Self =
        Self { tail: "줄 수 있", spaced_tail: " 줄 수 있", kind: PredKind::Existence, asking: false };
    const HONORIFIC: Self =
        Self { tail: "주실래", spaced_tail: " 주실래", kind: PredKind::Action, asking: true };
    pub const RECEIVE_ABILITY: Self = Self {
        tail: "주실 수 있",
        spaced_tail: " 주실 수 있",
        kind: PredKind::Existence,
        asking: false,
    };

    fn layer(&self, join: Join, tail: &'static str) -> Layer {
        let layer = Layer::phrase(join, tail, self.kind);
        let layer = if self.kind == PredKind::Existence {
            layer.with_pred(PredOp::Potential { sahen: false })
        } else {
            layer
        };
        if self.asking { layer.asking() } else { layer }
    }

    pub fn after(&self, base: &Stem) -> Stem {
        Stem::layered_regular(base, self.layer(Join::A, self.spaced_tail))
    }

    pub fn over_benefactive(&self, stem: &Stem) -> Option<Stem> {
        let inner = stem.without_outer_layer_replayed(LayerOp::Benefactive)?;
        Some(self.after(&inner))
    }

    pub fn over_text(&self, stem: &Stem, body: &str) -> Stem {
        let layer = self.layer(Join::Text, self.tail);
        Stem::layered_text_regular_over(stem, body, PredKind::Action, layer)
    }
}

pub fn kure_casual_stem(state: &ChainState, input: &ChainInput<'_>) -> Stem {
    let prev = &input.tokens[state.cursor - 1];
    let ending = if prev.lemma.as_ref() == "呉れる" {
        KureEnding::GIVE
    } else if prev.lemma.as_ref() == "下さる" {
        KureEnding::HONORIFIC
    } else if prev.lemma_before_choice() == "頂く" {
        KureEnding::RECEIVE_ABILITY
    } else {
        KureEnding::GIVE_ABILITY
    };
    ending.over_benefactive(&state.stem).unwrap_or_else(|| {
        ending.over_text(&state.stem, benefactive_body(&state.stem).unwrap_or_default())
    })
}

pub fn kure_polite_stem(state: &ChainState) -> Stem {
    Stem::layered_text_regular_over(
        &state.stem,
        benefactive_body(&state.stem).unwrap_or_default(),
        PredKind::Action,
        Layer::phrase(Join::Text, "주시겠", PredKind::Action),
    )
}

fn is_de_wa(de: &Token, wa: &Token) -> bool {
    (de.is_surface(pos::CASE_PARTICLE, "で") || de.is_da_aux())
        && wa.is_lemma(pos::BINDING_PARTICLE, "は")
}

fn is_nai_spelling(token: &Token) -> bool {
    token.is_nai_adjective() && token.surface.as_ref() == "ない"
}

fn is_nakatta(nai: &Token, ta: &Token) -> bool {
    nai.is_nai_adjective() && nai.surface.as_ref() == "なかっ" && ta.is_ta_aux()
}

fn is_ari_masen(ari: &Token, masu: &Token, zu: &Token) -> bool {
    ari.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && masu.is_masu()
        && zu.is_lemma(pos::AUX_VERB, "ず")
}

fn negative_head(rest: &[Token]) -> Option<ObligationNegHead> {
    let is_ja = Token::is_fused_copula;
    let is_bare_de = |t: &Token| t.is_de_copula();
    match rest {
        [de, wa, nai, ..] if is_de_wa(de, wa) && is_nai_spelling(nai) => {
            Some(ObligationNegHead { len: 3, polite: false, past: false })
        }
        [ja, nai, ..] if is_ja(ja) && is_nai_spelling(nai) => {
            Some(ObligationNegHead { len: 2, polite: false, past: false })
        }
        [de, nai, ..] if is_bare_de(de) && is_nai_spelling(nai) => {
            Some(ObligationNegHead { len: 2, polite: false, past: false })
        }
        [de, wa, nai, ta, ..] if is_de_wa(de, wa) && is_nakatta(nai, ta) => {
            Some(ObligationNegHead { len: 4, polite: false, past: true })
        }
        [ja, nai, ta, ..] if is_ja(ja) && is_nakatta(nai, ta) => {
            Some(ObligationNegHead { len: 3, polite: false, past: true })
        }
        [de, wa, a, m, n, ..] if is_de_wa(de, wa) && is_ari_masen(a, m, n) => {
            Some(ObligationNegHead { len: 5, polite: true, past: false })
        }
        [ja, a, m, n, ..] if is_ja(ja) && is_ari_masen(a, m, n) => {
            Some(ObligationNegHead { len: 4, polite: true, past: false })
        }
        _ => None,
    }
}

pub fn obligation_neg_head(rest: &[Token], past: bool) -> Option<(usize, bool)> {
    let ja_then_no = |len: usize| {
        Token::is_fused_copula(&rest[0]) && rest.get(len).is_some_and(|t| t.is(pos::NOMINALIZING_PARTICLE))
    };
    negative_head(rest)
        .filter(|head| !ja_then_no(head.len))
        .filter(|head| head.past == past)
        .map(|head| (head.len + 1, head.polite))
}

pub fn after_token_plain_nominal(input: &ChainInput<'_>) -> bool {
    input.after_token.is_some_and(|head| {
        (head.is(pos::NOUN) || head.is(pos::PRONOUN))
            && !semantic_class::has_sym(head.lemma.sym(), SemClass::PcAfterTokenPlainNominal)
    })
}

pub fn plain_guess_final_here(state: &ChainState, input: &ChainInput<'_>) -> bool {
    crate::transfer::grammar::tail::darou::plain_guess_final(
        &input.tokens[state.cursor],
        input.ctx.next.is_final(),
        &input.ctx.next.site,
        input.ctx.next.sentence.wh_scope_before,
        input.ctx.next.darou_guess(),
    )
}

pub fn literary_guess_here(state: &ChainState, input: &ChainInput<'_>) -> bool {
    crate::transfer::grammar::tail::darou::literary_guess(
        &input.tokens[state.cursor],
        &input.ctx.next.site,
        input.ctx.next.sentence.wh_scope_before,
        input.ctx.next.sentence.wh_wonder_before,
    )
}

fn neg_past_adnominal(state: &ChainState, input: &ChainInput<'_>) -> Option<Inflection> {
    let (ending, rule_id) = adnominal_kind_before(input.next_first());
    Some(state.inflection(ending, rule_id).with_tense(Tense::Past))
}

pub fn inflection_of(
    function: jk_trans_rules_ir::chain_ir::InflFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Inflection> {
    use jk_trans_rules_ir::chain_ir::InflFn;
    match function {
        InflFn::NegPastAdnominal => neg_past_adnominal(state, input),
    }
}

pub fn wonder_to_ending(state: &ChainState, input: &ChainInput<'_>) -> FrameEnding {
    wonder_idiom_conn(state, input).unwrap_or_else(|| wonder_conn(state, input))
}
