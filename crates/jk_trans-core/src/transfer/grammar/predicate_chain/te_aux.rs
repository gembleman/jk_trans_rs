use crate::conjugate::StemFocus;
use crate::transfer::inflection::existence_denied_with_focus;
use super::*;
use super::stage_hooks::{KureEnding, benefactive_body};
use crate::transfer::layers::{AWAY_MOTION, turned_motion};
use crate::transfer::context::facts_native_u8::{
    MorauReading, is_noun_verb, morau_carries_on, morau_reading,
};
use crate::ja_form::{CForm, FormVariant, JaForm};
use crate::token::CopulaForm;
use super::promise::names_volitional_act;
use std::ops::Range;

pub mod compound_motion;
mod connective;
pub mod from_raw;
pub mod kara_tail;
mod lexical_negation;
mod simple;

pub(super) use simple::completive_layer;

pub use compound_motion::check as check_compound_motion;
pub use connective::{Connective, ConnectiveTense, connective_from};
pub use from_raw::te_auxiliary_from_raw;
pub use lexical_negation::check as check_lexical_negation;
pub use simple::check as check_te_aux_simple;

pub struct AuxMatch {
    pub stem: Stem,
    pub consumed: usize,
    pub op: &'static str,
    pub source_benefactive: bool,
}

impl AuxMatch {
    pub fn new(stem: Stem, consumed: usize, op: &'static str) -> Self {
        Self { stem, consumed, op, source_benefactive: false }
    }

    pub fn with_source_benefactive(self, source_benefactive: bool) -> Self {
        Self { source_benefactive, ..self }
    }
}

pub struct TeAuxVerbHit {
    pub stem: Stem,
    pub op: &'static str,
    pub source_benefactive: bool,
}

pub fn is_negation_morpheme(token: &Token) -> bool {
    token.is_nai()
        || token.is_lemma(pos::AUX_VERB, "ず")
        || token.is_lemma(pos::AUX_VERB, "ぬ")
}

