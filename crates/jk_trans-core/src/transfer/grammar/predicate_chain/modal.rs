use crate::token::{joined_surface, pos, CopulaForm};
use super::*;
use super::stage_hooks::KureEnding;
use jk_trans_rules_ir::chain_ir::StageFn;

const RULE_CONSTRUCTION: &str = "chain.construction";
const KOTO_DECISION_POLITE_LEN: usize = 4;
const CHA_IYA_FUSED_COPULA_AT: usize = 2;
const CHA_IYA_SPLIT_COPULA_AT: usize = 3;
const RULE_OBLIGATION_RENYOU: &str = "chain.obligation_renyou";
const RULE_OBLIGATION2_GENERAL: &str = "chain.obligation2_general";
const RULE_OBLIGATION_CASUAL: &str = "chain.obligation_casual";
const SHIKA_NAI_SOU_LEN: usize = 3;

pub fn itadaki_potential_negative_question_stage(
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let Some(AuxLayer::Potential { base_end, .. }) = state.stem.aux() else {
        return None;
    };
    let base = state.stem.text[..base_end].trim_end();
    let si_base = crate::hangul::set_last_jong(base, crate::hangul::jong::NONE);
    let pre_si = si_base.strip_suffix('시')?;
    let with_ju = if state.stem.inner_is_benefactive() {
        pre_si.to_string()
    } else {
        format!("{} 주", Stem::new(pre_si, PredKind::Action).a_form())
    };
    if state.cursor > 0 && input.tokens[state.cursor - 1].lemma.as_ref() == "貰う" {
        let benefactive = Stem::regular(with_ju, PredKind::Action)
            .derived_from(&state.stem)
            .marked(PredOp::Benefactive);
        return Some(Proposal::Done(
            Stem::layered_regular(
                &benefactive,
                ability_layer(ability::named::CAN_HONORIFIC),
            ),
            Inflection::plain(FrameEnding::WONDER, "chain.moraeru_potential_negative_question")
                .with_polite(true),
            vec![Note::new(state.cursor, input.tokens.len(), "MoraeruPotentialNegativeQuestion")],
        ));
    }
    let new_stem = Stem::layered_text_regular_over(
        &state.stem,
        &with_ju,
        PredKind::Action,
        Layer::phrase(Join::Text, "시겠", PredKind::Action),
    );
    let rule_id = "chain.itadaki_potential_negative_question";
    Some(Proposal::Done(
        new_stem,
        Inflection::plain(FrameEnding::QUESTION, rule_id).with_polite(true),
        vec![Note::new(state.cursor, input.tokens.len(), "ItadakiPotentialNegativeQuestion")],
    ))
}

pub fn kure_plain_question_request(
    state: &ChainState,
    input: &ChainInput<'_>,
    stem: &Stem,
    last: &Token,
) -> Option<Proposal> {
    debug_assert!(semantic_class::has_exact_lemma(last, SemClass::KureMoraiLemma));
    let ending = if last.lemma.as_ref() == "呉れる" {
        KureEnding::GIVE
    } else {
        KureEnding::GIVE_ABILITY
    };
    let new_stem = match ending.over_benefactive(stem) {
        Some(over) => over,
        None => {
            let body = stem.text.get(..stem.text.len().saturating_sub('주'.len_utf8()))?;
            ending.over_text(stem, body)
        }
    };
    Some(Proposal::Done(
        new_stem,
        Inflection::plain(FrameEnding::QUESTION, "chain.kure_plain_question_request"),
        vec![Note::new(state.cursor, input.tokens.len(), "KurePlainQuestionRequest")],
    ))
}

