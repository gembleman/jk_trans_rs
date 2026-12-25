use crate::transfer::grammar::predicate_chain::ArgumentShift;
use super::*;
use crate::transfer::layers::join_a;

struct TeProbe<'a> {
    input: &'a ChainInput<'a>,
    state: &'a ChainState,
    stem: &'a Stem,
    second: &'a Token,
}

type TeStage = fn(&TeProbe) -> Option<AuxMatch>;

const TE_STAGES: &[TeStage] = &[
    compound_motion,
    hoshii_garu,
    hoshii_continuative,
    mawaru_around,
    miseru_show_off,
    yagaru,
    kureru_then_yaru,
    hoshii_wish,
    receive_permission,
    humble_receive,
    morau_tai,
    receive_morau,
];

const HOSHII_CONTINUATIVE_STAGES: &[TeStage] = &[
    hoshii_ha_mo_tail,
    hoshii_not_clause,
    hoshii_not_past,
    hoshii_te,
    hoshii_naru,
];

impl<'a> TeProbe<'a> {
    fn token_after(&self, offset: usize) -> Option<&'a Token> {
        self.input.tokens.get(self.state.cursor + offset)
    }

    fn host(&self) -> Option<&'a Token> {
        match self.state.cursor.checked_sub(1) {
            Some(before) => self.input.tokens.get(before),
            None => self.input.content.last(),
        }
    }
}

pub fn te_auxiliary_from_raw(
    input: &ChainInput<'_>,
    state: &ChainState,
) -> Option<AuxMatch> {
    let stem = &state.stem;
    let first = input.tokens.get(state.cursor)?;
    if first.is_te_de() {
        let second = input.tokens.get(state.cursor + 1)?;
        let probe = TeProbe { input, state, stem, second };
        if let Some(found) = TE_STAGES.iter().find_map(|stage| stage(&probe)) {
            return Some(found);
        }
        return te_auxiliary_verb_from(&probe);
    }
    if first.is(pos::AUX_VERB) && semantic_class::has_sym(first.lemma.sym(), SemClass::ChauContracted) {
        let new_stem = Stem::layered(stem, completive_layer(stem));
        let ops = ContractedAuxOps { plain: "Completive", potential: "CompletivePotential" };
        return Some(contracted_aux_result(new_stem, input, state, ops));
    }
    if first.is_lemma(pos::AUX_VERB, "とく") {
        let ops = ContractedAuxOps { plain: "Preparative", potential: "PreparativePotential" };
        return Some(contracted_aux_result(preparative_stem(stem), input, state, ops));
    }
    None
}

fn goes_and_returns(probe: &TeProbe) -> bool {
    probe.second.lemma.as_ref() == "行く"
        && probe.token_after(2).is_some_and(Token::is_te_de)
        && probe.token_after(3).is_some_and(|back| back.is_lemma(pos::VERB_NON_INDEPENDENT, "来る"))
}

fn takes_along(stem: &Stem) -> bool {
    stem.text.ends_with("데리")
}

fn te_auxiliary_verb_from(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.state.argument_shift == ArgumentShift::AgentToSubject
        && !takes_along(probe.stem)
        && let Some((moved, op)) = moves_after_agent_acts(probe.second, probe.stem, goes_and_returns(probe))
    {
        let consumed = if goes_and_returns(probe) { 4 } else { 2 };
        return Some(AuxMatch::new(moved, consumed, op));
    }
    let polite_follows = probe
        .token_after(2)
        .is_some_and(|t| t.is_masu());
    let giver_honored = probe.input.ctx.scope.agent_ni_honored;
    let after = probe.input.tokens.get(probe.state.cursor + 2..).unwrap_or_default();
    let hit = te_auxiliary_verb(
        probe.host(),
        probe.second,
        probe.stem,
        polite_follows,
        giver_honored,
        after,
        probe.input,
    )?;
    Some(AuxMatch::new(hit.stem, 2, hit.op).with_source_benefactive(hit.source_benefactive))
}

fn compound_motion(probe: &TeProbe) -> Option<AuxMatch> {
    let (input, state) = (probe.input, probe.state);
    if state.cursor == 0
        && let Some(head) = input.head_single_token
        && let Some((new_stem, op)) =
            compound_motion_override(head, probe.second, input.prev_last())
    {
        let (new_stem, op) = directional_potential(probe.second, new_stem, op);
        return Some(AuxMatch::new(new_stem, 2, op));
    }
    None
}