pub fn starts_with_negation(tokens: &[Token]) -> bool {
    match tokens {
        [first, second, ..] if first.is_masu() => second.is_lemma(pos::AUX_VERB, "ず"),
        [first, ..] => is_negation_morpheme(first),
        [] => false,
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum UnknownStem {
    Moreu,
    Moreugess,
}

const KNOW_STEM: &str = "알";
const RECALL_LEMMA: &str = "覚える";
pub(super) const UNKNOWN_STEM: &str = "모르";
const CANNOT_STEM: &str = "못하";
const NOT_EXIST_STEM: &str = "없";

fn unknown_stem_of(unknown_stem: UnknownStem, particle: Option<&str>) -> Stem {
    let negate_ji = PredOp::Negate(NegKind::Ji);
    let stem = match (unknown_stem, particle) {
        (UnknownStem::Moreugess, None) => Stem::new("모르겠", PredKind::Descriptive),
        (UnknownStem::Moreu, None) => Stem::new(UNKNOWN_STEM, PredKind::Action),
        (UnknownStem::Moreugess, Some(particle)) => {
            Stem::new(format!("{KNOW_STEM}지{particle} {CANNOT_STEM}겠"), PredKind::Descriptive)
                .marked(negate_ji)
        }
        (UnknownStem::Moreu, Some(particle)) => {
            Stem::new(format!("{KNOW_STEM}지{particle} {CANNOT_STEM}"), PredKind::Action)
                .marked(negate_ji)
        }
    };
    stem.lexical_negated(KNOW_LEMMA)
}

pub fn lexical_negation_stem(stem: &Stem, unknown_stem: UnknownStem) -> Option<Stem> {
    let particle = stem
        .focus
        .filter(|focus| *focus == StemFocus::Contrast)
        .map(StemFocus::negation_particle);
    if stem.kind == PredKind::Action && stem.is_dictionary_gloss(KNOW_STEM) {
        return Some(unknown_stem_of(unknown_stem, particle));
    }
    if unknown_stem == UnknownStem::Moreugess && stem.is_sourced(&["知れる"], LexVia::Dictionary) {
        return Some(unknown_stem_of(unknown_stem, None));
    }
    if stem.kind == PredKind::Action
        && (stem.is_lexical_negated() || stem.is_sourced(&["知れる"], LexVia::Dictionary))
    {
        return Some(stem.clone());
    }
    if stem.is_sufficient_compound()
        && let Some(inner) = stem.without_outer_prefix()
    {
        let unfinished = bake_past(inner.with_prefix(INSUFFICIENT_PREFIX));
        return Some(unfinished.marked(PredOp::Negate(NegKind::Existence)));
    }
    if let Some(negated) = lexical_negation::negated_stem(stem, particle) {
        return Some(negated);
    }
    if let Some(head) = late_negation_head(stem) {
        return Some(Stem::new(format!("{head}늦"), PredKind::Action).derived_from(stem));
    }
    None
}

pub fn has_obligation_negation(span: &[Token]) -> bool {
    span.iter().any(|token| {
        token.surface.starts_with("なけれ")
            || token.surface.starts_with("なきゃ")
            || token.surface.starts_with("なけりゃ")
            || token.is_surface(pos::AUX_VERB, "ざる")
    }) || span.iter().enumerate().any(|(at, token)| {
        token.surface.as_ref() == "なく" && crate::token::te_wa_at(span, at + 1).is_some()
    })
}

pub(crate) fn copula_negation_at(span: &[Token]) -> Option<usize> {
    span.iter().enumerate().position(|(at, token)| {
        token.is_da_or_desu_aux()
            && (token.surface.as_ref() == "じゃ"
                || (token.surface.as_ref() == "で"
                    && span.get(at + 1).is_some_and(|next| next.is_lemma(pos::BINDING_PARTICLE, "は"))))
    })
}

fn reminder_janai_at(span: &[Token]) -> Option<usize> {
    copula_negation_at(span).filter(|&at| {
        span[at].surface.as_ref() == "じゃ"
            && span[..at].last().is_some_and(|before| {
                !before.is_da_or_desu_aux()
                    && (before.is(pos::VERB) || before.is(pos::ADJECTIVE) || before.is(pos::AUX_VERB))
            })
    })
}

pub(crate) fn unreminded_span(whole: &[Token]) -> &[Token] {
    &whole[..reminder_janai_at(whole).unwrap_or(whole.len())]
}

pub(crate) fn segment_has_negation(whole: &[Token]) -> bool {
    let span = unreminded_span(whole);
    function_has_negation(span)
        || span.iter().any(|token| {
            token.is_lemma(pos::AUX_VERB, "ぬ")
                || token.is_lemma(pos::AUX_VERB, "まい")
                || (token.is(pos::ADJECTIVE) && token.lemma_untagged() == "無い")
        })
}

pub(crate) fn segment_negated(whole: &[Token]) -> bool {
    let obligation = has_obligation_negation(unreminded_span(whole));
    segment_has_negation(whole) && !obligation
}

fn is_main_nai(head: Option<&Token>) -> bool {
    head.is_some_and(|token| token.is_lemma_untagged(pos::ADJECTIVE, "無い"))
}

fn focus_follows(after_negation: &[Token]) -> bool {
    let particle = match after_negation {
        [link, rest @ ..] if link.is_te_de() => rest.first(),
        _ => after_negation.first(),
    };
    particle.is_some_and(|particle| {
        particle.is(pos::BINDING_PARTICLE)
            && semantic_class::has_sym(particle.surface_sym(), SemClass::MoWaSurface)
    })
}

fn follows_shireru(function: &[Token], at: usize) -> bool {
    at.checked_sub(1).is_some_and(|before| {
        semantic_class::has_exact_lemma(&function[before], SemClass::ShireruLemma)
    })
}

fn is_conjunctive_negation(function: &[Token], at: usize) -> bool {
    let token = &function[at];
    let naide = token.surface.as_ref() == "ない" && function.get(at + 1).is_some_and(Token::is_te_de);
    let zu_renyou = token.is_lemma(pos::AUX_VERB, "ず") && token.surface.as_ref() == "ず";
    naide || zu_renyou
}

pub fn contrast_negation_host(head: Option<&Token>, function: &[Token]) -> bool {
    let own = function
        .iter()
        .position(|token| token.is_da_or_desu_aux())
        .map_or(function, |copula| &function[..copula]);
    let negation_at: Vec<usize> = (0..own.len())
        .filter(|&at| is_negation_morpheme(&own[at]) && !follows_shireru(own, at))
        .collect();
    let mut after_negations: Vec<&[Token]> =
        negation_at.iter().map(|&at| &own[at + 1..]).collect();
    if is_main_nai(head) {
        after_negations.push(own);
    }
    let [after_negation] = after_negations.as_slice() else {
        return false;
    };
    !negation_at.iter().any(|&at| is_conjunctive_negation(own, at))
        && !focus_follows(after_negation)
        && !has_obligation_negation(own)
}

pub fn contrast_focused_stem(head: Option<&Token>, stem: Stem) -> Stem {
    let focus = StemFocus::Contrast;
    if stem.focus == Some(StemFocus::Also) {
        return stem;
    }
    if is_main_nai(head) && stem.text == NOT_EXIST_STEM {
        return existence_denied_with_focus(&stem, focus).with_focus(None);
    }
    stem.with_focus(Some(focus))
}

pub fn late_negation_head(stem: &Stem) -> Option<&str> {
    if is_late_negation_stem(stem) { stem.text.strip_suffix("늦지 않") } else { None }
}

pub fn is_late_negation_stem(stem: &Stem) -> bool {
    stem.kind == PredKind::Action
        && stem.has_source_lemma(&["間に合う"])
        && !stem.outer_is_causative()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProgressiveNegation {
    Recall,
    Know,
    State,
    Action,
    Completed,
    NoticeMissed,
}

fn negated_teiru_op(content_tokens: &[Token]) -> PredOp {
    if is_progressive_result_state_content(content_tokens) {
        PredOp::Resultative
    } else {
        PredOp::Progressive
    }
}

fn recurrence_guarded_reading(
    content_tokens: &[Token],
    before: &crate::transfer::grammar::BeforeCues<'_>,
) -> TeiruNegReading {
    let habitual = before.habitual_in_clause() && !is_curated_aspect_content(content_tokens);
    let recurrent = habitual || before.iterative_or_gradual_in_clause();
    if recurrent && !before.not_yet_in_clause() {
        TeiruNegReading::Present
    } else {
        TeiruNegReading::Perfect
    }
}

pub fn negated_teiru_reading(
    class: ProgressiveNegation,
    content_tokens: &[Token],
    before: &crate::transfer::grammar::BeforeCues<'_>,
    entry: NegationEntry,
) -> Option<NegatedTeiru> {
    let honored_verb = stem::honored_verb_of_ni_naru(content_tokens);
    let content_tokens = honored_verb.as_deref().map_or(content_tokens, std::slice::from_ref);
    let annotation = Some(negated_teiru_op(content_tokens));
    let (op, reading) = match class {
        ProgressiveNegation::Action => (annotation, recurrence_guarded_reading(content_tokens, before)),
        ProgressiveNegation::NoticeMissed => (None, recurrence_guarded_reading(content_tokens, before)),
        ProgressiveNegation::State | ProgressiveNegation::Know | ProgressiveNegation::Recall => {
            (annotation, TeiruNegReading::Present)
        }
        ProgressiveNegation::Completed => return None,
    };
    Some(NegatedTeiru { op, reading, carried: false, entry, cued: before.not_yet_in_clause() })
}

fn is_lexical_existence_stem(stem: &Stem) -> bool {
    stem.korean_kind() == PredKind::Existence && !stem.outer_is_existence_aux()
}

pub fn progressive_negation_class(
    content: &[Token],
    stem: &Stem,
    negation: &[Token],
) -> Option<ProgressiveNegation> {
    let honored_verb = stem::honored_verb_of_ni_naru(content);
    let content = honored_verb.as_deref().map_or(content, std::slice::from_ref);
    let last = content.last()?;
    if stem.korean_kind() == PredKind::Descriptive
        || is_lexical_existence_stem(stem)
        || is_progressive_stative_content(content)
        || is_progressive_present_content(content)
    {
        return Some(ProgressiveNegation::State);
    }
    let lemma = match content {
        [.., noun, verb] if verb.lemma.as_ref() == "為る" && noun.is(pos::NOUN) => noun.lemma.as_ref(),
        _ => last.lemma.as_ref(),
    };
    Some(match lemma {
        _ if semantic_class::has(last.lemma_before_choice(), SemClass::TeauxProgressiveNoneLemma) => return None,
        RECALL_LEMMA if respect_apart(stem).is_some() => ProgressiveNegation::Know,
        RECALL_LEMMA => ProgressiveNegation::Recall,
        "気付く" => ProgressiveNegation::Action,
        _ if semantic_class::has(lemma, SemClass::TeauxKnowLemma) => ProgressiveNegation::Know,
        _ if semantic_class::has(lemma, SemClass::ProgressiveNegationResultative)
            && !stem.is_idiomatic_collocation()
            && !negation.first().is_some_and(|token| token.form == CForm::CONDITIONAL_FUSION) =>
        {
            return None;
        }
        _ if semantic_class::has(lemma, SemClass::ProgressiveNegationState) => {
            ProgressiveNegation::State
        }
        _ => ProgressiveNegation::Action,
    })
}

pub fn denies_recall(content: &[Token], function: &[Token]) -> bool {
    content.last().is_some_and(|verb| verb.lemma.as_ref() == RECALL_LEMMA)
        && progressive_prefix_len(function, 0)
            .is_some_and(|len| starts_with_negation(&function[len..]))
}

pub fn adjacent_teiru_negation_class(
    content: &[Token],
    stem: &Stem,
    negation: &[Token],
) -> Option<ProgressiveNegation> {
    if crate::teiru_aspect::present_by_head(content, &stem.text) {
        return Some(ProgressiveNegation::State);
    }
    progressive_negation_class(content, stem, negation)
}

pub fn fixed_predicate_content(
    content: &[Token],
    kind: FixedKind,
    copula: FixedCopula,
) -> Vec<Token> {
    let mut tokens = content.to_vec();
    if kind == FixedKind::Tanoshimi
        && let [raku] = tokens.as_mut_slice()
    {
        raku.form = match copula {
            FixedCopula::Na => CForm::ADNOMINAL_GENERAL,
            FixedCopula::Datsu => CForm::CONTINUATIVE_SOKUONBIN,
            FixedCopula::Da | FixedCopula::Other => CForm::TERMINAL_GENERAL,
        };
    }
    tokens
}

pub fn fixed_predicate_tail(
    kind: FixedKind,
    copula: FixedCopula,
    function: &[Token],
) -> (Vec<Token>, Option<Stem>) {
    match kind {
        FixedKind::Tanoshimi => {
            let drop_da = !function.is_empty() && copula != FixedCopula::Other;
            let mut tokens = if drop_da { function[1..].to_vec() } else { function.to_vec() };
            if drop_da
                && let Some(first) = tokens.first_mut()
                && first.is_surface(pos::FINAL_PARTICLE, "な")
            {
                first.surface = "ね".into();
                first.lemma = "ね".into();
            }
            (tokens, None)
        }
        FixedKind::IiKoNiSuru => match progressive_prefix_len(function, 0) {
            Some(skip) => (
                function[skip..].to_vec(),
                Stem::from_rule_form("착하게 있다", PredKind::Existence),
            ),
            None => (function.to_vec(), None),
        },
    }
}

pub fn progressive_prefix_len(tokens: &[Token], cursor: usize) -> Option<usize> {
    let first = tokens.get(cursor)?;
    let is_te_de = first.is_te_de();
    if is_te_de {
        let second = tokens.get(cursor + 1)?;
        if is_iru_auxiliary(second) {
            return Some(2);
        }
        if is_dropped_i_follower(second) {
            return Some(1);
        }
        return None;
    }
    if is_contracted_iru(first) || is_toru_auxiliary(first) {
        return Some(1);
    }
    None
}

fn leading_auxiliary_run_len(tokens: &[Token]) -> usize {
    let mut len = 0;
    loop {
        len += match &tokens[len..] {
            [voice, ..] if voice.is(pos::AUX_VERB) && voice.has_voice_lemma() => 1,
            [te, aux, ..] if te.is_te_de() && is_directional_auxiliary(aux) => 2,
            [ni, motion, ..] if ni.is_surface(pos::CASE_PARTICLE, "に") && is_motion_verb(motion) => 2,
            _ => return len,
        };
    }
}

pub fn progressive_span_after_auxiliaries(tokens: &[Token]) -> Option<Range<usize>> {
    let lead = leading_auxiliary_run_len(tokens);
    progressive_prefix_len(tokens, lead).map(|len| lead..lead + len)
}

fn is_motion_verb(token: &Token) -> bool {
    (token.is(pos::VERB) || token.is(pos::VERB_NON_INDEPENDENT))
        && matches!(token.lemma.as_ref(), "行く" | "来る")
}

fn is_directional_auxiliary(token: &Token) -> bool {
    token.is(pos::VERB_NON_INDEPENDENT)
        && semantic_class::has_sense_free(&token.lemma, SemClass::PcTryDirectional)
}

pub fn kimaru_certain_prefix_len(tokens: &[Token], cursor: usize, closes: bool) -> Option<usize> {
    let bare_te = closes && cursor + 1 == tokens.len() && tokens.get(cursor)?.is_te_de();
    progressive_prefix_len(tokens, cursor).or(bare_te.then_some(1))
}

pub fn kimaru_certain(state: &ChainState, input: &ChainInput<'_>) -> Proposal {
    let settled = input.ctx.prev.lazy.env_and_index().is_some_and(|(env, index)| {
        crate::transfer::context::is_settled_on_point(env.tokens, env.segments, index)
    });
    if settled {
        return Proposal::NoMatch;
    }
    let closes = input.closes_or_symbol();
    let Some(len) = kimaru_certain_prefix_len(input.tokens, state.cursor, closes) else {
        return Proposal::NoMatch;
    };
    let edits = vec![
        Edit::Stem(Stem::new("뻔하", PredKind::Descriptive)),
        Edit::Rule("chain.kimaru_certain", ChainTag::KimaruCertain),
    ];
    Proposal::apply(state, input, len, edits, "KimaruCertain")
}

fn is_dropped_i_follower(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "られる")
        || token.is_masu()
        || (token.is_lemma(pos::AUX_VERB, "やがる") && token.form.is(JaForm::Imperative))
        || token.is_ta_aux()
        || (is_negation_morpheme(token) && token.surface.as_ref() == "なさ")
}

const BENEFACTIVE_RESPECT: &str = " 주실 ";

pub fn te_auxiliary_from(
    input: &ChainInput<'_>,
    state: &ChainState,
) -> Option<AuxMatch> {
    let auxiliary_is = |lemma: &str| {
        input.tokens.get(state.cursor + 1).is_some_and(|token| token.lemma.as_ref() == lemma)
    };
    let tai_follows =
        input.tokens.get(state.cursor + 2).is_some_and(|token| token.is_lemma(pos::AUX_VERB, "たい"));
    let speaker_wishes = auxiliary_is("欲しい") || (auxiliary_is("貰う") && tai_follows);
    let plain = respect_apart(&state.stem)
        .filter(|plain| !speaker_wishes && plain.text != state.stem.text);
    let Some(plain) = plain else {
        return te_auxiliary_over(input, state);
    };
    let mut found = te_auxiliary_over(input, &ChainState { stem: plain, ..state.clone() })?;
    let request_shows_respect = found.stem.text.contains(BENEFACTIVE_RESPECT);
    if !auxiliary_is("頂く") && !request_shows_respect && !shows_respect(&found.stem) {
        found.stem = honorific_si_stem(&found.stem).inherit_source(&state.stem);
    }
    Some(found)
}

fn te_auxiliary_over(
    input: &ChainInput<'_>,
    state: &ChainState,
) -> Option<AuxMatch> {
    let AuxMatch { stem: new_stem, consumed, op, source_benefactive } =
        te_auxiliary_from_raw(input, state)?;
    if op == "ResultState"
        && state.stem.outer_passive_form().is_none()
        && !state.stem.is_resultative_collocation()
    {
        let raw = AuxMatch { stem: new_stem, consumed, op, source_benefactive };
        return Some(te_aru_match(input, state, raw));
    }
    if matches!(op, "Directional" | "CompoundMotion")
        && input
            .tokens
            .get(state.cursor + 1)
            .is_some_and(|aux| aux.is_lemma(pos::VERB_NON_INDEPENDENT, "来る"))
        && input
            .tokens
            .get(state.cursor + consumed)
            .is_some_and(|voice| voice.is_lemma(pos::AUX_VERB, "られる"))
    {
        let negated = input
            .tokens
            .get(state.cursor + consumed + 1)
            .is_some_and(|next| next.is_lemma(pos::AUX_VERB, "ない"));
        let honored_context =
            honored_subject(input) || input.ctx.before.honored_subject() || kata_head(input, KataReading::AnyKana);
        if honored_context && !negated {
            let stem = Stem::layered(&new_stem, Layer::honorific_come());
            return Some(AuxMatch::new(stem, consumed + 1, "HonorificDirectional"));
        }
        let prev_verb = last_token_before(input, state.cursor);
        let voice_at = state.cursor + consumed;
        let conditional_tail = input.tokens[voice_at].form.is_plain(JaForm::Conditional)
            || input.tokens.get(voice_at + 1).is_some_and(|t| {
                (t.is_lemma(pos::AUX_VERB, "たら") && t.form.is_plain(JaForm::Conditional))
                    || t.is_te_wa_fused()
                    || (t.is_te_de()
                        && input.tokens.get(voice_at + 2).is_some_and(|p| {
                            p.is(pos::BINDING_PARTICLE)
                                && semantic_class::has_sym(p.surface.sym(), SemClass::MoWaSurface)
                        }))
            });
        if conditional_tail
            && !negated
            && prev_verb.is_none_or(|verb| !semantic_class::has_sym(verb.lemma.sym(), SemClass::PcTeAuxiliaryFrom))
        {
            return Some(AuxMatch::new(new_stem, consumed + 1, "AffectedDirectional"));
        }
        if prev_verb
            .is_some_and(|verb| semantic_class::has_exact_lemma(verb, SemClass::TeauxLeadLemma))
            && let Some(stem) = Stem::from_rule_form("끌려오다", PredKind::Action)
        {
            return Some(AuxMatch::new(stem, consumed + 1, "PassiveDirectional"));
        }
        return Some(AuxMatch::new(potential_stem(&new_stem), consumed + 1, "PotentialDirectional"));
    }
    let rest = &input.tokens[state.cursor + consumed..];
    let te_follow = match rest {
        [iru, ..] if is_contracted_iru(iru) => true,
        [te, aux, tail @ ..] if te.is_te_de() => {
            (aux.is(pos::VERB_NON_INDEPENDENT)
                && semantic_class::has_sym(aux.lemma.sym(), SemClass::PcTeAuxiliaryFrom2))
                || aux.is_lemma(pos::ADJECTIVE, "良い")
                || (aux.is_lemma(pos::PARTICLE, "も")
                    && tail.first().is_some_and(|t| t.is_lemma(pos::ADJECTIVE, "良い")))
        }
        _ => false,
    };
    let received_benefit = input.tokens[..state.cursor].last_chunk::<2>().is_some_and(|[te, receive]| {
        te.is_te_de()
            && (receive.is_lemma(pos::VERB_NON_INDEPENDENT, "貰う")
                || receive.is_lemma(pos::VERB_NON_INDEPENDENT, "頂く"))
    });
    if op == "Completive"
        && (received_benefit
            || (te_follow
                && !rest.iter().any(is_ta_or_tara_lemma)
                && !state.stem.has_source_lemma_suffix("忘れる")))
    {
        return Some(AuxMatch::new(state.stem.clone(), consumed, "CompletiveDropped"));
    }
    Some(AuxMatch::new(new_stem, consumed, op).with_source_benefactive(source_benefactive))
}

fn te_aru_match(input: &ChainInput<'_>, state: &ChainState, raw: AuxMatch) -> AuxMatch {
    let stem = &state.stem;
    if state.cursor == 0 && is_left_behind_state(input.content) {
        let state_stem = Stem::layered_regular(stem, Layer::resultative(Join::A));
        return AuxMatch::new(state_stem, raw.consumed, "ResultState");
    }
    let reads_as_state = state.cursor == 0 && stem.text != "하" && te_aru_reads_as_state(input);
    if !reads_as_state {
        return if is_agentive_verb_stem(input, state) {
            AuxMatch::new(preparative_stem(stem), raw.consumed, "Preparative")
        } else {
            raw
        };
    }
    let lexical = input.te_aru_passive_stem.as_ref();
    let sahen = input.is_suru_bunsetsu || stem.text.ends_with('하');
    let passive = passive_stem(stem, sahen, lexical, None);
    let resultative = Stem::layered_regular(&passive, Layer::resultative(Join::A));
    AuxMatch::new(resultative, raw.consumed, "ResultState")
}

fn is_left_behind_state(content: &[Token]) -> bool {
    content.last().is_some_and(|head| {
        crate::verb_transitivity::is_intransitive_verb(head.lemma_base())
            && is_progressive_result_state_content(content)
    })
}

fn is_agentive_verb_stem(input: &ChainInput<'_>, state: &ChainState) -> bool {
    state.stem.korean_kind() == PredKind::Action && !is_suru_of_to_particle(input, state.cursor)
}

fn is_suru_of_to_particle(input: &ChainInput<'_>, cursor: usize) -> bool {
    cursor == 0
        && input.head_single_token.is_some_and(|token| token.is_lemma(pos::VERB, "為る"))
        && input.prev_last().is_some_and(|particle| particle.is_surface(pos::CASE_PARTICLE, "と"))
}

fn quote_particle_before(input: &ChainInput<'_>) -> bool {
    input
        .prev_last()
        .is_some_and(|particle| particle.is_quote_particle() || particle.is_nante_particle())
}

fn is_speech_verb_head(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|verb| {
        semantic_class::has_text(verb.lemma.text(), SemClass::QuoteVerbRemoteTo)
    })
}

fn te_aru_reads_as_state(input: &ChainInput<'_>) -> bool {
    let cues = &input.ctx.before;
    if cues.object() || input.ctx.scope.object_before {
        return false;
    }
    let modifies_noun = input.ctx.next.head_is_nominal
        && input.tokens.last().is_some_and(|last| last.form.is_plain(JaForm::Adnominal));
    let quoted = quote_particle_before(input) && !is_speech_verb_head(input);
    let patient_marked = cues.thing_ga() || cues.thing_marked_across_comma();
    let location_marked = cues.thing_ni() && !cues.first_person_ga();
    patient_marked || location_marked || modifies_noun || quoted
}

fn hope_negation_layer(particle: &str) -> Layer {
    let tail = format!(" 주길 바라지{particle} 않");
    Layer::phrase_owned(Join::A, tail, PredKind::Action)
}

struct ContractedAuxOps {
    plain: &'static str,
    potential: &'static str,
}

fn followed_by_conditional_negation(rest: &[Token]) -> bool {
    matches!(rest, [negation, to, ..]
        if is_negation_morpheme(negation) && to.is(pos::PARTICLE) && to.surface.as_ref() == "と")
}

fn potential_form_has_its_tail(aux: &Token, rest: &[Token]) -> bool {
    match aux.form {
        form if form.is_stem_irrealis() || form.is_stem_continuative() => rest.first().is_some_and(|next| {
            is_negation_morpheme(next)
                || next.is_te_de()
                || (next.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(next, SemClass::TeauxTaMasuLemma))
        }),
        form => {
            (form.function.ends_clause() && form.variant != FormVariant::Hatsuonbin)
                || form.is_plain(JaForm::Conditional)
        }
    }
}

fn contracted_aux_result(
    stem: Stem,
    input: &ChainInput<'_>,
    state: &ChainState,
    ops: ContractedAuxOps,
) -> AuxMatch {
    let aux = &input.tokens[state.cursor];
    let rest = &input.tokens[state.cursor + 1..];
    let already_potential = state.stem.outer_is_potential();
    if aux.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        && potential_form_has_its_tail(aux, rest)
        && !already_potential
        && !followed_by_conditional_negation(rest)
    {
        AuxMatch::new(potential_stem(&stem), 1, ops.potential)
    } else {
        AuxMatch::new(stem, 1, ops.plain)
    }
}

fn polite_terminal_with_soft_particle(function_tokens: &[Token]) -> bool {
    let [masu, tail @ ..] = function_tokens else {
        return false;
    };
    let tail_ok = match tail {
        [] => true,
        [p] => p.is_final_particle_of(SemClass::NeYoLemma),
        _ => false,
    };
    masu.is_masu() && masu.form.is_plain(JaForm::Terminal) && tail_ok
}

pub fn volition_masu_promise(head: &Token, function_tokens: &[Token]) -> bool {
    if !head.is(pos::VERB) || !semantic_class::has_sym(head.lemma.sym(), SemClass::VolitionMasu) {
        return false;
    }
    let head_ok = head.conjugation_type.is(ctype::GODAN_RA) && head.form.is_stem_continuative();
    head_ok && polite_terminal_with_soft_particle(function_tokens)
}

pub fn you_ni_suru_resolution(head: &Token, function_tokens: &[Token]) -> bool {
    head.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && head.form.is_stem_continuative()
        && polite_terminal_with_soft_particle(function_tokens)
}

pub fn speaker_oku_promise(function_tokens: &[Token]) -> bool {
    let Some(position) = function_tokens
        .iter()
        .position(|token| {
            semantic_class::has_exact_lemma(token, SemClass::TeauxOkuTokuLemma)
                && !token.is(pos::PARTICLE)
        })
    else {
        return false;
    };
    let (before, [oku, rest @ ..]) = function_tokens.split_at(position) else {
        return false;
    };
    if !oku.conjugation_type.is(ctype::GODAN_KA) {
        return false;
    }
    let contracted = semantic_class::has_sym(oku.surface.sym(), SemClass::PcSpeakerOkuPromise);
    let prefix_ok = match before {
        [te] if te.is_te_de() => !contracted && oku.is(pos::VERB_NON_INDEPENDENT),
        [suru] => contracted && suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る"),
        [] => contracted,
        _ => false,
    };
    let (polite, tail) = match rest {
        [masu, tail @ ..] if masu.is_masu() && masu.form.is_plain(JaForm::Terminal) => {
            (true, tail)
        }
        _ => (false, rest),
    };
    let form_ok = if polite {
        oku.form.is_stem_continuative()
    } else {
        oku.form.is_plain(JaForm::Terminal)
    };
    let tail_ok = match tail {
        [] => polite,
        [p] => {
            p.is(pos::FINAL_PARTICLE)
                && if polite {
                    semantic_class::has_exact_lemma(p, SemClass::NeYoLemma)
                } else {
                    semantic_class::has_exact_lemma(p, SemClass::TeauxSpeakerFinalLemma)
                }
        }
        [wa, p] => {
            !polite
                && wa.is_lemma(pos::FINAL_PARTICLE, "わ")
                && p.is_final_particle_of(SemClass::NeYoLemma)
        }
        _ => false,
    };
    prefix_ok && form_ok && tail_ok
}

pub fn benefactive_absorbed_base(stem: &Stem) -> Option<(Stem, bool)> {
    if let Some(AuxLayer::Benefactive { base_end }) = stem.aux() {
        let base = Stem::regular(&stem.text[..base_end], PredKind::Action)
            .inherit_source(stem)
            .derived_from(stem);
        return Some((base, stem.text.ends_with(" 주")));
    }
    (stem.text == "주").then(|| {
        (Stem::regular("", PredKind::Action).inherit_source(stem).derived_from(stem), false)
    })
}

pub fn is_humble_self_clause(stem: &Stem, tense: Tense, polarity: Polarity) -> bool {
    stem.outer_is_causative_marker() && tense == Tense::NonPast && polarity == Polarity::Affirmative
}

fn honorific_suru_base(input: &ChainInput<'_>, inner: Stem) -> Stem {
    let [prefix, verb] = input.content else {
        return inner;
    };
    if !input.has_honorific_prefix || !inner.is_bare() || !verb.is(pos::VERB) {
        return inner;
    }
    let lemma = format!("{}{}する", prefix.surface, verb.surface);
    input
        .dictionary
        .lookup(&lemma, "動詞")
        .and_then(|entry| Stem::from_dictionary_form(entry.korean, PredKind::Action))
        .unwrap_or(inner)
}

fn is_noun_attached_sasu(verb: &Token, before: Option<&Token>) -> bool {
    verb.is_lemma(pos::VERB_NON_INDEPENDENT, "さす") && before.is_some_and(|noun| noun.is(pos::NOUN))
}

pub fn causative_form_before(input: &ChainInput<'_>, state: &ChainState) -> bool {
    if state.stem.outer_is_causative() {
        return true;
    }
    let bunsetsu = || input.content.iter().chain(input.tokens.iter());
    let Some(verb_at) = (input.content.len() + state.cursor).checked_sub(1) else {
        return false;
    };
    let Some(verb) = bunsetsu().nth(verb_at) else {
        return false;
    };
    let before_verb = verb_at
        .checked_sub(1)
        .and_then(|at| bunsetsu().nth(at))
        .or(input.prev_last());
    verb.is_causative_aux() || verb.is_causative_shaped_verb() || is_noun_attached_sasu(verb, before_verb)
}

pub fn humble_self_stem(input: &ChainInput<'_>, state: &ChainState, stem: &Stem) -> Option<Stem> {
    let layer = stem.outer_layer().filter(|layer| matches!(layer.op, LayerOp::Causative(_)))?;
    let (op, out) = (layer.op, layer.out);
    let causative = input.token_before_or_none(state.cursor)?;
    if !causative.is_causative_aux() || causee_ni_before(input) {
        return None;
    }
    let inner = honorific_suru_base(input, stem.before_causative()?);
    Some(Stem::layered(&inner, Layer::marker(op, out)))
}

pub fn humble_receive_stem(
    input: &ChainInput<'_>,
    state: &ChainState,
    aux: &Token,
    stem: &Stem,
) -> Option<(Stem, &'static str)> {
    if !aux.is_receive_benefactive_aux() {
        return None;
    }
    let humble = humble_self_stem(input, state, stem)?;
    let potential =
        aux.conjugation_type.is(ctype::SHIMO_ICHIDAN) || aux.form.is_plain(JaForm::Conditional);
    if potential {
        return Some((potential_stem(&humble), "HumblePotential"));
    }
    Some((humble, "HumbleReceive"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PermissionReading {
    Request,
    Allowance,
}

fn is_permission_tail(token: &Token) -> bool {
    token.is_da_or_desu_aux()
        || token.is(pos::CONJUNCTIVE_PARTICLE)
        || (token.is(pos::FINAL_PARTICLE) && !token.is_surface(pos::FINAL_PARTICLE, "の"))
}

fn is_asking_particle(token: &Token) -> bool {
    token.is_surface(pos::PARTICLE, "か") || semantic_class::has_exact_lemma(token, SemClass::KaKashiraLemma)
}

fn permission_reading(input: &ChainInput<'_>, ending: &[Token]) -> PermissionReading {
    let next = &input.ctx.next;
    if ending.iter().any(is_asking_particle) {
        return PermissionReading::Request;
    }
    let marked = !ending.is_empty();
    if !marked && (next.is_question_punct() || next.sentence_asks()) {
        return PermissionReading::Request;
    }
    PermissionReading::Allowance
}

fn allowed_stem(stem: &Stem, honorific: bool) -> Stem {
    if honorific && !stem.is_honorific_si() {
        return honorific_si_stem(stem);
    }
    stem.clone()
}

fn requested_stem(stem: &Stem, ending: &KureEnding) -> Stem {
    ending.over_benefactive(stem).unwrap_or_else(|| match benefactive_body(stem).or(stem.text.strip_suffix('주')) {
        Some(body) => ending.over_text(stem, body),
        None => ending.after(stem),
    })
}

fn merged_permission_stem(
    input: &ChainInput<'_>,
    state: &ChainState,
    morau: &Token,
    stem: &Stem,
    permission: &[Token],
    consumed: usize,
) -> Option<(Stem, usize)> {
    let [head, ending @ ..] = permission else {
        return None;
    };
    if !head.has_permission_or_wide_lemma()
        || !head.form.is_plain(JaForm::Terminal)
        || !ending.iter().all(is_permission_tail)
        || !input.ctx.next.is_final_or_symbol()
        || causative_form_before(input, state)
    {
        return None;
    }
    let humble = morau.lemma_before_choice() == "頂く";
    let polite = humble || ending.iter().any(|token| token.is_da_or_desu_aux());
    if permission_reading(input, ending) == PermissionReading::Allowance {
        return Some((allowed_stem(stem, polite), 2));
    }
    if input.ctx.scope.third_person_ni_person_before {
        return None;
    }
    let bare_ask = ending.iter().all(|token| token.is_surface(pos::FINAL_PARTICLE, "か"));
    let (ending_form, taken) = if polite {
        (KureEnding::RECEIVE_ABILITY, consumed)
    } else if bare_ask {
        (KureEnding::GIVE, consumed + ending.len())
    } else {
        (KureEnding::GIVE_ABILITY, consumed)
    };
    Some((requested_stem(stem, &ending_form), taken))
}

fn closes_as_permission(input: &ChainInput<'_>) -> bool {
    let Some(follow) = input.next_first() else {
        return false;
    };
    follow.has_permission_or_wide_lemma()
        || (follow.lemma.sense_free() == "結構"
            && input.next_function_first().is_some_and(|token| token.is_da_or_desu_aux()))
}

fn receive_permission_stem(
    input: &ChainInput<'_>,
    state: &ChainState,
    morau: &Token,
    stem: &Stem,
) -> Option<(Stem, usize)> {
    if !morau.has_receive_benefactive_lemma()
        || !morau.form.is_plain(JaForm::Continuative)
        || matches!(stem.text.as_str(), "빌려주" | "돌려주")
    {
        return None;
    }
    let (te, after_te) = input.tokens.get(state.cursor + 2..)?.split_first()?;
    if !te.is_te_de() {
        return None;
    }
    let permission = match after_te {
        [mo, rest @ ..] if mo.is_lemma(pos::BINDING_PARTICLE, "も") => rest,
        rest => rest,
    };
    if !permission.is_empty() {
        let consumed = input.tokens.len() - state.cursor - permission.len() + 1;
        return merged_permission_stem(input, state, morau, stem, permission, consumed);
    }
    if !closes_as_permission(input) {
        return None;
    }
    if stem.outer_layer().is_some_and(|layer| matches!(layer.op, LayerOp::Causative(_))) {
        return humble_self_stem(input, state, stem).map(|humble| (humble, 2));
    }
    let polite = morau.lemma_before_choice() == "頂く"
        || input
            .next_function_first()
            .is_some_and(|t| semantic_class::has_exact_lemma(t, SemClass::DesuMasuLemma));
    let next = &input.ctx.next;
    if !next.sentence_asks() && !next.is_question_punct() {
        return Some((allowed_stem(stem, polite), 2));
    }
    if polite {
        return Some((Stem::layered(stem, Layer::benefactive_honorific_absorbed()), 2));
    }
    let (base, row) = match benefactive_absorbed_base(stem) {
        Some((base, _)) => (base, benefactive::named::REQUEST_TE_MORAU_DEMAND),
        None => (stem.clone(), benefactive::named::REQUEST_TE_MORAU_DEMAND_PLAIN),
    };
    Some((Stem::layered_regular(&base, benefactive_layer(row)), 2))
}

pub fn morau_ongoing(after_morau: &[Token]) -> bool {
    progressive_prefix_len(after_morau, 0).is_some()
}

fn receive_morau_stem(input: &ChainInput<'_>, state: &ChainState, morau: &Token) -> Option<Stem> {
    let stem = &state.stem;
    let after_morau = input
        .tokens
        .iter()
        .position(|token| std::ptr::eq(token, morau))
        .map(|at| &input.tokens[at + 1..]);
    let suggests = after_morau
        .is_some_and(|rest| {
            rest.iter()
                .any(|token| token.form.is(JaForm::Volitional) && !token.is_da_or_desu_aux())
        });
    let verb = input.content.last()?;
    let noun_verb = is_noun_verb(input.content);
    let reading = after_morau
        .filter(|after| !suggests || morau_carries_on(after))
        .and_then(|after| morau_reading(verb, noun_verb, morau, after));
    let converse = match reading {
        Some(MorauReading::Learned) => Some("배우다"),
        Some(MorauReading::Aided) => Some("도움받다"),
        _ => None,
    };
    if let Some(converse) = converse.filter(|_| state.lacks_source_aux()) {
        return Stem::from_rule_form(converse, PredKind::Action);
    }
    let tabled = semantic_class::has_sym(verb.lemma.sym(), SemClass::MorauReceive);
    let topic_asks = input.ctx.next.topic_receives_at(morau) && !is_lent_or_returned(stem);
    let carried = reading == Some(MorauReading::Carried) && !is_lent_or_returned(stem);
    let receives = topic_asks
        || carried
        || matches!(
            reading,
            Some(MorauReading::Received | MorauReading::Asked | MorauReading::Unable)
        );
    if !(receives && state.lacks_source_aux()) {
        return None;
    }
    let host = if state.benefactive_lexical_only() {
        benefactive_absorbed_base(stem)?.0
    } else {
        stem.clone()
    };
    if (tabled || noun_verb)
        && let Some(noun) = host.text.strip_suffix('하').filter(|noun| !noun.is_empty())
    {
        let received = Stem::from_dictionary_form(&format!("{noun}받다"), PredKind::Action)?;
        return Some(morau_ability(reading, received));
    }
    let row = if tabled || carried {
        benefactive::named::RECEIVE_TE_MORAU
    } else {
        benefactive::named::REQUEST_TE_MORAU_DEMAND_PLAIN
    };
    Some(morau_ability(reading, Stem::layered_regular(&host, benefactive_layer(row))))
}

fn morau_ability(reading: Option<MorauReading>, received: Stem) -> Stem {
    if reading == Some(MorauReading::Unable) {
        potential_stem(&received)
    } else {
        received
    }
}

pub fn preparative_stem(stem: &Stem) -> Stem {
    if stem.is_dictionary_gloss("두") {
        Stem::new("놔 두".to_string(), PredKind::Action).derived_from(stem)
    } else if stem.text.ends_with('두') {
        stem.clone()
    } else {
        Stem::layered(stem, Layer::te_aux(TeAuxKind::Preparative))
    }
}

fn is_become_stem(stem: &Stem) -> bool {
    stem.outer_is_become() || (stem.has_no_ops() && (is_become_verb_source(stem) || is_naru_collocation(stem)))
}

fn is_come_stem(stem: &Stem) -> bool {
    stem.has_no_ops()
        && stem
            .source
            .as_ref()
            .is_some_and(|source| semantic_class::has(source.lemma.as_ref(), SemClass::ComeVerb))
}

fn is_become_verb_source(stem: &Stem) -> bool {
    stem.source
        .as_ref()
        .is_some_and(|source| semantic_class::has(source.lemma.as_ref(), SemClass::BecomeVerb))
}

fn is_naru_collocation(stem: &Stem) -> bool {
    stem.source.as_ref().is_some_and(|source| matches!(source.via, LexVia::Collocation { .. }))
        && stem.has_source_lemma_suffix("成る")
}

pub const BECOME_GE_DOE: &str = "게 되";
const DESIRE_AUX_STEM: &str = "싶";

fn gradual_change_stem(stem: &Stem) -> Option<Stem> {
    if !stem.has_no_ops() {
        return None;
    }
    if stem.korean_kind() == PredKind::Descriptive {
        if stem.text.rsplit(' ').next() == Some(DESIRE_AUX_STEM) {
            return None;
        }
        return Some(adjective_become_stem(stem));
    }
    let source = stem.source.as_ref()?;
    semantic_class::has(source.lemma.as_ref(), SemClass::ChangeComeVerb).then(|| {
        Stem::layered_regular(stem, Layer::new(LayerOp::Become, Join::Text, BECOME_GE_DOE, PredKind::Action))
    })
}

const ONSET_GI_SIJAKHA: &str = "기 시작하";

fn weather_is_the_subject(input: &ChainInput<'_>) -> bool {
    let ctx = &input.ctx;
    if ctx.before.path_source() {
        return false;
    }
    match ctx.prev.previous_nominal_ga_content_last_token {
        Some(subject) => semantic_class::has_sym(subject.lemma.sym(), SemClass::WeatherNoun),
        None => {
            !ctx.before.thing_marked()
                && !ctx.previous_content_last_token.is_some_and(Token::is_nominal_role_particle)
        }
    }
}

fn weather_onset_stem(stem: &Stem, input: &ChainInput<'_>) -> Option<Stem> {
    let source = stem.source.as_ref()?;
    let weather_verb = stem.has_no_ops() && semantic_class::has(source.lemma.as_ref(), SemClass::WeatherOnsetVerb);
    (weather_verb && weather_is_the_subject(input)).then(|| {
        Stem::layered_regular(stem, Layer::phrase(Join::Go, ONSET_GI_SIJAKHA, PredKind::Action))
    })
}

fn auxiliary_potential(
    aux: &Token,
    stem: Stem,
    plain_op: &'static str,
    potential_op: &'static str,
) -> (Stem, &'static str) {
    if semantic_class::has_exact_lemma(aux, SemClass::TeauxGodanPotentialLemma)
        && aux.conjugation_type.is(ctype::SHIMO_ICHIDAN)
    {
        (potential_stem(&stem), potential_op)
    } else {
        (stem, plain_op)
    }
}

fn morau_negated_potential(aux: &Token, after: &[Token], input: &ChainInput<'_>) -> bool {
    let Some((negation, tail)) = after.split_first() else {
        return false;
    };
    aux.is_lemma(pos::VERB_NON_INDEPENDENT, "貰う")
        && aux.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        && aux.form.is_stem_irrealis()
        && is_negation_morpheme(negation)
        && super::ending::not_that_tail::tail_asks_wonder_or_question(
            tail,
            input.ctx.next.is_final(),
            input.ctx.next.is_question_punct(),
        )
}

fn directional_potential(aux: &Token, stem: Stem, plain_op: &'static str) -> (Stem, &'static str) {
    auxiliary_potential(aux, stem, plain_op, "DirectionalPotential")
}

struct TeAuxVerbSite<'a> {
    host: Option<&'a Token>,
    token: &'a Token,
    lemma: &'a str,
    stem: &'a Stem,
    polite_follows: bool,
    giver_honored: bool,
    after: &'a [Token],
    input: &'a ChainInput<'a>,
}

impl TeAuxVerbSite<'_> {
    fn masu_follows_potential_form(&self) -> bool {
        self.polite_follows
            && self.token.conjugation_type.is(ctype::SHIMO_ICHIDAN)
            && !self.token.form.is_plain(JaForm::Conditional)
    }
}

type TeAuxVerbRead = fn(&TeAuxVerbSite) -> Option<(Stem, &'static str)>;

struct TeAuxVerbArm {
    read: TeAuxVerbRead,
    source_benefactive: bool,
}

const fn plain_arm(read: TeAuxVerbRead) -> TeAuxVerbArm {
    TeAuxVerbArm { read, source_benefactive: false }
}

const fn source_benefactive_arm(read: TeAuxVerbRead) -> TeAuxVerbArm {
    TeAuxVerbArm { read, source_benefactive: true }
}

const TE_AUX_VERB_ARMS: &[TeAuxVerbArm] = &[
    plain_arm(preparative_arm),
    plain_arm(simple_table_arm),
    plain_arm(borrow_arm),
    source_benefactive_arm(honored_giver_arm),
    source_benefactive_arm(give_arm),
    source_benefactive_arm(honorific_potential_arm),
    source_benefactive_arm(honorific_noun_arm),
    plain_arm(resultative_arm),
    plain_arm(honorific_state_arm),
    plain_arm(honorific_progressive_arm),
];

pub fn te_auxiliary_verb(
    host: Option<&Token>,
    token: &Token,
    stem: &Stem,
    polite_follows: bool,
    giver_honored: bool,
    after: &[Token],
    input: &ChainInput<'_>,
) -> Option<TeAuxVerbHit> {
    if token.is(pos::VERB_NON_INDEPENDENT) {
        let site = TeAuxVerbSite {
            host,
            token,
            lemma: token.lemma_before_choice(),
            stem,
            polite_follows,
            giver_honored,
            after,
            input,
        };
        return TE_AUX_VERB_ARMS.iter().find_map(|arm| {
            let (stem, op) = (arm.read)(&site)?;
            Some(TeAuxVerbHit { stem, op, source_benefactive: arm.source_benefactive })
        });
    }
    token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "欲しい").then(|| {
        let (stem, op) = hoshii_benefactive(stem);
        TeAuxVerbHit { stem, op, source_benefactive: false }
    })
}

fn preparative_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    (site.lemma == "置く").then(|| {
        let preparative = preparative_stem(site.stem);
        auxiliary_potential(site.token, preparative, "Preparative", "PreparativePotential")
    })
}

fn come_override(stem: &Stem, input: &ChainInput<'_>) -> Option<(Stem, &'static str)> {
    if is_become_stem(stem) {
        return Some((stem.clone(), "BecomeContinuing"));
    }
    if arises_by_itself(stem, input) {
        return Some((stem.clone(), "ComeAbsorbed"));
    }
    if is_come_stem(stem) {
        return Some((stem.clone(), "ComeAbsorbed"));
    }
    if let Some(changed) = gradual_change_stem(stem) {
        return Some((changed, "BecomeContinuing"));
    }
    weather_onset_stem(stem, input).map(|onset| (onset, "WeatherOnset"))
}

const BECOME_ENDINGS: [char; 2] = ['되', '지'];

fn arises_by_itself(stem: &Stem, input: &ChainInput<'_>) -> bool {
    stem.text.ends_with(BECOME_ENDINGS)
        && input.content.last().is_some_and(|head| {
            semantic_class::has(head.lemma.as_ref(), SemClass::SpontaneousPerceptionVerb)
        })
}

const ONWARD_TAIL: &str = " 나가";

fn looks_onward(input: &ChainInput<'_>) -> bool {
    let Some((env, index)) = input.ctx.next.lazy.env_and_index() else {
        return false;
    };
    let Some(end) = env.segments.get(index).map(|segment| segment.function.end) else {
        return false;
    };
    let before = &env.tokens[..end.min(env.tokens.len())];
    let start = before.iter().rposition(Token::is_sentence_end_mark).map_or(0, |at| at + 1);
    let clause = &before[start..];
    clause.iter().enumerate().any(|(at, token)| {
        let lemma = token.lemma.as_ref();
        semantic_class::has(lemma, SemClass::OnwardAdverb)
            || (semantic_class::has(lemma, SemClass::OnwardStartNoun)
                && clause.get(at + 1).is_some_and(|next| next.is_surface(pos::CASE_PARTICLE, "から")))
    })
}

fn carries_on(site: &TeAuxVerbSite, kind: TeAuxKind) -> Option<Stem> {
    let carries = kind == TeAuxKind::Go
        && site.lemma == "行く"
        && site.stem.kind == PredKind::Action
        && names_volitional_act(site.input.content, &ONWARD_EXEMPT_CLASSES)
        && looks_onward(site.input);
    carries.then(|| {
        let layer = Layer::new(LayerOp::TeAux(kind), Join::A, ONWARD_TAIL, PredKind::Action);
        Stem::layered(site.stem, layer)
    })
}

const ONWARD_EXEMPT_CLASSES: [SemClass; 4] =
    [
    SemClass::Nonvolitional,
    SemClass::MotionVerb,
    SemClass::PathMotionVerb,
    SemClass::GoalMotionVerb,
];

fn urges_departure(site: &TeAuxVerbSite) -> bool {
    let urges = |token: &Token| token.form.is(JaForm::Volitional) || token.form.is(JaForm::Imperative);
    let asks_masen_ka = site
        .after
        .first()
        .is_some_and(|masu| masu.is_masu() && masu.form.is(JaForm::Irrealis))
        && site.after.last().is_some_and(|ka| ka.is_surface(pos::FINAL_PARTICLE, "か"));
    urges(site.token) || site.after.first().is_some_and(urges) || asks_masen_ka
}

fn closes_sentence(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) || token.lemma.as_ref() == "下さる" || token.is_sentence_end_mark()
}

