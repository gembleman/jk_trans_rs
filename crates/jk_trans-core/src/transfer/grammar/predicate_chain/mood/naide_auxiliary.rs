use super::*;

#[derive(Clone, Copy)]
struct NaideProbe<'a> {
    state: &'a ChainState,
    input: &'a ChainInput<'a>,
    aux: &'a Token,
    after: &'a [Token],
}

const NAIDE_OKU_TE_LEN: usize = 4;

type NaideStage = fn(&NaideProbe) -> Option<Proposal>;

static NAIDE_VERB_STAGES: [(&str, NaideStage); 4] = [
    ("kudasaru", try_kudasaru),
    ("iru", try_iru),
    ("oku", try_oku),
    ("directional", try_directional),
];

impl NaideProbe<'_> {
    fn lemma(&self) -> &str {
        self.aux.lemma.as_ref()
    }

    fn whole(&self) -> bool {
        self.state.cursor + 3 == self.input.tokens.len()
    }

    fn negative_transition(&self, stem: Stem, consumed: usize, op: &'static str) -> Option<Proposal> {
        let edits = vec![Edit::Stem(stem), Edit::Rule(RULE_NEGATIVE, ChainTag::Negative)];
        Transition::new(self.state, self.input, consumed, edits, op).map(Proposal::Apply)
    }

    fn done_to_end(&self, stem: Stem, inflection: Inflection, op: &'static str) -> Option<Proposal> {
        let notes = vec![Note::new(self.state.cursor, self.input.tokens.len(), op)];
        Some(Proposal::Done(stem, inflection, notes))
    }
}

pub fn match_naide_auxiliary(
    state: &ChainState,
    input: &ChainInput<'_>,
    aux: &Token,
) -> Option<Proposal> {
    let probe = NaideProbe { state, input, aux, after: &input.tokens[state.cursor + 3..] };
    if let Some(proposal) = try_desiderative(&probe) {
        return Some(proposal);
    }
    if !aux.is(pos::VERB) {
        return None;
    }
    for (_, stage) in NAIDE_VERB_STAGES.iter() {
        if let Some(proposal) = stage(&probe) {
            return Some(proposal);
        }
    }
    None
}

fn try_desiderative(probe: &NaideProbe) -> Option<Proposal> {
    let (state, aux, after) = (probe.state, probe.aux, probe.after);
    if aux.is(pos::ADJECTIVE)
        && probe.lemma() == "欲しい"
        && (aux.form.function.ends_clause()
            || aux.form == CForm::CONTINUATIVE_SOKUONBIN
            || (aux.form.is_plain(JaForm::Continuative) && after.first().is_some_and(Token::is_te_de)))
    {
        let negated_past = stage_hooks_l5d::negate_ji_layer(&state.stem).past();
        let head = Stem::layered_regular(
            &negated_past,
            Layer::phrase(Join::Eu, "으면", PredKind::Action),
        );
        return Transition::new(
            state,
            probe.input,
            3,
            vec![
                Edit::Stem(Stem::layered_regular(&head, desiderative_layer(aux, after))),
                Edit::Rule(RULE_NEGATIVE, ChainTag::Negative),
            ],
            "NaideDesiderative",
        )
        .map(Proposal::Apply);
    }
    None
}

fn try_kudasaru(probe: &NaideProbe) -> Option<Proposal> {
    let (state, input) = (probe.state, probe.input);
    if probe.lemma() == "下さる"
        && probe.aux.form.function.ends_clause()
        && probe.after.is_empty()
        && (input.ctx.next.is_final()
            || input
                .next_first()
                .is_some_and(|t| t.is(pos::SUPPLEMENTARY_SYMBOL) && !t.is(pos::BRACKET)))
    {
        let base = prohibit_stem(&state.stem);
        let stem = Stem::layered(
            &base,
            benefactive_layer(benefactive::named::HONORIFIC_TE_KUDASARU),
        );
        let inflection = state.inflection(FrameEnding::DECLARATIVE, "chain.prohibitive_naide");
        return probe.done_to_end(stem, inflection, "NaideKudasaru");
    }
    None
}