pub fn is_stretched(token: &Token) -> bool {
    token.mark.elongated
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KotoAuxKind {
    None,
    Completion,
    Progressive,
    Oku,
    Negation,
}

pub fn koto_experience_stage(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let (aux_len, kind) = match function {
        StageFn::KotoExperiencePast => (0, KotoAuxKind::None),
        StageFn::KotoExperienceCompletion => (1, KotoAuxKind::Completion),
        StageFn::KotoExperienceProgressive => (1, KotoAuxKind::Progressive),
        StageFn::KotoExperiencePreparative => (1, KotoAuxKind::Oku),
        StageFn::KotoExperienceCompletionTe => (2, KotoAuxKind::Completion),
        StageFn::KotoExperienceProgressiveTe => (2, KotoAuxKind::Progressive),
        StageFn::KotoExperiencePreparativeTe => (2, KotoAuxKind::Oku),
        StageFn::KotoExperienceNegation => (1, KotoAuxKind::Negation),
        _ => return None,
    };
    koto_experience_tail(state, input, aux_len, kind)
}

fn koto_experience_tail(
    state: &ChainState,
    input: &ChainInput<'_>,
    aux_len: usize,
    kind: KotoAuxKind,
) -> Option<Proposal> {
    let after = &input.tokens[state.cursor + aux_len..];
    let base = match kind {
        KotoAuxKind::None | KotoAuxKind::Completion => state.stem.clone(),
        KotoAuxKind::Progressive => Stem::layered_regular(&state.stem, Layer::progressive()),
        KotoAuxKind::Oku => Stem::layered(&state.stem, Layer::te_aux(TeAuxKind::Preparative)),
        KotoAuxKind::Negation => super::te_aux::lexical_negation_stem(&state.stem, super::te_aux::UnknownStem::Moreu)
            .unwrap_or_else(|| negate_stem_layered(&state.stem)),
    };
    let cues = match kind {
        KotoAuxKind::Negation => KotoCues {
            sometimes: input.ctx.prev.koto_sometimes_before(),
            object: input.ctx.prev.koto_object_before(),
            host_negated: true,
            ..KotoCues::default()
        },
        _ => KotoCues::default(),
    };
    let AuxMatch { stem: new_stem, consumed: len, op, .. } = koto_existence_from(after, &base, cues)?;
    Transition::new(
        state,
        input,
        aux_len + len,
        vec![Edit::Stem(new_stem), Edit::Other(RULE_CONSTRUCTION)],
        op,
    )
    .map(Proposal::Apply)
}

pub fn koto_decision_resolve_polite(state: &ChainState) -> Proposal {
    let decision = Layer::phrase(Join::Go, "기로 하", PredKind::Action);
    let decided = Stem::layered(&state.baked_stem(), decision);
    let will = Stem::layered_regular(&decided, Layer::gyeot(Join::Text, PredKind::Action));
    let inflection = Inflection::plain(FrameEnding::DECLARATIVE, RULE_CONSTRUCTION)
        .with_polarity(Polarity::Affirmative)
        .with_polite(true);
    let note = Note::new(state.cursor, state.cursor + KOTO_DECISION_POLITE_LEN, "Decision");
    Proposal::Done(will, inflection, vec![note])
}

pub fn construction_stage(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    let found = construction_from(
        function,
        input,
        input.tokens,
        state.cursor,
        &state.stem,
        input.move_verb_stem.as_ref(),
        chai_head_lemma(input.content),
    )?;
    Some(construction_proposal(state, input, found))
}

fn construction_proposal(state: &ChainState, input: &ChainInput<'_>, found: Construction) -> Proposal {
    let Construction { stem: new_stem, consumed, op, necessity } = found;
    if let Some(done) = renyou_nai_done(state, input, &new_stem, consumed, op, necessity.is_some()) {
        return done;
    }
    let mut edits = vec![Edit::Stem(new_stem), Edit::Other(RULE_CONSTRUCTION)];
    if necessity.as_ref().is_some_and(|found| found.form.is_casual()) {
        edits.push(Edit::AllowBareCopula(true));
    }
    if necessity.as_ref().is_some_and(|found| found.polite) || op == "PermissionPolite" {
        edits.push(Edit::Polite(true));
    }
    Proposal::apply(state, input, consumed, edits, op)
}

pub fn construction_cha_iya(
    state: &ChainState,
    input: &ChainInput<'_>,
    split_iya: bool,
) -> Proposal {
    let copula_at = if split_iya { CHA_IYA_SPLIT_COPULA_AT } else { CHA_IYA_FUSED_COPULA_AT };
    let copula = input.tokens.get(state.cursor + copula_at);
    let copula_is = |form| copula.is_some_and(|token| token.is_copula(form));
    let (consumed, polite, label) = if copula_is(CopulaForm::Plain) {
        (copula_at + 1, false, "Prohibition")
    } else if copula_is(CopulaForm::Polite) {
        (copula_at + 1, true, "ProhibitionPolite")
    } else {
        (copula_at, false, "Prohibition")
    };
    let refused = Stem::layered_regular(
        &state.stem,
        Layer::new(LayerOp::Condition, Join::Eu, "면 싫", PredKind::Descriptive),
    );
    let mut edits = vec![Edit::Stem(refused), Edit::Other(RULE_CONSTRUCTION)];
    if polite {
        edits.push(Edit::Polite(true));
    }
    Proposal::apply(state, input, consumed, edits, label)
}

#[derive(Clone, Copy)]
enum NakuFocus {
    Ha,
    Mo,
}

impl NakuFocus {
    fn particle(self) -> &'static str {
        match self {
            NakuFocus::Ha => "は",
            NakuFocus::Mo => "も",
        }
    }

    fn stem(self, base: &Stem) -> Stem {
        match self {
            NakuFocus::Ha => naku_ha_nai_stem(base),
            NakuFocus::Mo => naku_mo_nai_stem(base),
        }
    }

    fn mid_label(self) -> &'static str {
        match self {
            NakuFocus::Ha => "NakuHaNai",
            NakuFocus::Mo => "NakuMoNai",
        }
    }

    fn construction_label(self, polite: bool) -> &'static str {
        match (self, polite) {
            (NakuFocus::Ha, false) => "NakuHaNai",
            (NakuFocus::Ha, true) => "NakuHaNaiPolite",
            (NakuFocus::Mo, false) => "NakuMoNai",
            (NakuFocus::Mo, true) => "NakuMoNaiPolite",
        }
    }
}