fn requests_by_te(site: &TeAuxVerbSite) -> bool {
    matches!(
        site.after,
        [te, rest @ ..] if te.lemma.as_ref() == "て" && rest.iter().all(closes_sentence)
    )
}

fn orders_departure(site: &TeAuxVerbSite) -> bool {
    site.token.form.is(JaForm::Imperative) || requests_by_te(site)
}

fn requests_departure(site: &TeAuxVerbSite) -> bool {
    requests_by_te(site) || match site.after {
        [ba, rest @ ..] if ba.lemma.as_ref() == "ば" => rest.iter().all(closes_sentence),
        [tara, rest @ ..] if tara.lemma.as_ref() == "た" && tara.form.is(JaForm::Conditional) => {
            rest.iter().all(closes_sentence)
        }
        _ => false,
    }
}

fn asks_departure(site: &TeAuxVerbSite) -> bool {
    let asks = |token: &Token| token.is_question_mark() || token.is_surface(pos::FINAL_PARTICLE, "か");
    site.after.last().is_some_and(asks)
        && site.after.iter().all(|token| {
            asks(token) || token.is_masu() || token.is_nai() || token.lemma.as_ref() == "の"
        })
}

fn departure_after_host(site: &TeAuxVerbSite) -> Option<simple::Departure> {
    let departure = simple::departure_of(site.host?.lemma_before_choice())?;
    let departs = urges_departure(site) || requests_departure(site) || asks_departure(site);
    (departs && !goes_on_over_time(site)).then_some(departure)
}