fn try_iru(probe: &NaideProbe) -> Option<Proposal> {
    if probe.lemma() != "居る" {
        return None;
    }
    let stem = &probe.state.stem;
    if stem_is_potential_text(stem) {
        let neg = potential_ji_mot_stem(stem)?;
        return probe.negative_transition(neg, 1, "NaideIruPotential");
    }
    probe.negative_transition(negate_text_stem(stem, PredKind::Action), 1, "NaideIru")
}

fn try_oku(probe: &NaideProbe) -> Option<Proposal> {
    if probe.lemma() != "置く" {
        return None;
    }
    let (state, aux, after) = (probe.state, probe.aux, probe.after);
    let prohibit = prohibit_stem(&state.stem);
    if aux.form.is(JaForm::Volitional) && finals_or_empty(after) {
        let inflection = state.inflection(FrameEnding::PROPOSITIVE, "chain.prohibitive_naide");
        return probe.done_to_end(prohibit, inflection, "NaideOkuPropositive");
    }
    if aux.form.is(JaForm::Imperative) && closes_imperative(after) {
        let inflection = state.inflection(FrameEnding::PROHIBITIVE, "chain.prohibitive_naide");
        return probe.done_to_end(state.stem.clone(), inflection, "NaideOkuProhibitive");
    }
    let request_te = after.first().is_some_and(Token::is_te_de);
    if request_te
        && let Some(ending) =
            super::without_doing::naide_te_ending(state, probe.input, NAIDE_OKU_TE_LEN)
    {
        return Some(ending);
    }
    let new_stem = if offers_to_do_then(after, request_te) || proposes_politely(after) {
        prohibit
    } else {
        negate_text_stem(&state.stem, PredKind::Action)
    };
    probe.negative_transition(new_stem, 3, "NaideOku")
}

fn closes_imperative(after: &[Token]) -> bool {
    let rest = match after.split_first() {
        Some((nasai, rest)) if nasai.is_lemma(pos::FINAL_PARTICLE, "なさい") => rest,
        _ => after,
    };
    finals_or_empty(rest)
}

fn proposes_politely(after: &[Token]) -> bool {
    after.first().is_some_and(|masu| masu.is_masu() && masu.form.is(JaForm::Volitional))
}

fn offers_to_do_then(after: &[Token], request_te: bool) -> bool {
    request_te
        && after.get(1).is_some_and(|t| {
            t.is(pos::VERB)
                && t.has_give_benefactive_lemma()
                && t.form.is(JaForm::Volitional)
        })
        && after.len() > 2
        && after[2..]
            .iter()
            .all(|t| t.is_final_particle_of(SemClass::NeYoLemma))
}

fn try_directional(probe: &NaideProbe) -> Option<Proposal> {
    let (state, aux) = (probe.state, probe.aux);
    let lemma = probe.lemma();
    if !(semantic_class::has(lemma, SemClass::PcTryDirectional) && aux.is(pos::VERB_NON_INDEPENDENT)) {
        return None;
    }
    let whole = probe.whole();
    if whole && aux.form.is_plain(JaForm::Adnominal) {
        return None;
    }
    let negated = lexical_negation_stem(&state.stem, UnknownStem::Moreu)
        .unwrap_or_else(|| stage_hooks_l5d::negate_ji_layer(&state.stem));
    let (kind, tail) =
        if lemma == "行く" { (TeAuxKind::Go, "고 가") } else { (TeAuxKind::Come, "고 오") };
    let stem = Stem::layered(
        &negated,
        Layer::new(LayerOp::TeAux(kind), Join::Go, tail, PredKind::Action),
    );
    if whole && (aux.form.is(JaForm::Volitional) || aux.form.is(JaForm::Imperative)) {
        let mood = if aux.form.is(JaForm::Imperative) {
            FrameEnding::IMPERATIVE
        } else {
            FrameEnding::PROPOSITIVE
        };
        let inflection = state.inflection(mood, "chain.without_doing");
        return probe.done_to_end(stem, inflection, "NaideDirectionalMood");
    }
    probe.negative_transition(stem, 3, "NaideDirectional")
}