fn naku_construction(
    state: &ChainState,
    input: &ChainInput<'_>,
    focus: NakuFocus,
) -> Option<Proposal> {
    let tail = input.tokens.get(state.cursor..)?;
    let (consumed, polite) = match_naku_ha_mo_nai(tail, focus.particle())?;
    let mut edits = vec![Edit::Stem(focus.stem(&state.stem)), Edit::Other(RULE_CONSTRUCTION)];
    if polite {
        edits.push(Edit::Polite(true));
    }
    Some(Proposal::apply(state, input, consumed, edits, focus.construction_label(polite)))
}

pub fn construction_naku_ha_nai(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    naku_construction(state, input, NakuFocus::Ha)
}

pub fn construction_naku_mo_nai(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    naku_construction(state, input, NakuFocus::Mo)
}

pub fn beki_neg_no_ka(state: &ChainState, input: &ChainInput<'_>, new_stem: &Stem) -> Proposal {
    let past = state.tense.effective() == Tense::Past;
    let denied = Stem::layered_regular(
        new_stem,
        Layer::new(
            LayerOp::Negate(NegKind::Copula),
            Join::Adnominal { past },
            " 거 아니",
            PredKind::Descriptive,
        ),
    );
    let note = Note::new(state.cursor, input.tokens.len(), "ObligationNegNoKa");
    let inflection = state.inflection(FrameEnding::QUESTION, "chain.beki_neg_no_ka");
    Proposal::Done(denied, inflection, vec![note])
}

fn is_renyou_nai(token: &Token) -> bool {
    token.is_nai() && token.form.is_stem_continuative()
}

fn renyou_nai_done(
    state: &ChainState,
    input: &ChainInput<'_>,
    stem: &Stem,
    consumed: usize,
    op: &'static str,
    is_necessity: bool,
) -> Option<Proposal> {
    let end = state.cursor + consumed;
    let last = input.token_before_or_none(end)?;
    (end == input.tokens.len() && is_necessity && is_renyou_nai(last))
        .then(|| {
            let infl = state.inflection(FrameEnding::ADVERBIAL, "chain.obligation_renyou");
            Proposal::Done(stem.clone(), infl, vec![Note::new(state.cursor, end, op)])
        })
}

fn tail_and_host<'a>(
    state: &ChainState,
    input: &ChainInput<'a>,
) -> Option<(&'a [Token], Option<&'a Token>)> {
    let tail = input.tokens.get(state.cursor..)?;
    Some((tail, last_token_before(input, state.cursor)))
}

fn demand_or_current(state: &ChainState, input: &ChainInput<'_>) -> Stem {
    demand_stem_within(state, input, 2).unwrap_or_else(|| state.stem.clone())
}