fn hoshii_garu(probe: &TeProbe) -> Option<AuxMatch> {
    let (second, stem) = (probe.second, probe.stem);
    if second.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
        && second.form.is_plain(JaForm::Stem)
        && probe
            .token_after(2)
            .is_some_and(|garu| garu.is_lemma(pos::SUFFIX_VERBAL, "がる"))
    {
        let new_stem = match benefactive_absorbed_base(stem) {
            Some((base, spaced)) => {
                let row = if spaced {
                    desire::named::HOPE_TE_HOSHIGARU_SPACED
                } else {
                    desire::named::HOPE_TE_HOSHIGARU_BARE
                };
                Stem::layered_regular(&base, desire_layer(row))
            }
            None => Stem::layered_regular(stem, desire_layer(desire::named::HOPE_TE_HOSHIGARU)),
        };
        return Some(AuxMatch::new(new_stem, 3, "DesiderativeBenefactiveGaru"));
    }
    None
}

fn hoshii_continuative(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.second.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい")
        && probe.second.form.is_plain(JaForm::Continuative)
    {
        return HOSHII_CONTINUATIVE_STAGES.iter().find_map(|stage| stage(probe));
    }
    None
}

fn hoshii_ha_mo_tail(probe: &TeProbe) -> Option<AuxMatch> {
    let stem = probe.stem;
    let ha = probe.token_after(2)?;
    if !ha.is_ha_or_mo() {
        return None;
    }
    let fourth = probe.token_after(3)?;
    let particle = if ha.surface.as_ref() == "は" { "는" } else { "도" };
    if fourth.is_nai_adjective()
        && fourth.form.function.ends_clause()
    {
        let tail = format!(" 주길 바라지{particle} 않");
        let layer = Layer::phrase_owned(Join::A, tail, PredKind::Action);
        let new_stem = Stem::layered_regular(stem, layer);
        return Some(AuxMatch::new(new_stem, 4, "DesiderativeBenefactiveHaNai"));
    }
    if fourth.is_nai_adjective() && fourth.form == CForm::CONTINUATIVE_SOKUONBIN {
        let new_stem = Stem::layered_regular(stem, hope_negation_layer(particle));
        return Some(AuxMatch::new(new_stem, 4, "DesiderativeBenefactiveHaNai"));
    }
    if fourth.is(pos::VERB)
        && fourth.lemma.as_ref() == "有る"
        && fourth.form.is_stem_continuative()
        && let Some(masu) = probe.token_after(4)
        && let Some(n) = probe.token_after(5)
        && masu.is_masu()
        && n.is_lemma(pos::AUX_VERB, "ず")
    {
        let new_stem = Stem::layered_regular(stem, hope_negation_layer(particle));
        return Some(AuxMatch::new(new_stem, 6, "DesiderativeBenefactiveHaNaiPolite"));
    }
    if fourth.is(pos::VERB)
        && fourth.lemma.as_ref() == "有る"
        && fourth.form.function.ends_clause()
    {
        let tail = format!(" 주길 바라기{particle} 하");
        let layer = Layer::phrase_owned(Join::A, tail, PredKind::Action);
        let new_stem = Stem::layered_regular(stem, layer);
        return Some(AuxMatch::new(new_stem, 4, "DesiderativeBenefactiveHaAru"));
    }
    None
}

fn hoshii_not_clause(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.token_after(2).is_some_and(|t| {
        t.is_nai_adjective()
            && t.form.function.ends_clause()
    }) {
        let layer = desire_layer(desire::named::HOPE_TE_HOSHIKUNAI);
        let new_stem = Stem::layered_regular(probe.stem, layer);
        return Some(AuxMatch::new(new_stem, 3, "DesiderativeBenefactiveNot"));
    }
    None
}

fn hoshii_not_past(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.token_after(2).is_some_and(|t| {
        t.is_nai_adjective()
            && t.form == CForm::CONTINUATIVE_SOKUONBIN
            && probe.token_after(3).is_some_and(|ta| {
                ta.is_ta_aux() && ta.form.function.ends_clause()
            })
    }) {
        let negated = negate_stem_layered(probe.stem);
        let layer = desire_layer(desire::named::HOPE_NAIDE_HOSHII);
        return Some(AuxMatch::new(
            Stem::layered_regular(&negated, layer),
            3,
            "DesiderativeBenefactiveNot",
        ));
    }
    None
}

fn hoshii_te(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.token_after(2).is_some_and(Token::is_te_de) {
        let layer = desire_layer(desire::named::HOPE_TE_HOSHII);
        return Some(AuxMatch::new(
            Stem::layered_regular(probe.stem, layer),
            2,
            "DesiderativeBenefactive",
        ));
    }
    None
}

