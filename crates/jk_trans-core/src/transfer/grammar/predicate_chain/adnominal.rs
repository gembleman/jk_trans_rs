use jk_trans_text::kanji_char::is_unified_kanji;
use jk_trans_rules_ir::chain_ir::{StageFn, fixed as chain};
use super::*;

macro_rules! tail_stage {
    (
        $(#[$meta:meta])*
        $vis:vis fn $name:ident($input:ident, $state:ident, $rest:ident) $body:block
    ) => {
        $(#[$meta])*
        $vis fn $name($input: &ChainInput<'_>, $state: &ChainState, $rest: &[Token]) -> TailStep
        $body
    };
}

pub(crate) use tail_stage;

pub mod bakari_kara;
pub mod dake_etc;
pub mod dake_quote;
pub mod degree_condition;
pub mod purpose_quote;
pub mod tte_misc;
pub mod until;

use bakari_kara::adnominal_tail_bakari_kara;
use dake_etc::adnominal_tail_dake_etc;
use dake_quote::adnominal_tail_dake_quote;
use degree_condition::adnominal_tail_degree_condition;
use purpose_quote::adnominal_tail_purpose_quote;
use tte_misc::adnominal_tail_tte_misc;
use until::adnominal_tail_until;

pub struct AdnominalTail {
    pub consumed: usize,
    pub ending: FrameEnding,
    pub polite: bool,
}

pub enum TailStep {
    Pass,
    Claim(AdnominalTail),
    Reject,
}

impl TailStep {
    pub fn claim(consumed: usize, ending: FrameEnding) -> Self {
        Self::claim_polite(consumed, ending, false)
    }

    pub fn claim_polite(consumed: usize, ending: FrameEnding, polite: bool) -> Self {
        Self::Claim(AdnominalTail { consumed, ending, polite })
    }
}

pub type Stage = fn(&ChainInput<'_>, &ChainState, &[Token]) -> TailStep;

pub fn adnominal_stage_fn(function: StageFn) -> Option<Stage> {
    Some(match function {
        StageFn::AdnominalRenyouGenitive => renyou_genitive,
        StageFn::AdnominalTeDemo => te_demo,
        StageFn::AdnominalAfterDoingQuoteDa => after_doing_quote_da,
        StageFn::AdnominalAfterDoingQuote => after_doing_quote,
        StageFn::AdnominalTeNoNoun => te_no_noun,
        StageFn::AdnominalKaraKoso => kara_koso,
        StageFn::AdnominalUntil => adnominal_tail_until,
        StageFn::AdnominalDegreeCondition => adnominal_tail_degree_condition,
        StageFn::AdnominalPurposeQuote => adnominal_tail_purpose_quote,
        StageFn::AdnominalTteMisc => adnominal_tail_tte_misc,
        StageFn::AdnominalNadoQuote => adnominal_tail_nado_quote,
        StageFn::AdnominalToNo => adnominal_tail_to_no,
        StageFn::AdnominalDakeBenefit => super::dake_tail::adnominal_tail_dake_benefit,
        StageFn::AdnominalDakeQuote => adnominal_tail_dake_quote,
        StageFn::AdnominalBakariKara => adnominal_tail_bakari_kara,
        StageFn::AdnominalCopulaHead => super::dake_tail::adnominal_tail_copula_head,
        StageFn::AdnominalDakeEtc => adnominal_tail_dake_etc,
        StageFn::AdnominalDakeTail => super::dake_tail::adnominal_tail_dake_tail,
        StageFn::AdnominalParticleRun => adnominal_tail_particle_run,
        _ => return None,
    })
}

pub fn adnominal_stage_proposal(function: StageFn, state: &ChainState, input: &ChainInput<'_>) -> Option<Proposal> {
    let stage = adnominal_stage_fn(function)?;
    match stage(input, state, &input.tokens[state.cursor..]) {
        TailStep::Pass => None,
        TailStep::Reject => Some(Proposal::NoMatch),
        TailStep::Claim(tail) => Some(adnominal_tail_proposal(state, input, tail)),
    }
}

fn adnominal_tail_proposal(state: &ChainState, input: &ChainInput<'_>, tail: AdnominalTail) -> Proposal {
    let AdnominalTail { consumed, ending, polite: extra_polite } = tail;
    if state.cursor + consumed != input.tokens.len() {
        return Proposal::fail();
    }
    let ending = keep_plain_before_zo(ending, &input.tokens[state.cursor..state.cursor + consumed]);
    let inflection = state.inflection(ending, "chain.adnominal_tail").with_polite(state.polite || extra_polite);
    let inflection = if ending == ir::like_to_point(false) || ending == ir::like_to_point(true) {
        inflection.with_polarity(Polarity::Affirmative)
    } else {
        inflection
    };
    Proposal::Done(
        state.stem.clone(),
        inflection,
        vec![Note::new(state.cursor, state.cursor + consumed, "AdnominalTail")],
    )
}

fn adnominal_tail_from(input: &ChainInput<'_>, state: &ChainState) -> Option<AdnominalTail> {
    let rest = &input.tokens[state.cursor..];
    let group = crate::transfer::chain_ir_static::RULE_GROUPS.iter().find(|group| group.id == "adnominal_tail")?;
    let chain::Rest::Stages(stages) = group.body.rest else {
        return None;
    };
    for stage in stages {
        let chain::Outcome::Try(function) = stage.result else {
            continue;
        };
        let Some(run) = adnominal_stage_fn(function) else {
            continue;
        };
        if !super::interp::stage_admits(stage, state, input) {
            continue;
        }
        match run(input, state, rest) {
            TailStep::Pass => {}
            TailStep::Claim(tail) => return Some(tail),
            TailStep::Reject => return None,
        }
    }
    None
}

fn run_stages(
    stages: &[(&str, Stage)],
    input: &ChainInput<'_>,
    state: &ChainState,
    rest: &[Token],
) -> TailStep {
    for (_, stage) in stages {
        let step = stage(input, state, rest);
        if !matches!(step, TailStep::Pass) {
            return step;
        }
    }
    TailStep::Pass
}

fn after_bakari(rest: &[Token]) -> Option<&[Token]> {
    let [bakari, after @ ..] = rest else { return None };
    bakari.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり").then_some(after)
}

fn after_past_bakari<'a>(state: &ChainState, rest: &'a [Token]) -> Option<&'a [Token]> {
    after_bakari(rest).filter(|_| state.tense.source() == Tense::Past)
}

tail_stage!(fn renyou_genitive(input, _state, _rest) {
    if input.content.last().is_some_and(|head| {
        head.surface.chars().any(is_unified_kanji)
            || (head.surface.chars().count() >= 3
                && head.surface.chars().all(|c| ('\u{3041}'..='\u{3096}').contains(&c))
                && !(head.conjugation_type.is(ctype::GODAN_WA_A) && head.surface.ends_with('ひ')))
    }) {
        return TailStep::claim(1, ir::RENYOU_GENITIVE);
    }
    TailStep::Pass
});

tail_stage!(fn te_demo(_input, _state, rest) {
    TailStep::claim(rest.len(), FrameEnding::TE_DEMO)
});

tail_stage!(fn after_doing_quote_da(_input, _state, _rest) {
    TailStep::claim(4, ir::AFTER_DOING_QUOTE)
});

tail_stage!(fn after_doing_quote(_input, _state, _rest) {
    TailStep::claim(3, ir::AFTER_DOING_QUOTE)
});

tail_stage!(fn te_no_noun(_input, _state, _rest) {
    TailStep::claim(2, FrameEnding::TE_NO_NOUN)
});

tail_stage!(fn kara_koso(input, state, rest) {
    debug_assert!(matches!(rest, [_, _, _, ..]));
    let mut filtered = input.tokens.to_vec();
    filtered.remove(state.cursor + 1);
    let mut inner: ChainInput<'_> = input.clone();
    inner.tokens = &filtered;
    let Some(AdnominalTail { consumed, ending, polite }) = adnominal_tail_from(&inner, state)
    else {
        return TailStep::Reject;
    };
    TailStep::claim_polite(consumed + 1, ending.without_reason_close(), polite)
});

tail_stage!(fn adnominal_tail_particle_run(input, state, rest) {
    let [core, tail @ ..] = rest else { return TailStep::Pass };
    let all = rest.len();
    if core.is_lemma(pos::ADVERBIAL_PARTICLE, "まで") {
        if state.tense.source() == Tense::Past {
            let (copula, finals) = match tail {
                [da, more @ ..]
                    if da.is(pos::AUX_VERB)
                        && da.has_bare_copula_spelling() =>
                {
                    (Some(da), more)
                }
                other => (None, other),
            };
            let is_unsupported_tail =
                finals.is_empty() && copula.is_none() || !finals.is_empty() && !trailing_final_particles_only(finals);
            if is_unsupported_tail {
                return TailStep::Pass;
            }
            let polite = copula.is_some_and(|da| da.has_desu_lemma());
            return TailStep::claim_polite(all, ir::only_mood(FrameEnding::DECLARATIVE), polite);
        }
        let Some(run) = case_particle_run(tail) else { return TailStep::Pass };
        if run == [ir::Particle::Dative] && input.content.last().is_some_and(|head| head.is(pos::ADJECTIVE)) {
            return TailStep::claim(all, ir::ONLY_AS_MUCH);
        }
        let foci = match run.as_slice() {
            [ir::Particle::Dative, rest_run @ ..] => rest_run,
            other => other,
        };
        if foci.iter().any(|p| !matches!(p, ir::Particle::Subject | ir::Particle::Object | ir::Particle::Topic | ir::Particle::Also)) {
            return TailStep::Pass;
        }
        return TailStep::claim(all, ir::until_time_run(foci));
    }
    let plain_before = input
        .cform_before_or_head(state.cursor)
        .is_some_and(|form| form.function.ends_clause());
    if core.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") && plain_before {
        let Some(run) = case_particle_run(tail) else { return TailStep::Pass };
        let ok = matches!(run.as_slice(), [ir::Particle::Object] | [ir::Particle::Also]);
        return if ok {
            TailStep::claim(all, ir::only_clause_run(&run))
        } else {
            TailStep::Pass
        };
    }
    if core.is_lemma(pos::ADVERBIAL_PARTICLE, "ばかり") && state.tense.source() != Tense::Past && plain_before {
        let Some(run) = case_particle_run(tail) else { return TailStep::Pass };
        let ok = match run.as_slice() {
            [ir::Particle::Genitive] => input.ctx.next.head_is_nominal,
            [ir::Particle::Subject | ir::Particle::Object | ir::Particle::Topic | ir::Particle::Also] => true,
            _ => false,
        };
        return if ok {
            TailStep::claim(all, ir::bakari_only_run(&run))
        } else {
            TailStep::Pass
        };
    }
    if core.is_lemma(pos::ADVERBIAL_PARTICLE, "しか")
        && tail.is_empty()
        && state.tense.source() != Tense::Past
        && state.polarity == Polarity::Affirmative
        && !(input.ctx.next.kind() == Some(BunsetsuKind::Predicate) && input.ctx.next.follow.function_has_negation())
    {
        return TailStep::claim(1, ir::SHIKA_BARE);
    }
    TailStep::Pass
});

fn about_end_of_conn(conn: FrameEnding) -> Option<FrameEnding> {
    if ir::is_relation(conn, Rel::Background) {
        Some(ir::ABOUT_CONCESSIVE)
    } else if ir::is_relation(conn, Rel::Reason) {
        Some(ir::ABOUT_REASON)
    } else if ir::is_relation(conn, Rel::And) {
        Some(ir::ABOUT_AND)
    } else {
        None
    }
}

tail_stage!(fn adnominal_tail_hodo(input, _state, rest) {
    let [hodo, tail @ ..] = rest else { return TailStep::Pass };
    let kurai = hodo.is_lemma(pos::ADVERBIAL_PARTICLE, "くらい");
    if !(kurai || hodo.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")) || tail.is_empty() {
        return TailStep::Pass;
    }
    if input.ctx.prev.previous_is_same_verb_with_ba() && !kurai {
        return TailStep::Pass;
    }
    let all = rest.len();
    let is_cop = |t: &Token| t.is_da_or_desu_aux();
    let ha = |t: &Token| t.is_lemma(pos::BINDING_PARTICLE, "は");
    let polite_of = |t: &Token| t.has_desu_lemma();
    let strip_nominalizer = |t: &[Token]| -> (bool, Vec<Token>) {
        if let [no, more @ ..] = t
            && no.is(pos::NOMINALIZING_PARTICLE)
            && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
        {
            if let [cop, after @ ..] = more
                && cop.is(pos::AUX_VERB)
                && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuSurface)
            {
                return (cop.has_desu_lemma(), after.to_vec());
            }
            return (false, more.to_vec());
        }
        (false, t.to_vec())
    };
    let about = |ending: FrameEnding, polite: bool| TailStep::claim_polite(all, ending, polite);

    if let [cop, more @ ..] = tail
        && is_cop(cop)
        && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuSurface)
    {
        if kurai && finals_or_empty(more) {
            return TailStep::Pass;
        }
        if finals_or_empty(more) {
            return about(ir::ABOUT_HODO_FINAL, polite_of(cop));
        }
        if let Some((conn, head_len)) = conj_tail_head(more)
            && finals_or_empty(&more[head_len..])
        {
            let end = about_end_of_conn(conn);
            if let Some(end) = end {
                return about(end, polite_of(cop));
            }
        }
    }
    if let [cop, ta, more @ ..] = tail
        && is_cop(cop)
        && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuStemSurface)
        && ta.is_ta_aux()
    {
        let (nom_polite, after) = strip_nominalizer(more);
        if finals_or_empty(&after) {
            return about(ir::ABOUT_FINAL_PAST, polite_of(cop) || nom_polite);
        }
    }
    if let [na, no, more @ ..] = tail
        && na.is_da_aux()
        && na.surface.as_ref() == "な"
        && no.is(pos::PARTICLE)
        && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface)
    {
        let (polite, after) = match more {
            [cop, after @ ..] if is_cop(cop) && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuSurface) => {
                (polite_of(cop), after)
            }
            other => (false, other),
        };
        if finals_or_empty(after) {
            return about(ir::ABOUT_HODO_FINAL, polite);
        }
        if kurai
            && let Some((conn, head_len)) = conj_tail_head(after)
            && finals_or_empty(&after[head_len..])
        {
            let end = about_end_of_conn(conn);
            if let Some(end) = end {
                return about(end, polite);
            }
        }
    }
    if kurai {
        let is_ja = |t: &Token| t.is_ja_copula_or_case();
        match tail {
            [ja] if is_ja(ja) => {
                return about(ir::ABOUT_TO_TOPIC, false);
            }
            [de, wa] if de.is_de_copula_or_case() && ha(wa) && !input.ctx.next.is_final() => {
                return about(ir::ABOUT_TO_TOPIC, false);
            }
            [de, mo, more @ ..]
                if de.is_de_copula_or_case() && mo.is_surface(pos::BINDING_PARTICLE, "も") && finals_or_empty(more) && !more.is_empty() =>
            {
                return about(ir::ABOUT_EVEN_IF, false);
            }
            [de, mo] if de.is_de_copula_or_case() && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
                return about(ir::ABOUT_EVEN_IF, false);
            }
            _ => {}
        }
    }
    if let [de, wa] = tail
        && !kurai
        && de.is_de_copula_or_case()
        && ha(wa)
        && (input.ctx.next.is_final() || input.ctx.next.punct.ellipsis_only_next)
    {
        return TailStep::claim(all, ir::HODO_TOPIC);
    }
    TailStep::Pass
});