pub fn obligation_casual(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some((tail, host)) = tail_and_host(state, input) else {
        return Proposal::NoMatch;
    };
    let Some(span) = nakya_span(tail, host) else {
        return Proposal::NoMatch;
    };
    let end = state.cursor + span.len;
    let next = &input.ctx.next;
    if !next.is_final() && end == input.tokens.len() {
        let (ending, rule_id) = if next.next_is_yokatta() {
            (ir::COND_WISH, "chain.nakya_yokatta")
        } else {
            (ir::relation(Rel::Condition), "chain.nakya_conditional")
        };
        let inflection = state.inflection(ending, rule_id).with_polarity(Polarity::Negative);
        let note = Note::new(state.cursor, end, "NakyaConditional");
        return Proposal::Done(state.stem.clone(), inflection, vec![note]);
    }
    let layer = necessity_layer(necessity::named::MUST_PLAIN, NecessityForm::Nakya);
    let obligation = Stem::layered(&demand_or_current(state, input), layer);
    let becomes = end + 1 == input.tokens.len()
        && input.tokens[end].is_surface(pos::CASE_PARTICLE, "に")
        && next.kind() == Some(BunsetsuKind::Predicate)
        && next.content_first_token.is_some_and(|token| token.lemma.untagged() == "成る");
    if becomes {
        let inflection = state
            .inflection(FrameEnding::ADVERBIAL, "chain.obligation_casual_ni_naru")
            .with_polarity(Polarity::Affirmative);
        let note = Note::new(state.cursor, input.tokens.len(), "ObligationCasualNiNaru");
        return Proposal::Done(obligation, inflection, vec![note]);
    }
    let edits = vec![
        Edit::Stem(obligation),
        Edit::Rule(RULE_OBLIGATION_CASUAL, ChainTag::ObligationCasual),
        Edit::AllowBareCopula(true),
    ];
    Proposal::apply(state, input, span.len, edits, "ObligationCasual")
}

fn last_in_span<'a>(
    state: &ChainState,
    input: &ChainInput<'a>,
    span: &ModalSpan,
) -> Option<&'a Token> {
    (state.cursor + span.len).checked_sub(1).and_then(|index| input.tokens.get(index))
}

fn renyou_span_done(
    state: &ChainState,
    input: &ChainInput<'_>,
    span: &ModalSpan,
    stem: &Stem,
    label: &'static str,
) -> Option<Proposal> {
    let end = state.cursor + span.len;
    let closes_on_nai = end == input.tokens.len()
        && last_in_span(state, input, span).is_some_and(is_renyou_nai);
    closes_on_nai.then(|| {
        let inflection = state.inflection(FrameEnding::ADVERBIAL, RULE_OBLIGATION_RENYOU);
        Proposal::Done(stem.clone(), inflection, vec![Note::new(state.cursor, end, label)])
    })
}

fn guess_if_mai(
    state: &ChainState,
    input: &ChainInput<'_>,
    span: &ModalSpan,
    stem: &Stem,
) -> Stem {
    if last_in_span(state, input, span).is_some_and(is_negative_conjecture) {
        Stem::layered_regular(stem, Layer::guess(Join::Text, PredKind::Descriptive))
    } else {
        stem.clone()
    }
}

fn general_obligation(
    state: &ChainState,
    input: &ChainInput<'_>,
    span: ModalSpan,
    form: NecessityForm,
    rule_id: &'static str,
    label: &'static str,
) -> Proposal {
    let layer = necessity_layer(necessity::named::MUST_PLAIN, form);
    let obligation = Stem::layered(&demand_or_current(state, input), layer);
    if let Some(done) = renyou_span_done(state, input, &span, &obligation, label) {
        return done;
    }
    let mut edits = vec![
        Edit::Stem(guess_if_mai(state, input, &span, &obligation)),
        Edit::AllowBareCopula(true),
    ];
    if span.polite {
        edits.push(Edit::Polite(true));
    }
    edits.push(Edit::Other(rule_id));
    Proposal::apply(state, input, span.len, edits, label)
}

pub fn obligation2_general(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some((tail, host)) = tail_and_host(state, input) else {
        return Proposal::NoMatch;
    };
    let Some(span) = match_obligation2(tail, host) else {
        return Proposal::NoMatch;
    };
    let by_naito = input.tokens[state.cursor].form.is_plain(JaForm::Terminal);
    let form = if by_naito { NecessityForm::Naito } else { NecessityForm::Nakya };
    general_obligation(state, input, span, form, RULE_OBLIGATION2_GENERAL, "Obligation2General")
}

