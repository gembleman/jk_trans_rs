use jk_trans_lexicon::korean_predicate_pos::is_basic_adjective;
use super::site::SiteCtx;
use super::*;
use crate::symbol_map::GARU_PASSIVE_RECEIVING;
use crate::transfer::grammar::{WonderedClause, WonderedFavour, has_clause_interrogative_before};

const GARU_SPAN: usize = 1;
const GARU_PASSIVE_SPAN: usize = 2;
const HONORIFIC_FAVOUR_LEMMAS: [&str; 2] = ["頂く", "下さる"];

pub mod bakari_only;
pub mod darou_confirm;
pub mod naide_auxiliary;
pub mod reminder_janai;
pub mod without_doing;

pub use self::naide_auxiliary::match_naide_auxiliary;
use self::without_doing::without_doing;

fn stem_below_resultative(stem: &Stem) -> Option<Stem> {
    let data = stem.layer_data()?;
    let (outer, inner_layers) = data.layers.split_last()?;
    if outer.op != LayerOp::Resultative {
        return None;
    }
    Some(inner_layers.iter().fold((*data.root).clone(), |below, layer| {
        Stem::layered(&below, layer.clone())
    }))
}

fn is_prohibitive_nai(nai: &Token, input: &ChainInput<'_>) -> bool {
    (nai.has_nai_spelling()
        || semantic_class::has_sym(nai.surface.sym(), SemClass::MoodNaiVariantSurface))
        && !input.head_is_potential_like
        && !input.content.last().is_some_and(|t| {
            crate::transfer::rewrite_table::CommonList::NaQuoteStative.contains_untagged(&t.lemma)
        })
}

fn text_below_progressive(state: &ChainState, input: &ChainInput<'_>) -> Option<String> {
    if let Some(without_progressive) = state.stem.without_outer_layer(LayerOp::Progressive) {
        return Some(without_progressive.text);
    }
    if let Some(below) = stem_below_resultative(&state.stem) {
        return Some(below.text);
    }
    if state.stem.outer_is_progressive() {
        return state.stem.text.strip_suffix("고 있").map(str::to_owned);
    }
    let marked_by_source = crate::teiru_aspect::is_present_marked(input.content)
        || (state.tense.completed_by_source_aspect() && state.stem.kind == PredKind::Action);
    marked_by_source.then(|| state.stem.text.clone())
}

fn prohibitive_base_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    let previous = state.cursor.checked_sub(1).map(|index| &input.tokens[index]);
    if state.last != ChainTag::Progressive {
        let bare_action = state.stem.kind == PredKind::Action
            && previous.is_none_or(|t| t.is(pos::AUX_VERB) && t.has_voice_lemma());
        return bare_action.then(|| state.stem.clone());
    }
    if !previous.is_some_and(|t| {
        t.is_lemma(pos::AUX_VERB, "てる")
            && semantic_class::has_sym(t.surface.sym(), SemClass::TeDeSurface)
    }) {
        return None;
    }
    let inner = text_below_progressive(state, input)?;
    Some(
        Stem::regular(inner, PredKind::Action)
            .with_text_origin_of(&state.stem)
            .derived_from(&state.stem),
    )
}

fn closes_as_prohibition(nai: &Token, tail: &[Token], input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    if next.is_question_punct() || next.punct.punct_run_has_question {
        return false;
    }
    let particle = |t: &Token, lemma: &str| {
        t.is_lemma(pos::FINAL_PARTICLE, lemma) && !t.has_wave_dash()
    };
    match tail {
        [] if nai.surface.as_ref() == "ない" => next.punct.is_exclaim_punct,
        [] => {
            next.punct.is_exclaim_punct
                || next.is_period_punct()
                || next.is_end_or_bracket()
        }
        [t] => particle(t, "ぞ") || particle(t, "ぜ") || particle(t, "よ") || particle(t, "わ"),
        [wa, yo] => particle(wa, "わ") && particle(yo, "よ"),
        _ => false,
    }
}

pub fn prohibitive_n_janai(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let [_, nai, tail @ ..] = &input.tokens[state.cursor + 1..] else {
        return None;
    };
    if !is_prohibitive_nai(nai, input) {
        return None;
    }
    let base = prohibitive_base_stem(state, input)?;
    if !closes_as_prohibition(nai, tail, input) {
        return None;
    }
    Some(Proposal::Done(
        base,
        state.source_inflection(FrameEnding::PROHIBITIVE, "chain.prohibitive_n_janai"),
        vec![Note::new(state.cursor, input.tokens.len(), "ProhibitiveNJanai")],
    ))
}