fn goes_on_over_time(site: &TeAuxVerbSite) -> bool {
    site.input.ctx.prev.duration_before() || site.input.tokens.iter().any(|token| token.lemma.as_ref() == "ずつ")
}

fn announces_return(site: &TeAuxVerbSite) -> bool {
    site.input.ctx.next.is_final()
        && site
            .after
            .iter()
            .all(|token| token.is(pos::FINAL_PARTICLE) || (token.is_masu() && token.form.function.ends_clause()))
        && (site.token.form.function.ends_clause() || site.polite_follows)
}

fn act_then_motion_stem(site: &TeAuxVerbSite, kind: TeAuxKind) -> Option<Stem> {
    let tail = match kind {
        TeAuxKind::Go => "고 가",
        TeAuxKind::Come => "고 오",
        _ => return None,
    };
    let past = site
        .after
        .iter()
        .find(|token| token.lemma.as_ref() != "ます")
        .is_some_and(|token| token.is_lemma(pos::AUX_VERB, "た"));
    let host = site.host?;
    let sense_retagged =
        host.lemma.tail_kind() == crate::lemma::TailKind::Sense && host.chosen_sense().is_none();
    let retagged_base = sense_retagged.then(|| host.lemma.untagged());
    let link = simple::motion_link(
        host.lemma_before_choice(),
        retagged_base,
        &site.stem.text,
        site.lemma,
        past,
    )?;
    if goes_on_over_time(site) {
        return None;
    }
    Some(match link {
        simple::MotionLink::Dropped if !announces_return(site) && !orders_departure(site) => {
            site.stem.clone()
        }
        _ => Stem::layered(
            site.stem,
            Layer::new(LayerOp::TeAux(kind), Join::Go, tail, PredKind::Action),
        ),
    })
}