tail_stage!(fn adnominal_tail_tame_purpose(input, state, rest) {
    let [tame, tail @ ..] = rest else { return TailStep::Pass };
    if !tame.is_tame_noun()
        || tail.is_empty()
        || super::tame::tame_reading(state, input, tail) != super::tame::TameReading::Purpose
    {
        return TailStep::Pass;
    }
    let is_cop = |t: &Token| t.is_da_or_desu_aux();
    let polite_of = |t: &Token| t.has_desu_lemma();
    let consumed = |len: usize, kind: FrameEnding, polite: bool| {
        TailStep::claim_polite(1 + len, kind, polite)
    };
    match tail {
        [nara] if nara.is_da_aux() && nara.surface.as_ref() == "なら" => {
            consumed(1, ir::PURPOSE_IF, false)
        }
        [ka] if ka.is_surface(pos::ADVERBIAL_PARTICLE, "か") && input.closes_or_comma() => {
            consumed(1, ir::PURPOSE_WHETHER, false)
        }
        [cop, ta, more @ ..]
            if is_cop(cop)
                && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuStemSurface)
                && ta.is_ta_aux()
                && !ta.form.is_plain(JaForm::Conditional)
                && finals_or_empty(more) =>
        {
            consumed(2 + more.len(), ir::PURPOSE_FINAL_PAST, polite_of(cop))
        }
        [na, no, more @ ..]
            if na.is_da_aux()
                && na.surface.as_ref() == "な"
                && no.is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface) =>
        {
            let (polite, after) = match more {
                [cop, after @ ..]
                    if is_cop(cop) && semantic_class::has_sym(cop.surface.sym(), SemClass::DaDesuSurface) => {
                    (polite_of(cop), after)
                }
                other => (false, other),
            };
            if finals_or_empty(after) {
                consumed(2 + more.len(), ir::PURPOSE_FINAL, polite)
            } else {
                TailStep::Pass
            }
        }
        _ => TailStep::Pass,
    }
});