pub fn is_closed_predicate_form(tokens: &[Token], index: usize) -> bool {
    let token = &tokens[index];
    let predicate_class = token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || token.is(pos::AUX_VERB)
        || token.is(pos::SUFFIX_ADJECTIVAL);
    let permissive_ii = (token.is_lemma(pos::ADJECTIVE_NON_INDEPENDENT, "良い")
        || semantic_class::has_sym(token.lemma.sym(), SemClass::GoodWishLemma))
        && !(index >= 1 && tokens[index - 1].is_te_de());
    predicate_class
        && token.form.is(JaForm::Terminal)
        && !token.is_godan_potential_verb()
        && !permissive_ii
}

pub struct ReminderNegation {
    pub head_len: usize,
    pub uses_dewa: bool,
    pub polite: bool,
}

pub fn reminder_negation_shape(tokens: &[Token]) -> Option<ReminderNegation> {
    let is_nai = Token::is_nai_adjective;
    let is_ja = Token::is_fused_copula;
    let is_de = |t: &Token| {
        t.is_de_copula_or_case()
    };
    let is_wa = |t: &Token| t.is_lemma(pos::BINDING_PARTICLE, "は");
    match tokens {
        [ja, nai, ..] if is_ja(ja) && is_nai(nai) => {
            Some(ReminderNegation { head_len: 2, uses_dewa: false, polite: false })
        }
        [ja, ari, mase, n, ..]
            if is_ja(ja) && ari.is_polite_existence_stem() && mase.is_masu_mase() && n.is_zu_n() =>
        {
            Some(ReminderNegation { head_len: 4, uses_dewa: false, polite: true })
        }
        [de, wa, nai, ..] if is_de(de) && is_wa(wa) && is_nai(nai) => {
            Some(ReminderNegation { head_len: 3, uses_dewa: true, polite: false })
        }
        [de, wa, ari, mase, n, ..]
            if is_de(de)
                && is_wa(wa)
                && ari.is_polite_existence_stem()
                && mase.is_masu_mase()
                && n.is_zu_n() =>
        {
            Some(ReminderNegation { head_len: 5, uses_dewa: true, polite: true })
        }
        _ => None,
    }
}

pub fn darou_reminder_head(input: &ChainInput<'_>) -> bool {
    input.content.last().is_some_and(|head| semantic_class::has_text(head.lemma.text(), SemClass::DarouReminderVerb))
}

pub fn darou_keeps_confirm(state: &ChainState, input: &ChainInput<'_>) -> bool {
    let Some(head) = input.content.last() else {
        return false;
    };
    let lemma = head.lemma.as_ref();
    let reminder = state.tense.reading() == Tense::Past && darou_reminder_head(input);
    let consent = state.tense.reading() == Tense::NonPast
        && semantic_class::has(lemma, SemClass::DarouConsentHead)
        && input
            .prev_last()
            .is_none_or(|t| t.is(pos::ADVERB) || t.is(pos::INTERJECTION) || t.is(pos::SUPPLEMENTARY_SYMBOL));
    reminder || consent
}

pub fn wonder_to_context(input: &ChainInput<'_>, thought_only: bool) -> bool {
    let next = &input.ctx.next;
    match next.kind() {
        None | Some(BunsetsuKind::Symbol) => true,
        Some(BunsetsuKind::Predicate) => {
            !thought_only
                || next
                    .content_first_token
                    .is_some_and(|t| semantic_class::has_sym(t.lemma.untagged_sym(), SemClass::WonderFollow))
        }
        _ => false,
    }
}

pub fn wonder_to_object_verb(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    if next.kind() != Some(BunsetsuKind::Nominal) || next.is_comma() {
        return false;
    }
    if next.content_first_token.is_some_and(|t| t.surface.as_ref() == "思い") {
        return true;
    }
    next.next_next_kind == Some(BunsetsuKind::Predicate)
        && next.function_first_token.is_some_and(|t| {
            t.is_surface(pos::CASE_PARTICLE, "を") || t.is_surface(pos::CASE_PARTICLE, "に")
        })
        && next.next_next_content_first_token.is_some_and(|t| {
            t.lemma.as_ref() == "見る" || !super::pattern::quote_verb_licenses_tte(std::slice::from_ref(t))
        })
}