fn departing_stem(stem: &Stem, departure: simple::Departure) -> Stem {
    let (base, tail) = match departure {
        simple::Departure::AfterDone => (stem.clone(), "고 가"),
        simple::Departure::Meanwhile => (stem.clone(), "다 가"),
        simple::Departure::AfterStay => (stem.past_korean_only(), "다 가"),
    };
    let layer = Layer::new(LayerOp::TeAux(TeAuxKind::Go), Join::Go, tail, PredKind::Action);
    Stem::layered(&base, layer)
}

fn leaves_and_returns(site: &TeAuxVerbSite) -> bool {
    site.host.is_some_and(|host| semantic_class::has_sym(host.lemma.sym(), SemClass::RoundTripVerb))
}

fn returning_stem(stem: &Stem) -> Stem {
    let layer = Layer::new(LayerOp::TeAux(TeAuxKind::Come), Join::Go, "다 오", PredKind::Action);
    Stem::layered(&stem.past_korean_only(), layer)
}

const CONTRACTED_GOING: char = 'っ';

fn turned_by_going(site: &TeAuxVerbSite, kind: TeAuxKind) -> Option<Stem> {
    let goes = kind == TeAuxKind::Go
        && site.lemma == "行く"
        && !site.token.surface.starts_with(CONTRACTED_GOING);
    goes.then(|| turned_motion(site.stem, AWAY_MOTION)).flatten()
}