pub fn obligation_general(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some((tail, host)) = tail_and_host(state, input) else {
        return Proposal::NoMatch;
    };
    let Some(span) = match_obligation(tail, host) else {
        return Proposal::NoMatch;
    };
    let by_ba = input.tokens.get(state.cursor + 1).is_some_and(|token| {
        token.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
    });
    let form = if by_ba { NecessityForm::Nakereba } else { NecessityForm::Nakute };
    general_obligation(state, input, span, form, RULE_CONSTRUCTION, "Obligation")
}

pub fn prohibition_general(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some((tail, _)) = tail_and_host(state, input) else {
        return Proposal::NoMatch;
    };
    let Some(span) = match_prohibition(tail) else {
        return Proposal::NoMatch;
    };
    let label = if span.polite { "ProhibitionPolite" } else { "Prohibition" };
    let layer = necessity_layer(necessity::named::MUST_NOT_TEWA, NecessityForm::Tewa);
    let prohibited = Stem::layered(&state.stem, layer);
    if let Some(done) = renyou_span_done(state, input, &span, &prohibited, label) {
        return done;
    }
    let mut edits = vec![
        Edit::Stem(guess_if_mai(state, input, &span, &prohibited)),
        Edit::Tense(Tense::NonPast),
        Edit::Other(RULE_CONSTRUCTION),
    ];
    if span.polite {
        edits.push(Edit::Polite(true));
    }
    Proposal::apply(state, input, span.len, edits, label)
}

pub fn naku_ha_nai_mid(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let Some(tail) = input.tokens.get(state.cursor..) else {
        return Proposal::NoMatch;
    };
    let found = [NakuFocus::Ha, NakuFocus::Mo]
        .into_iter()
        .find_map(|focus| match_naku_ha_mo_nai(tail, focus.particle()).map(|found| (focus, found)));
    let Some((focus, (consumed, polite))) = found else {
        return Proposal::NoMatch;
    };
    let mut edits = vec![Edit::Stem(focus.stem(&state.stem))];
    if polite {
        edits.push(Edit::Polite(true));
    }
    Proposal::apply(state, input, consumed, edits, focus.mid_label())
}

pub fn shika_nai_sou(state: &ChainState, input: &ChainInput<'_>, base: &Stem) -> Proposal {
    let impossible = Layer::phrase(Join::Eu, "ㄹ 수밖에 없", PredKind::Existence);
    let missing = Stem::layered_regular(base, impossible);
    let seems = Stem::layered_regular(&missing, seems_layer(Join::Eu)).inherit_source(&missing);
    let edits = vec![Edit::Stem(seems), Edit::Other(RULE_CONSTRUCTION)];
    Proposal::apply(state, input, SHIKA_NAI_SOU_LEN, edits, "ShikaNaiAfterAux")
}

pub fn demand_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    demand_stem_within(state, input, 2)
}

pub fn demand_stem_within(state: &ChainState, input: &ChainInput<'_>, window: usize) -> Option<Stem> {
    let Some(AuxLayer::Benefactive { base_end }) = state.stem.aux() else {
        return None;
    };
    let before = &input.tokens[..state.cursor];
    let received = before[before.len().saturating_sub(window)..].iter().any(|token| {
        token.is_receive_benefactive_aux()
    });
    received.then(|| {
        let base = &state.stem.text[..base_end];
        Stem::layered_text_over(
            &state.stem,
            base,
            PredKind::Action,
            benefactive_layer(benefactive::named::REQUEST_TE_MORAU_DEMAND),
        )
    })
}

pub fn obligation_stem(state: &ChainState, input: &ChainInput<'_>) -> Stem {
    let demand = demand_stem(state, input);
    let base = demand.as_ref().unwrap_or(&state.stem);
    Stem::layered(base, necessity_layer(necessity::named::MUST_PLAIN, NecessityForm::Naito))
}

fn fused_ja_len(function: &[Token]) -> Option<usize> {
    match function {
        [ja, ..] if ja.is_da_aux() && ja.surface.as_ref() == "じゃ" && ja.form == CForm::CONTINUATIVE_FUSION => {
            Some(1)
        }
        [de, wa, ..] if de.is_de_copula_or_case() && wa.is_lemma(pos::BINDING_PARTICLE, "は") => Some(2),
        _ => None,
    }
}