pub fn wonder_to_after_adverb(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    next.kind() == Some(BunsetsuKind::Adverbial)
        && next
            .next_verb_token(NextVerbSkip::ADVERB)
            .is_some_and(|t| semantic_class::has_sym(t.lemma.untagged_sym(), SemClass::WonderFollow))
}

pub fn wonder_to_adverb_verb(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    match next.kind() {
        Some(BunsetsuKind::Adverbial) => {
            next.next_next_kind == Some(BunsetsuKind::Predicate)
                && next.next_next_content_first_token.is_some_and(|t| !super::pattern::takes_tte_quote(t))
        }
        Some(BunsetsuKind::Nominal) => {
            !next.is_comma()
                && next.function_first_token.is_none()
                && next.next_next_kind == Some(BunsetsuKind::Adverbial)
        }
        _ => false,
    }
}

pub fn wonder_conn(state: &ChainState, input: &ChainInput<'_>) -> FrameEnding {
    let preceded_by_no = state.cursor > 0
        && input.tokens[state.cursor - 1].is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(
            input.tokens[state.cursor - 1].surface.sym(),
            SemClass::TailNominalizer,
        );
    if preceded_by_no { ir::WONDER_NOMINALIZED } else { ir::WONDER_VOLITIONAL }
}

pub fn host_is_volitional(state: &ChainState, input: &ChainInput<'_>) -> bool {
    input.cform_before_or_head(state.cursor).is_some_and(|form| form.is(JaForm::Volitional))
}

fn wondered_clause(state: &ChainState, input: &ChainInput<'_>) -> WonderedClause {
    let site = input.ctx.next.lazy.env_and_index();
    let segment = site.map(|(env, index)| (env.tokens, &env.segments[index].span));
    WonderedClause {
        volitional: host_is_volitional(state, input),
        interrogative: segment
            .is_some_and(|(tokens, span)| has_clause_interrogative_before(tokens, span.end)),
        negated: state.polarity == Polarity::Negative,
        potential: segment.is_some_and(|(tokens, span)| {
            tokens[span.start..span.end].iter().any(Token::marks_potential)
        }),
        favour: segment.and_then(|(tokens, span)| wondered_favour(&tokens[span.start..span.end])),
    }
}

fn wondered_favour(clause: &[Token]) -> Option<WonderedFavour> {
    let asked = clause
        .iter()
        .rev()
        .find(|token| token.is(pos::VERB) || token.is(pos::VERB_NON_INDEPENDENT))
        .filter(|verb| semantic_class::has_sym(verb.lemma.untagged_sym(), SemClass::TeBenefactiveAuxLemma))?;
    let honorific = HONORIFIC_FAVOUR_LEMMAS.contains(&asked.lemma_untagged());
    Some(if honorific { WonderedFavour::Honorific } else { WonderedFavour::Plain })
}

pub fn wonder_idiom_conn(state: &ChainState, input: &ChainInput<'_>) -> Option<FrameEnding> {
    Some(match wonder_idiom(wondered_clause(state, input), input.ctx.next.thought_follow())? {
        WonderIdiom::Bare => ir::WONDER_VOLITIONAL_BARE,
        WonderIdiom::Na => ir::WONDER_NA,
        WonderIdiom::Jul => ir::KNEW_THAT,
        WonderIdiom::Sip => ir::WONDER_MUSED,
        WonderIdiom::Gat => ir::SEEMS,
    })
}

pub fn plain_adjectival_host(state: &ChainState, input: &ChainInput<'_>) -> bool {
    if state.cursor == 0 {
        return input
            .content
            .last()
            .is_some_and(|t| t.is(pos::ADJECTIVE) && t.form.is_plain(JaForm::Terminal));
    }
    let previous = &input.tokens[state.cursor - 1];
    previous.form.is_plain(JaForm::Terminal)
        && ((previous.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(previous, SemClass::MoodNaiTaTaiLemma))
            || (previous.is(pos::ADJECTIVE)
                && semantic_class::has_sym(
                    previous.lemma.untagged_sym(),
                    SemClass::MoodNaiHoshiiLemma,
                ))
            || is_easy_hard_suffix(previous))
}

pub fn is_response_past(input: &ChainInput<'_>) -> bool {
    let Some(head) = input.content.first() else {
        return false;
    };
    semantic_class::has_sym(head.lemma.sym(), SemClass::ResponsePast)
        || (semantic_class::has_sym(head.lemma.sym(), SemClass::ResponsePastPraise)
            && input.prev_last().is_some_and(|before| {
                (before.is(pos::ADVERB) || before.is(pos::ADJECTIVE))
                    && semantic_class::has_sym(before.surface.sym(), SemClass::ResponsePastPraise)
            }))
}