pub fn moves_after_agent_acts(motion: &Token, stem: &Stem, returns: bool) -> Option<(Stem, &'static str)> {
    if !is_directional_auxiliary(motion) {
        return None;
    }
    let row = simple::find(motion.lemma_before_choice())?;
    let tail = match row.kind {
        TeAuxKind::Go if returns => "서 갔다 오",
        TeAuxKind::Go => "서 가",
        TeAuxKind::Come => "서 오",
        _ => return None,
    };
    let moved = Stem::layered(stem, Layer::new(LayerOp::TeAux(row.kind), Join::A, tail, PredKind::Action));
    Some(directional_potential(motion, moved, row.op))
}

fn simple_table_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let row = simple::find(site.lemma)?;
    if row.kind == TeAuxKind::Go
        && let Some(departure) = departure_after_host(site)
    {
        return Some((departing_stem(site.stem, departure), row.op));
    }
    if row.kind == TeAuxKind::Come
        && let Some(overridden) = come_override(site.stem, site.input)
    {
        return Some(overridden);
    }
    if row.kind == TeAuxKind::Come && leaves_and_returns(site) {
        return Some((returning_stem(site.stem), row.op));
    }
    let host = if site.stem.fused_aux == Some(row.kind) {
        site.stem.clone()
    } else if let Some(separate) = act_then_motion_stem(site, row.kind) {
        separate
    } else if let Some(turned) = turned_by_going(site, row.kind) {
        turned
    } else if let Some(carried) = carries_on(site, row.kind) {
        carried
    } else {
        Stem::layered(site.stem, row.layer(site.stem))
    };
    Some(directional_potential(site.token, host, row.op))
}