fn hoshii_naru(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.token_after(2).is_none()
        && probe.input.next_first().is_some_and(|t| t.lemma.as_ref() == "成る")
    {
        let new_stem = Stem::layered_regular(probe.stem, desire_layer(desire::named::HOPE_TE_HOSHIKUNARU));
        return Some(AuxMatch::new(new_stem, 2, "DesiderativeBenefactiveNaru"));
    }
    None
}

fn mawaru_around(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.second.is_lemma(pos::VERB_NON_INDEPENDENT, "回る") {
        let (input, state) = (probe.input, probe.state);
        let is_miru = state.cursor == 0
            && input.head_single_token.is_some_and(|head| head.lemma.as_ref() == "見る");
        if is_miru {
            return Some(AuxMatch::new(Stem::new("둘러보", PredKind::Action), 2, "MawaruAround"));
        }
        let layer = Layer::phrase(Join::Eu, "며 돌아다니", PredKind::Action);
        return Some(AuxMatch::new(Stem::layered(probe.stem, layer), 2, "MawaruAround"));
    }
    None
}

const SHOW_GLOSS: &str = "보이";

fn miseru_show_off(probe: &TeProbe) -> Option<AuxMatch> {
    if probe.second.is_lemma(pos::VERB_NON_INDEPENDENT, "見せる") {
        let shows_already = probe.stem.text.ends_with(SHOW_GLOSS)
            && probe.input.content.last().is_some_and(|head| head.lemma.as_ref() != "見せる");
        if shows_already {
            return Some(AuxMatch::new(probe.stem.clone(), 2, "ShowOff"));
        }
        let kara_follows = probe
            .token_after(2)
            .is_some_and(|t| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "から"));
        let layer = if kara_follows {
            Layer::phrase(Join::A, " 보일 테", PredKind::Descriptive)
        } else {
            Layer::te_aux(TeAuxKind::Show)
        };
        return Some(AuxMatch::new(Stem::layered(probe.stem, layer), 2, "ShowOff"));
    }
    None
}

fn yagaru(probe: &TeProbe) -> Option<AuxMatch> {
    let second = probe.second;
    if second.is_lemma(pos::AUX_VERB, "やがる") && !second.form.is(JaForm::Imperative) {
        let new_stem = Stem::layered(probe.stem, Layer::te_aux(TeAuxKind::Yagaru));
        return Some(AuxMatch::new(new_stem, 2, "TeYagaru"));
    }
    None
}

fn kureru_then_yaru(probe: &TeProbe) -> Option<AuxMatch> {
    let (input, state, second) = (probe.input, probe.state, probe.second);
    if state.cursor == 0
        && second.is(pos::VERB)
        && second.has_give_benefactive_lemma()
        && input.content.last().is_some_and(|verb| verb.lemma.as_ref() == "呉れる")
    {
        let given = AuxMatch::new(probe.stem.clone(), 2, "Benefactive");
        return Some(given.with_source_benefactive(true));
    }
    None
}

fn hoshii_wish(probe: &TeProbe) -> Option<AuxMatch> {
    let second = probe.second;
    if second.is(pos::ADJECTIVE)
        && second.lemma.as_ref() == "欲しい"
        && (second.form.function.ends_clause() || second.form == CForm::CONTINUATIVE_SOKUONBIN)
    {
        let tries = probe.state.cursor.checked_sub(1).is_some_and(|before| {
            probe.input.tokens[before].is_lemma(pos::VERB_NON_INDEPENDENT, "見る")
        });
        let head = if tries {
            crate::hangul::set_last_jong(&probe.stem.a_form(), crate::hangul::jong::SS) + "으면"
        } else {
            join_a(probe.stem, " 줬으면")
        };
        let after = &probe.input.tokens[probe.state.cursor + 2..];
        return Some(AuxMatch::new(
            desiderative_stem(probe.stem, &head, second, after),
            2,
            "DesiderativeBenefactive",
        ));
    }
    None
}

fn morau_tai(probe: &TeProbe) -> Option<AuxMatch> {
    let (second, stem) = (probe.second, probe.stem);
    if second.is_receive_benefactive_aux()
        && second.form.is_stem_continuative()
        && !matches!(stem.text.as_str(), "빌려주" | "돌려주")
        && let Some(want) = probe.token_after(2)
        && want.is_lemma(pos::AUX_VERB, "たい")
    {
        let giver = if second.lemma_before_choice() == "頂く" { "주셨으면" } else { "줬으면" };
        let after = &probe.input.tokens[probe.state.cursor + 3..];
        return morau_tai_positive(probe, want, after, giver)
            .or_else(|| morau_tai_negative(probe, want, after))
            .or_else(|| morau_tai_arimasen(probe, want, after));
    }
    None
}