fn is_adjective_of_absence(stem: &Stem) -> bool {
    let word = stem.text.rsplit(' ').next().unwrap_or_default();
    stem.kind == PredKind::Existence
        && word.chars().count() > 1
        && is_basic_adjective(&format!("{word}다"))
}

fn is_lexical_descriptive_host(state: &ChainState, input: &ChainInput<'_>) -> bool {
    (state.stem.kind == PredKind::Descriptive || is_adjective_of_absence(&state.stem))
        && state.stem.source.is_some()
        && !input.adnominal_head_first().is_some_and(super::closing::is_time_head_noun)
}

pub fn is_stative_adnominal_host(state: &ChainState, input: &ChainInput<'_>) -> bool {
    state.cursor == 0
        && input.content.last().is_some_and(|last| last.is(pos::VERB))
        && (is_lexical_descriptive_host(state, input)
            || is_progressive_stative_content(input.content)
            || is_progressive_present_content(input.content))
        && !input
            .adnominal_head_first()
            .is_some_and(|head| !head.is(pos::NOUN) || head.lemma.as_ref() == "筈")
}

fn is_kure_question_request(aux: &Token, rest: &[Token], input: &ChainInput<'_>) -> bool {
    let is_question_final_lemma = |t: &Token| t.is_final_particle_of(SemClass::KaKashiraLemma);
    semantic_class::has_sym(aux.lemma.sym(), SemClass::PcTokenPredHit4)
        && (aux.form.function.ends_clause()
            || aux.form.is_plain(JaForm::Irrealis)
            || rest.first().is_some_and(|t| t.is(pos::AUX_VERB) && t.lemma.as_ref() == "ます"))
        && input.ctx.next.is_final()
        && rest.iter().enumerate().all(|(index, t)| {
            is_question_final_lemma(t)
                || (t.is_surface(pos::FINAL_PARTICLE, "な") && index > 0 && is_question_final_lemma(&rest[index - 1]))
                || (t.is(pos::AUX_VERB)
                    && semantic_class::has_exact_lemma(t, SemClass::MoodNaiMasuZuLemma))
        })
        && (input.ctx.next.is_question_punct() || rest.iter().any(is_question_final_lemma))
}

pub(super) fn perfect_cannot_stem(stem: &Stem) -> Option<Stem> {
    (stem.focus.is_none() && stem.outer_is_potential())
        .then(|| potential_ji_mot_stem(stem))
        .flatten()
}

pub(super) fn potential_ji_mot_stem(stem: &Stem) -> Option<Stem> {
    let inner = stem.ability_base()?;
    let marked = Stem::layered_regular(&inner, Layer::marker(LayerOp::Potential { sahen: false }, PredKind::Action));
    Some(Stem::layered_regular(
        &marked,
        ability_layer(ability::named::CANNOT_JI_MOT),
    ))
}

fn unnegated_late_stem(stem: &Stem) -> Option<Stem> {
    let head = late_negation_head(stem)?;
    Some(Stem::new(format!("{head}제때 오"), PredKind::Action).derived_from(stem))
}

fn bakari_stem(stem: &Stem) -> Stem {
    let layer = Layer::phrase(Join::Go, "기만 하", PredKind::Action);
    Stem::layered_regular(stem, layer)
}

pub fn desiderative_layer(aux: &Token, after: &[Token]) -> Layer {
    let past_tail = aux.form == CForm::CONTINUATIVE_SOKUONBIN
        && after
            .first()
            .is_some_and(|t| t.is_ta_aux() && t.form.function.ends_clause());
    if past_tail {
        desire_layer(desire::named::HOPE_HOSHII_TA)
    } else {
        desire_layer(desire::named::HOPE_HOSHII_GYEOT)
    }
}

pub fn desiderative_stem(origin: &Stem, head: &str, aux: &Token, after: &[Token]) -> Stem {
    let layer = desiderative_layer(aux, after);
    Stem::layered_text_regular_over(origin, head, PredKind::Action, layer)
}