pub fn sugi_janai_as_nanja(function: &[Token]) -> Option<Vec<Token>> {
    let ja_len = fused_ja_len(function)?;
    let rest = &function[ja_len..];
    let nai = |token: &Token| {
        token.is(pos::ADJECTIVE)
            && semantic_class::has_sym(token.lemma.untagged_sym(), SemClass::NonexistenceAdjective)
    };
    let tail_text = joined_surface(rest);
    let reminder_tail = match &*tail_text {
        "ない" => ja_len == 1,
        _ if semantic_class::has(&tail_text, SemClass::NaiKaTailText) => true,
        _ => false,
    };
    if reminder_tail {
        return None;
    }
    let mut rewritten = Vec::with_capacity(function.len() + 2);
    match rest {
        [] => {
            rewritten.extend_from_slice(&function[..ja_len]);
            rewritten.push(Token {
                surface: "ない".into(),
                lemma: "無い".into(),
                pos: pos!("形容詞-非自立可能"),
                conjugation_type: ctype!("形容詞"),
                form: CForm::TERMINAL_GENERAL,
                ..Token::default()
            });
            return Some(rewritten);
        }
        [only] if nai(only) && only.form.is_plain(JaForm::Terminal) => return None,
        [first, ..] if nai(first) => {}
        _ => return None,
    }
    rewritten.push(Token {
        surface: "な".into(),
        lemma: "だ".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-ダ"),
        form: CForm::ADNOMINAL_GENERAL,
        ..Token::default()
    });
    rewritten.push(synthetic_token("ん", "の", pos!("助詞-準体助詞")));
    rewritten.extend_from_slice(function);
    Some(rewritten)
}

pub fn sugi_shaped_function(function: &[Token]) -> Option<(Vec<Token>, CForm)> {
    let [copula, rest @ ..] = function else {
        return None;
    };
    if !copula.is_da_aux() {
        return None;
    }
    match copula.surface.as_ref() {
        "だ" | "だっ" => Some((rest.to_vec(), CForm::TERMINAL_GENERAL)),
        "な" => Some((rest.to_vec(), CForm::ADNOMINAL_GENERAL)),
        "で" if rest.is_empty() => {
            let no = synthetic_token("の", "の", pos!("助詞-準体助詞"));
            Some((vec![no, copula.clone()], CForm::ADNOMINAL_GENERAL))
        }
        _ => None,
    }
}

pub fn sugi_head_token(sugi: &Token, form: CForm) -> Token {
    Token { pos: pos!("形容詞-一般"), form, ..sugi.clone() }
}

pub fn is_easy_hard_suffix(token: &Token) -> bool {
    token.is(pos::SUFFIX_ADJECTIVAL) && token.has_easy_hard_lemma()
}

fn become_easy_form(naru: &Token, next: Option<&Token>) -> Option<CForm> {
    match naru.form {
        CForm::TERMINAL_GENERAL | CForm::ADNOMINAL_GENERAL => Some(naru.form),
        CForm::IRREALIS_GENERAL => Some(CForm::CONTINUATIVE_GENERAL),
        CForm::CONTINUATIVE_SOKUONBIN => Some(if next.is_some_and(Token::is_te_de) {
            CForm::CONTINUATIVE_GENERAL
        } else {
            CForm::CONTINUATIVE_SOKUONBIN
        }),
        _ => None,
    }
}