fn morau_tai_positive(
    probe: &TeProbe,
    want: &Token,
    after: &[Token],
    giver: &str,
) -> Option<AuxMatch> {
    let stem = probe.stem;
    let te_follow = want.form.is_plain(JaForm::Continuative) && after.first().is_some_and(Token::is_te_de);
    if te_follow || want.form.function.ends_clause() || want.form == CForm::CONTINUATIVE_SOKUONBIN {
        let inner = if let Some((base, spaced)) = benefactive_absorbed_base(stem) {
            let tail = if spaced { format!(" {giver}") } else { giver.to_string() };
            Stem::layered_regular(&base, Layer::phrase_owned(Join::Text, tail, PredKind::Action))
        } else {
            Stem::layered_regular(
                stem,
                Layer::phrase_owned(Join::A, format!(" {giver}"), PredKind::Action),
            )
        };
        let past_tail = want.form == CForm::CONTINUATIVE_SOKUONBIN
            && after
                .first()
                .is_some_and(|t| t.is_ta_aux() && t.form.function.ends_clause());
        let outer = if past_tail || te_follow || giver == "주셨으면" {
            desire_layer(desire::named::HOPE_HOSHII_TA)
        } else {
            desire_layer(desire::named::HOPE_HOSHII_GYEOT)
        };
        let op = if giver == "줬으면" { "DesiderativeBenefactive" } else { "DesiderativeBenefactiveHonorific" };
        return Some(AuxMatch::new(Stem::layered_regular(&inner, outer), 3, op));
    }
    None
}

fn morau_tai_negative(probe: &TeProbe, want: &Token, after: &[Token]) -> Option<AuxMatch> {
    let stem = probe.stem;
    let past_not = after.first().is_some_and(|t| {
        t.is_nai_adjective()
            && t.form == CForm::CONTINUATIVE_SOKUONBIN
            && after.get(1).is_some_and(|ta| {
                ta.is_ta_aux() && ta.form.function.ends_clause()
            })
    });
    if want.form.is_plain(JaForm::Continuative)
        && (past_not
            || after.first().is_some_and(|t| {
                t.is_nai_adjective()
                    && t.form.function.ends_clause()
            }))
    {
        let negated = negated_give_stem(stem);
        let tail = if past_not {
            desire_layer(desire::named::HOPE_NAIDE_HOSHII)
        } else {
            desire_layer(desire::named::HOPE_NAIDE_HOSHII_GYEOT)
        };
        return Some(AuxMatch::new(
            Stem::layered_regular(&negated, tail),
            4,
            "DesiderativeBenefactiveNot",
        ));
    }
    None
}

fn negated_give_stem(stem: &Stem) -> Stem {
    let given = if benefactive_absorbed_base(stem).is_some() {
        stem.clone()
    } else {
        Stem::layered_regular(stem, benefactive_layer(benefactive::named::GIVE_TE))
    };
    negate_stem_layered(&given)
}

fn morau_tai_arimasen(probe: &TeProbe, want: &Token, after: &[Token]) -> Option<AuxMatch> {
    if want.form.is_plain(JaForm::Continuative) && is_arimasen_negation(after) {
        let tail = desire_layer(desire::named::HOPE_NAIDE_HOSHII_GYEOT);
        let negated = Stem::layered_regular(&negated_give_stem(probe.stem), tail);
        return Some(AuxMatch::new(negated, 6, "DesiderativeBenefactiveNotPolite"));
    }
    None
}

fn is_arimasen_negation(after: &[Token]) -> bool {
    let [ari, masu, nu, ..] = after else {
        return false;
    };
    ari.is_lemma(pos::VERB_NON_INDEPENDENT, "有る")
        && ari.form.is_stem_continuative()
        && masu.is_masu_irrealis()
        && (nu.is_lemma(pos::AUX_VERB, "ず") || nu.is_lemma(pos::AUX_VERB, "ぬ"))
        && nu.form.function.ends_clause()
}

fn receive_permission(probe: &TeProbe) -> Option<AuxMatch> {
    let (permit, consumed) =
        receive_permission_stem(probe.input, probe.state, probe.second, probe.stem)?;
    Some(AuxMatch::new(permit, consumed, "PermissionReceive"))
}

fn humble_receive(probe: &TeProbe) -> Option<AuxMatch> {
    let (humble, op) = humble_receive_stem(probe.input, probe.state, probe.second, probe.stem)?;
    Some(AuxMatch::new(humble, 2, op))
}

fn receive_morau(probe: &TeProbe) -> Option<AuxMatch> {
    let received = receive_morau_stem(probe.input, probe.state, probe.second)?;
    Some(AuxMatch::new(received, 2, "ReceiveMorau"))
}