fn naide_kudasaru_len(tail: &[Token]) -> Option<usize> {
    let first = tail.first()?;
    if first.lemma.as_ref() == "下さる" {
        return match first.form {
            form if form.is(JaForm::Imperative) => Some(1),
            CForm::CONTINUATIVE_SOKUONBIN => Some(1),
            CForm::CONTINUATIVE_I_ONBIN
                if tail.get(1).is_some_and(|t| {
                    t.is_masu()
                        && t.form.function.ends_clause()
                }) =>
            {
                Some(2)
            }
            _ => None,
        };
    }
    (first.lemma.as_ref() == "下される"
        && first.form.is_plain(JaForm::Continuative)
        && semantic_class::has_sym(first.surface.sym(), SemClass::MoodKudasareSurface))
    .then_some(1)
}

pub fn zu_potential_connective_stem(state: &ChainState, input: &ChainInput<'_>) -> Option<Stem> {
    let token = &input.tokens[state.cursor];
    let is_connective_zu = token.is_lemma(pos::AUX_VERB, "ず")
        && token.form.is_plain(JaForm::Continuative)
        && state.cursor + 1 == input.tokens.len()
        && !input.ctx.phrase_stem;
    (is_connective_zu && state.polarity == Polarity::Affirmative && stem_is_potential_text(&state.stem))
        .then(|| potential_ji_mot_stem(&state.stem))
        .flatten()
}

pub fn without_doing_claim(state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let proposal = without_doing(state, input);
    (!matches!(proposal, Proposal::NoMatch)).then_some(proposal)
}

pub fn conjecture_base(state: &ChainState) -> Stem {
    state.baked_tensed_stem()
}

pub fn nante_tail_kind(rest: &[Token]) -> Option<FrameEnding> {
    let [nante, tail @ ..] = rest else { return None };
    if !nante.is_nante_particle() {
        return None;
    }
    match tail {
        [] => Some(FrameEnding::NANTE),
        [t] if t.is_final_particle_of(SemClass::FinalNaYoNeLemma) => {
            Some(FrameEnding::NANTE)
        }
        [t] if t.is_surface(pos::ADVERBIAL_PARTICLE, "って") => Some(ir::NANTE_TTE),
        _ => None,
    }
}

pub fn kamo_is_embedded_question(input: &ChainInput<'_>) -> bool {
    !input.ctx.next.is_final()
        && !input.ctx.next.is_comma()
        && matches!(input.ctx.next.kind(), Some(BunsetsuKind::Predicate | BunsetsuKind::Nominal))
}

fn desired_wishing(ctx: SiteCtx<'_, '_>, after_adjective: bool) -> bool {
    after_adjective && ctx.input.content.last().is_some_and(|token| token.is_lemma_untagged(pos::ADJECTIVE, "欲しい"))
}

fn passive_follows(ctx: SiteCtx<'_, '_>) -> bool {
    ctx.token_after(1).is_some_and(|token| {
        token.is_lemma_untagged(pos::AUX_VERB, "れる") || token.is_lemma_untagged(pos::AUX_VERB, "られる")
    })
}

pub(super) fn garu_acting(ctx: SiteCtx<'_, '_>, after_adjective: bool, adjective_potential: bool) -> Proposal {
    let state = ctx.state;
    let join_text = if desired_wishing(ctx, after_adjective) { " 하" } else { "하" };
    let acting = Stem::layered_regular(&state.stem, Layer::phrase(Join::A, join_text, PredKind::Action));
    let (stem, span, label) = if adjective_potential {
        (potential_stem(&acting), GARU_SPAN, "GaruPotential")
    } else if after_adjective && passive_follows(ctx) {
        let speaker_wishes = ctx.token_after(2).is_some_and(|token| token.is_lemma_untagged(pos::AUX_VERB, "たい"));
        let agent_acts = ctx.input.ctx.scope.agent_active_node.is_some() && !speaker_wishes;
        let received = match GARU_PASSIVE_RECEIVING.get(&state.stem.text) {
            Some(receiving) => Stem::regular(receiving, PredKind::Action),
            None if agent_acts => {
                let edits = vec![Edit::Stem(acting), Edit::AgentActive];
                return Proposal::apply(state, ctx.input, GARU_PASSIVE_SPAN, edits, "GaruPassiveActive");
            }
            None => Stem::layered_regular(&state.stem, Layer::phrase(Join::Go, "게 여겨지", PredKind::Action)),
        };
        (received, GARU_PASSIVE_SPAN, "GaruPassive")
    } else {
        (acting, GARU_SPAN, "Garu")
    };
    Proposal::apply(state, ctx.input, span, vec![Edit::Stem(stem)], label)
}