pub fn gachi_easy_function(function: &[Token]) -> Option<Vec<Token>> {
    let gachi_at = function
        .iter()
        .position(|token| token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "勝ち"))?;
    let voice_prefix = &function[..gachi_at];
    if voice_prefix
        .iter()
        .any(|aux| !aux.is_passive_aux())
        || voice_prefix
            .last()
            .is_some_and(|last| !last.form.is_plain(JaForm::Continuative))
    {
        return None;
    }
    let gachi = &function[gachi_at];
    let rest = &function[gachi_at + 1..];
    let (form, tail): (CForm, &[Token]) = match rest {
        [] => (CForm::TERMINAL_GENERAL, rest),
        [ni, naru, tail @ ..]
            if ni.is_da_aux() && ni.surface.as_ref() == "に" && naru.lemma.as_ref() == "成る" =>
        {
            (become_easy_form(naru, tail.first())?, tail)
        }
        [copula, tail @ ..] if copula.is_da_aux() => match copula.surface.as_ref() {
            "な" => (CForm::ADNOMINAL_GENERAL, tail),
            "だ" => (CForm::TERMINAL_GENERAL, tail),
            _ if semantic_class::has_sym(copula.surface.sym(), SemClass::DaAuxNiDeSurface) => {
                (CForm::CONTINUATIVE_GENERAL, tail)
            }
            "だっ" => (CForm::CONTINUATIVE_SOKUONBIN, tail),
            _ => return None,
        },        [copula, ..] if copula.is_copula(CopulaForm::Polite) => {
            (CForm::TERMINAL_GENERAL, rest)
        }
        [closing, ..] if closing.is(pos::FINAL_PARTICLE) => (CForm::TERMINAL_GENERAL, rest),
        [ni, tail @ ..] if ni.is_surface(pos::CASE_PARTICLE, "に") => (CForm::CONTINUATIVE_GENERAL, tail),
        _ => return None,
    };
    let is_ni = rest.first().is_some_and(|copula| copula.surface.as_ref() == "に");
    let easy = Token {
        surface: if is_ni { "に".into() } else { gachi.surface.clone() },
        lemma: "易い".into(),
        pos: pos!("接尾辞-形容詞的"),
        conjugation_type: ctype!("形容詞"),
        form,
        kana: gachi.kana.clone(),
        pron: gachi.pron.clone(),
        ..Token::default()
    };
    let mut rewritten = Vec::with_capacity(voice_prefix.len() + tail.len() + 1);
    rewritten.extend_from_slice(voice_prefix);
    rewritten.push(easy);
    rewritten.extend_from_slice(tail);
    Some(rewritten)
}

pub fn shika_nai_from(rest: &[Token], stem: &Stem) -> Option<AuxMatch> {
    if let Some(len) = ONLY_ARU_SHAPES.iter().find_map(|shape| seq_prefix(rest, shape)) {
        return match &rest[len..] {
            [mai, ..] if mai.is_lemma(pos::AUX_VERB, "まい") => Some(AuxMatch::new(
                Stem::layered_regular(
                    stem,
                    Layer::phrase(Join::Eu, "ㄹ 수밖에 없겠", PredKind::Descriptive),
                ),
                len + 1,
                "ShikaAruMai",
            )),
            [masu, zu, ..] if masu.is_masu() && zu.is_lemma(pos::AUX_VERB, "ず") => {
                Some(AuxMatch::new(
                    Stem::layered_regular(
                        stem,
                        Layer::existence_phrase(Join::Eu, "ㄹ 수밖에 있"),
                    ),
                    len,
                    "ShikaAru",
                ))
            }
            _ => None,
        };
    }
    let len = ONLY_NAI_SHAPES.iter().find_map(|shape| seq_prefix(rest, shape))?;
    let base =
        Stem::layered_regular(stem, Layer::phrase(Join::Eu, "ㄹ 수밖에 없", PredKind::Existence));
    let nai = &rest[len - 1];
    if nai.form.is_plain(JaForm::Stem)
        && let Some(sou) = rest.get(len)
        && sou.is_appearance_sou()
    {
        let sou_stem =
            Stem::layered_regular(&base, seems_layer(Join::Eu)).inherit_source(&base);
        return Some(AuxMatch::new(sou_stem, len + 1, "ShikaNaiAppearance"));
    }
    Some(AuxMatch::new(base, len, "ShikaNai"))
}

pub fn follows_aux_renyou(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let Some(prev) = input.token_before_or_none(state.cursor) else {
        return false;
    };
    if !prev.form.is_stem_continuative() {
        return false;
    }
    if prev.is(pos::VERB_NON_INDEPENDENT) {
        return true;
    }
    let causative_renyou = prev.is_causative_aux()
        && matches!(state.stem.outer_op(), Some(PredOp::Causative));
    causative_renyou
        || prev.is_passive_aux()
        && state.stem.outer_passive_form().is_some()
        && !matches!(state.stem.aux(), Some(AuxLayer::Potential { .. }))
        && state.argument_shift != ArgumentShift::AgentToSubject
}