fn is_lent_or_returned(stem: &Stem) -> bool {
    matches!(stem.text.as_str(), "빌려주" | "돌려주")
}

fn borrow_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let borrows = site.lemma == "貰う"
        && is_lent_or_returned(site.stem)
        && !site.token.form.is(JaForm::Volitional)
        && !site.masu_follows_potential_form();
    if !borrows {
        return None;
    }
    let source = if site.stem.text == "빌려주" { "빌리" } else { "돌려받" };
    let base = Stem::regular(source, PredKind::Action).derived_from(site.stem);
    if site.token.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
        Some((potential_stem(&base), "BorrowPotential"))
    } else {
        Some((base, "Borrow"))
    }
}

fn honored_giver_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let absorbs = site.lemma == "貰う"
        && site.giver_honored
        && site.token.conjugation_type.is(ctype::GODAN)
        && !site.token.form.is(JaForm::Volitional);
    absorbs.then(|| {
        (Stem::layered(site.stem, Layer::benefactive_honorific_absorbed()), "BenefactiveHonorific")
    })
}

fn give_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let gives = semantic_class::has(site.lemma, SemClass::TeauxBenefactiveGiveLemma)
        && !(site.lemma == "貰う" && site.masu_follows_potential_form());
    if !gives {
        return None;
    }
    let stem = site.stem;
    let given_stem = if matches!(stem.aux(), Some(AuxLayer::Benefactive { .. })) {
        stem.clone()
    } else {
        let given = benefactive_layer(benefactive::named::GIVE_TE);
        Stem::layered(stem, given).inherit_source(stem)
    };
    let given_stem = if semantic_class::has(site.lemma, SemClass::TeauxHumbleGiveLemma) {
        humble_give_stem(&given_stem).unwrap_or(given_stem)
    } else {
        given_stem
    };
    let potential = morau_negated_potential(site.token, site.after, site.input)
        || is_ra_dropped_potential(site.token);
    if potential {
        Some((potential_stem(&given_stem), "Benefactive"))
    } else {
        Some(auxiliary_potential(site.token, given_stem, "Benefactive", "Benefactive"))
    }
}

fn honorific_potential_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let applies = semantic_class::has(site.lemma, SemClass::TeauxBenefactiveHonorificLemma)
        && site.token.conjugation_type.is(ctype::SHIMO_ICHIDAN)
        && !site.token.form.is_plain(JaForm::Conditional);
    if !applies {
        return None;
    }
    let stem = site.stem;
    let already = matches!(stem.aux(), Some(AuxLayer::Benefactive { .. }));
    let spaced = stem.outer_is_spaced_benefactive();
    let benefactive = if !already {
        let given = benefactive_layer(benefactive::named::GIVE_TE);
        Some(Stem::layered_regular(stem, given))
    } else if spaced {
        None
    } else {
        let respaced = benefactive_layer(benefactive::named::GIVE_TE_RESPACED);
        Some(Stem::layered_regular(stem, respaced))
    };
    let honorific_base = benefactive.as_ref().unwrap_or(stem);
    let honored = Stem::layered_regular(honorific_base, Layer::honorific(Join::Eu, "으시"));
    if closes_on_past_statement(site.after) {
        return Some((honored, "BenefactiveHonorific"));
    }
    Some((potential_stem(&honored), "BenefactiveHonorificPotential"))
}