tail_stage!(fn adnominal_tail_to_no(input, state, rest) {
    debug_assert!(matches!(rest, [_, _]));
    let qmood = state.nucleus_quote_mood(input, false).unwrap_or(QuoteMood::Declarative);
    TailStep::claim(2, ir::quote_tte_suffix(qmood, ""))
});

tail_stage!(fn adnominal_tail_nado_quote(input, state, rest) {
    let [_, _, tail @ ..] = rest else {
        return TailStep::Pass;
    };
    let prev_form = input.cform_before_or_head(state.cursor);
    let qmood = quote_mood_from_conjugation(prev_form).unwrap_or(QuoteMood::Declarative);
    let quote = |count: usize, ending: FrameEnding| TailStep::claim(count, ending);
    match tail {
        [] => {
            let next = &input.ctx.next;
            if next.quote.nante_quote() || next.quote.licenses_tte_quote() {
                quote(2, ir::quote_tte_go(qmood, ""))
            } else if qmood == QuoteMood::Declarative && next.is_final() {
                quote(2, FrameEnding::NANTE)
            } else {
                quote(2, ir::quote_tte_suffix(qmood, " 둥"))
            }
        }
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は")
            && qmood == QuoteMood::Propositive
            && !(input.ctx.next.quote.nante_quote() || input.ctx.next.quote.licenses_tte_quote()) =>
        {
            quote(3, ir::quote_tte_suffix(qmood, " 건"))
        }
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => quote(3, ir::quote_tte_go(qmood, "는")),
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => quote(3, ir::quote_tte_go(qmood, "도")),
        [iu] if iu.is(pos::VERB) && iu.lemma.as_ref() == "言う" && iu.form.is(JaForm::Adnominal) => {
            quote(3, ir::quote_tte_suffix(qmood, ""))
        }
        _ => TailStep::Pass,
    }
});