pub fn easy_hard_stem(stem: &Stem, suffix: &Token) -> Stem {
    let phrase = match suffix.lemma.as_ref() {
        "易い" => "기 쉽",
        "辛い" => "기 힘들",
        "良い" => "기 좋",
        _ => "기 어렵",
    };
    Stem::layered(stem, Layer::phrase(Join::Go, phrase, PredKind::Descriptive))
}

pub fn quote_tsuu_stage(
    function: StageFn,
    state: &ChainState,
    input: &ChainInput<'_>,
) -> Option<Proposal> {
    match function {
        StageFn::QuoteTsuuAdnominalKa => Some(quote_tsuu_adnominal_ka(state, input)),
        StageFn::QuoteTsuuWonderTteKa => Some(quote_tsuu_wonder_tte_ka(state)),
        StageFn::QuoteTsuuWonderKaNa => Some(quote_tsuu_wonder_ka_na(state, input)),
        StageFn::QuoteTsuuQuoteKa => Some(quote_tsuu_quote_ka(state, input)),
        StageFn::QuoteTsuuSingle => quote_tsuu_single(state, input),
        _ => None,
    }
}

fn quote_tsuu_adnominal_ka(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    Proposal::done_note(
        state,
        ir::quote_adnominal(QuoteMood::Question),
        "chain.quote_adnominal_ka_tsuu",
        input.tokens.len() - state.cursor,
        "QuoteAdnominalKaTsuu",
    )
}

fn quote_tsuu_wonder_tte_ka(state: &ChainState) -> Proposal {
    Proposal::done_note(state, ir::WONDER_VOLITIONAL_BARE, "chain.wonder_tte_ka", 2, "WonderTteKaTsuu")
}

fn quote_tsuu_wonder_ka_na(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let preceded_by_no = state.cursor > 0 && is_nominalizer_no(&input.tokens[state.cursor - 1]);
    let ending =
        if preceded_by_no || state.tense.effective() == Tense::Past { ir::WONDER_ADNOMINAL_NA } else { ir::WONDER_ADNOMINAL };
    Proposal::done_note(state, ending, "chain.wonder_ka_na_tsuu", 3, "WonderKaNaTsuu")
}

fn quote_tsuu_quote_ka(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let ending = if input.ctx.next.head_is_nominal {
        ir::quote_adnominal(QuoteMood::Question)
    } else {
        ir::quotative(QuoteMood::Question)
    };
    Proposal::done_note(state, ending, "chain.quote_ka_tsuu", 2, "QuoteKaTsuu")
}

fn quote_tsuu_single(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let token = &input.tokens[state.cursor];
    if token.form.is_plain(JaForm::Adnominal) && input.ctx.next.evaluates_quote_nominally() {
        return Some(Proposal::done_note(
            state,
            ir::quote_no(Particle::Topic),
            "chain.quote_topic_geot",
            1,
            "QuoteTopicGeot",
        ));
    }
    if token.form.is_plain(JaForm::Adnominal) && input.ctx.next.names_felt_state() {
        let qmood = quote_mood_or_default(state, input, false);
        return Some(Proposal::done_note(state, ir::quotative(qmood), "chain.quotative", 1, "QuotativeTsuu"));
    }
    if token.form.is_plain(JaForm::Adnominal) && input.ctx.next.head_is_nominal {
        let qmood = quote_mood_or_default(state, input, false);
        if input.ctx.next.attends_quote_verb() || input.ctx.next.is_verbal_noun_predicate() {
            return Some(Proposal::done_note(state, ir::quotative(qmood), "chain.quotative", 1, "QuotativeTsuu"));
        }
        return Some(Proposal::done_note(
            state,
            ir::quote_adnominal(qmood),
            "chain.quote_tsuu",
            1,
            "QuoteAdnominalTsuu",
        ));
    }
    if !input.ctx.next.is_final()
        && token.form.is_plain(JaForm::Adnominal)
        && prev_is_quote_form(state, input)
        && let Some(proposal) = tte_before_verb(state, input, 1)
    {
        return Some(proposal);
    }
    if input.ctx.next.is_final() {
        return Some(Proposal::done_note(
            state,
            FrameEnding::HEARSAY,
            "chain.hearsay_tsuu",
            1,
            "HearsayTsuu",
        ));
    }
    None
}