fn closes_on_past_statement(after: &[Token]) -> bool {
    let polite = usize::from(after.first().is_some_and(Token::is_masu));
    let [ta, rest @ ..] = after.get(polite..).unwrap_or_default() else {
        return false;
    };
    ta.is_ta_aux()
        && ta.form.is_plain(JaForm::Terminal)
        && rest
            .iter()
            .find(|token| !matches!(token.surface.as_ref(), "ね" | "よ" | "な"))
            .is_none_or(|token| {
                matches!(token.surface.as_ref(), "」" | "』")
                    || (token.is_sentence_break_mark() && !token.is_question_mark())
            })
}

fn honorific_noun_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    semantic_class::has(site.lemma, SemClass::HonorificNounAuxVerb).then(|| {
        (Stem::layered(site.stem, Layer::benefactive_honorific_absorbed()), "BenefactiveHonorific")
    })
}

fn resultative_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    (site.lemma == "有る").then(|| {
        (Stem::layered_regular(site.stem, Layer::resultative(Join::A)), "ResultState")
    })
}

fn honorific_state_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    let describes = site.host.is_some_and(|host| host.is(pos::ADJECTIVE))
        && site.stem.korean_kind() == PredKind::Descriptive;
    (site.lemma == "いらっしゃる" && describes).then(|| {
        let honored = Layer::honorific_as(Join::Eu, "으시", PredKind::Descriptive);
        (Stem::layered_regular(site.stem, honored).as_honorific_si(), "HonorificState")
    })
}

fn closes_in_the_present(site: &TeAuxVerbSite) -> bool {
    match site.after {
        [masu, next, ..] if masu.is_masu() => !next.is_ta_aux() && !is_negation_morpheme(next),
        [first, ..] if first.is_ta_aux() || first.is_te_de() || is_negation_morpheme(first) => false,
        _ => true,
    }
}

fn explains_with_no(after: &[Token]) -> bool {
    match after {
        [no] => no.is_explanatory_no(),
        [no, next, ..] => {
            no.is_explanatory_no()
                && (next.is(pos::FINAL_PARTICLE)
                    || next.is_copula_volitional()
                    || matches!(next.copula_form(), Some(CopulaForm::Plain | CopulaForm::Polite)))
        }
        [] => false,
    }
}

fn honored_state_reached(site: &TeAuxVerbSite) -> Option<Stem> {
    let content = site.input.honored_verb.as_ref().map_or(site.input.content, std::slice::from_ref);
    let directly_on_verb = site
        .host
        .is_some_and(|host| site.input.content.last().is_some_and(|last| std::ptr::eq(host, last)));
    if !directly_on_verb {
        return None;
    }
    let honored = honorific_si_stem(site.stem);
    if site.stem.korean_kind() == PredKind::Descriptive {
        return Some(Stem { kind: PredKind::Descriptive, ..honored });
    }
    if crate::teiru_aspect::present_by_head(content, &site.stem.text) {
        return Some(honored);
    }
    let reached = crate::teiru_aspect::resolve(content)
        .is_some_and(|(aspect, _)| aspect == crate::teiru_aspect::Aspect::Completed);
    reached.then(|| {
        let modifies_noun = site.token.form.is_plain(JaForm::Adnominal)
            && !explains_with_no(site.after)
            && !site.after.first().or(site.input.ctx.next.content_first_token).is_some_and(|next| {
                next.is_lemma(pos::NOUN_AUX_STEM, "そう-伝聞") || next.is_lemma(pos::NOUN, "筈")
            });
        if modifies_noun {
            Stem { kind: PredKind::Descriptive, ..honored }
        } else if closes_in_the_present(site) {
            Stem { kind: PredKind::Descriptive, ..honored.past() }
        } else {
            honored
        }
    })
}

fn honorific_progressive_arm(site: &TeAuxVerbSite) -> Option<(Stem, &'static str)> {
    if site.lemma != "いらっしゃる" {
        return None;
    }
    if let Some(reached) = honored_state_reached(site) {
        return Some((reached, "HonorificState"));
    }
    let host = site.input.honored_verb.as_ref().or(site.input.content.last())?;
    let stays_in_result = !site.stem.text.ends_with('하')
        && !super::voice::clause_writes_object(site.input.ctx)
        && is_progressive_result_state_content(std::slice::from_ref(host));
    let honored = if stays_in_result {
        Stem::layered(site.stem, Layer::resultative_honorific(PredKind::Action))
    } else {
        Stem::layered(site.stem, Layer::progressive_honorific(PredKind::Action))
    };
    Some((honored, "HonorificProgressive"))
}

fn hoshii_benefactive(stem: &Stem) -> (Stem, &'static str) {
    (
        Stem::layered_regular(stem, desire_layer(desire::named::HOPE_TE_HOSHII_GYEOT)),
        "DesiderativeBenefactive",
    )
}

pub fn compound_motion_override(
    head: &Token,
    aux: &Token,
    previous_last_token: Option<&Token>,
) -> Option<(Stem, &'static str)> {
    if !aux.is(pos::VERB_NON_INDEPENDENT) {
        return None;
    }
    let aux_lemma = aux.lemma_before_choice();
    let text = compound_motion::korean(aux_lemma, head)
        .or_else(|| yaru_motion(aux_lemma, head, previous_last_token))?;
    Some((Stem::new(text, PredKind::Action), "CompoundMotion"))
}

fn yaru_motion(
    aux: &str,
    head: &Token,
    previous_last_token: Option<&Token>,
) -> Option<&'static str> {
    if head.lemma.as_ref() != "遣る" {
        return None;
    }
    match aux {
        "来る" if !previous_last_token_blocks_yaru_kuru(previous_last_token) => Some("오"),
        "行く" if !previous_last_token_blocks_yaru_iku(previous_last_token) => Some("해 나가"),
        _ => None,
    }
}

pub fn previous_last_token_blocks_yaru_kuru(previous_last_token: Option<&Token>) -> bool {
    previous_last_token.is_some_and(|token| {
        (token.is(pos::PARTICLE)
            && semantic_class::has_sym(token.surface.sym(), SemClass::TeauxWoMoSurface))
            || (token.is(pos::ADVERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::YaruActionAdverb))
    })
}

pub fn previous_last_token_blocks_yaru_iku(previous_last_token: Option<&Token>) -> bool {
    previous_last_token.is_some_and(|token| {
        token.is(pos::ADVERB) && token.is_deictic_adverb_surface()
    })
}

pub fn is_iru_auxiliary(token: &Token) -> bool {
    token.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        || is_contracted_iru(token)
        || is_toru_auxiliary(token)
}

pub fn is_contracted_iru(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "てる")
}

pub fn is_toru_auxiliary(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "とる")
}

pub fn only_request_trailing(rest: &[Token]) -> bool {
    rest.iter()
        .all(|token| {
            token.is(pos::FINAL_PARTICLE)
                && semantic_class::has_sym(token.surface.sym(), SemClass::NeYoSurface)
        })
}

pub fn finals_or_empty(rest: &[Token]) -> bool {
    rest.is_empty() || trailing_final_particles_only(rest)
}

pub fn trailing_final_particles_only(rest: &[Token]) -> bool {
    !rest.is_empty()
        && rest.iter().all(|token| token.is_plain_final_particle(SemClass::LightFinalParticle))
}

pub fn is_change_or_passive_before_tame(
    input: &ChainInput<'_>,
    tokens: &[Token],
    cursor: usize,
) -> bool {
    let before: Vec<&Token> = input.content.iter().chain(tokens[..cursor].iter()).collect();
    let Some(last) = before.last() else {
        return false;
    };
    if last.is_passive_aux()
        || (last.is(pos::VERB)
            && semantic_class::has_sym(last.lemma.sym(), SemClass::PcIsChangeOrPassiveBeforeTame))
    {
        return true;
    }
    matches!(
        before.as_slice(),
        [.., noun, suru] if noun.is_lemma(pos::NOUN, "発生") && suru.is(pos::VERB) && suru.lemma.as_ref() == "為る"
    )
}

impl DarouSite {
    pub fn of(input: &ChainInput<'_>) -> Self {
        let next = &input.ctx.next;
        Self {
            sentence_final: input.ctx.next.is_final(),
            comma: next.is_comma(),
            question: next.is_question_punct(),
            remind: !next.sentence.wh_before,
        }
    }
}

pub fn is_ni_mo_hodo(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let Some([ni, mo]) = input.tokens.get(state.cursor..) else {
        return false;
    };
    ni.is_surface(pos::CASE_PARTICLE, "に")
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && input.next_first().is_some_and(|next| next.lemma.as_ref() == "程")
}
