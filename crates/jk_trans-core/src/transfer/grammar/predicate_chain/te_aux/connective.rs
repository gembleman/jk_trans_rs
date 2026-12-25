use super::super::head_nominal::particle_of;
use super::super::tame::{TameReading, tame_reading};
use super::*;
use crate::token::{CopulaForm, PosClass};
use crate::transfer::table_eval::columns::TokensIn;
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{AFTER_KARA_REF, AfterKaraRow, AfterKaraRowIn};
use jk_trans_rules_ir::table_ref::col;

expect_column!(AfterKaraRow::WINDOW: col::PrefixTokens);

type Found = (FrameEnding, usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnectiveTense {
    Reading,
    Source,
}

impl ConnectiveTense {
    pub fn of_condition_particle(particle: &Token) -> Self {
        if semantic_class::has_sym(particle.surface.sym(), SemClass::ToConditionSurface) {
            ConnectiveTense::Source
        } else {
            ConnectiveTense::Reading
        }
    }
}

#[derive(Clone, Copy)]
pub struct Connective {
    pub ending: FrameEnding,
    pub consumed: usize,
    pub tense: ConnectiveTense,
}

enum ConnectiveStep {
    Pass,
    Match(FrameEnding, usize),
    MatchTense(FrameEnding, usize, ConnectiveTense),
    Reject,
}

impl From<Option<Found>> for ConnectiveStep {
    fn from(found: Option<Found>) -> Self {
        match found {
            Some((ending, consumed)) => ConnectiveStep::Match(ending, consumed),
            None => ConnectiveStep::Pass,
        }
    }
}

struct ConnProbe<'a> {
    input: &'a ChainInput<'a>,
    state: &'a ChainState,
    tokens: &'a [Token],
    cursor: usize,
    first: &'a Token,
}

type ConnectiveStage = fn(&ConnProbe) -> ConnectiveStep;
type TeSeriesStage = fn(&ConnProbe) -> Option<Found>;

const CONNECTIVE_STAGES: &[ConnectiveStage] = &[
    ni_ha_purpose,
    tame,
    te_series,
    cha_conjunctive,
    cha_auxiliary,
    tatte,
    do_realis,
    adjective_volitional_concessive,
    tomo,
    tsutsu,
    ni_mo_despite,
    ni_mo_intention,
    terminal_ni_contrast,
    conjunctive_to_quotation,
    ba_to_condition,
    ta_conditional,
    da_conditional,
    to_ka_de,
    kara_de,
    kara_tte,
    conj_tail,
    nominalizer_no,
    nari,
    dokoro,
    nagara,
    tari,
];

const TE_SERIES_STAGES: &[TeSeriesStage] = &[
    te_kara,
    te_mo,
    te_koso,
    te_hajimete,
    te_sae,
    te_made,
    te_wa,
    te_progressive_na,
];

impl<'a> ConnProbe<'a> {
    fn token_after(&self, offset: usize) -> Option<&'a Token> {
        self.tokens.get(self.cursor + offset)
    }

    fn rest(&self) -> &'a [Token] {
        &self.tokens[self.cursor..]
    }

    fn previous_token(&self) -> Option<&'a Token> {
        last_token_before(self.input, self.cursor)
    }
}

pub fn connective_from(input: &ChainInput<'_>, state: &ChainState) -> Option<Connective> {
    let tokens = input.tokens;
    let cursor = state.cursor;
    let first = tokens.get(cursor)?;
    let probe = ConnProbe { input, state, tokens, cursor, first };
    for stage in CONNECTIVE_STAGES {
        match stage(&probe) {
            ConnectiveStep::Pass => {}
            ConnectiveStep::Match(ending, consumed) => {
                return Some(Connective { ending, consumed, tense: ConnectiveTense::Reading });
            }
            ConnectiveStep::MatchTense(ending, consumed, tense) => {
                return Some(Connective { ending, consumed, tense });
            }
            ConnectiveStep::Reject => return None,
        }
    }
    None
}

fn ni_ha_purpose(probe: &ConnProbe) -> ConnectiveStep {
    if probe.state.stem.kind == PredKind::Action
        && let [ni, ha] = probe.rest()
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && ha.is_lemma(pos::BINDING_PARTICLE, "は")
        && !probe.input.next_first().is_some_and(|token| token.lemma.as_ref() == "至る")
    {
        let ending = if judged_against_purpose(probe) { ir::PURPOSE_STANDARD } else { ir::PURPOSE_CONDITION };
        return ConnectiveStep::Match(ending, 2);
    }
    ConnectiveStep::Pass
}

fn judged_against_purpose(probe: &ConnProbe) -> bool {
    let Some((env, index)) = probe.input.ctx.next.lazy.env_and_index() else {
        return false;
    };
    env.segments[index + 1..]
        .iter()
        .find_map(|segment| {
            if segment.content(env.tokens).iter().any(|token| token.is_lemma(pos::ADVERB, "もっと")) {
                return Some(false);
            }
            let judgment = segment
                .content(env.tokens)
                .last()
                .filter(|last| semantic_class::has_base(&last.lemma, SemClass::PurposeEvaluated));
            match judgment {
                Some(last) => Some(!last.is(pos::ADJECTIVE) || last.form.function.ends_clause() || !segment.function.is_empty()),
                None if segment.kind == BunsetsuKind::Adverbial
                    || is_adnominal_word(segment, env.tokens)
                    || is_subject_or_topic(segment, env.tokens) =>
                {
                    None
                }
                None => Some(false),
            }
        })
        .unwrap_or(false)
}

fn is_adnominal_word(segment: &Bunsetsu, tokens: &[Token]) -> bool {
    matches!(segment.content(tokens), [only] if only.is(pos::ADNOMINAL))
        || matches!(segment.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
}

fn is_subject_or_topic(segment: &Bunsetsu, tokens: &[Token]) -> bool {
    segment.kind == BunsetsuKind::Nominal
        && matches!(segment.function(tokens), [josa] if matches!(josa.surface.as_ref(), "は" | "が" | "も"))
}

fn is_lemma_of(token: &Token, class: PosClass, set: SemClass) -> bool {
    token.is(class) && semantic_class::has_sense_free(&token.lemma, set)
}

fn tame_ending(probe: &ConnProbe) -> FrameEnding {
    match tame_reading(probe.state, probe.input, &probe.tokens[probe.cursor + 1..]) {
        TameReading::Purpose => ir::PURPOSE,
        TameReading::Cause => ir::CAUSE,
    }
}

fn tame(probe: &ConnProbe) -> ConnectiveStep {
    if !probe.first.is_tame_noun() {
        return ConnectiveStep::Pass;
    }
    let has_ni = probe
        .token_after(1)
        .is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "に"));
    let consumed = if has_ni { 2 } else { 1 };
    if probe.cursor + consumed == probe.tokens.len() {
        return ConnectiveStep::Match(tame_ending(probe), consumed);
    }
    ConnectiveStep::Reject
}

fn te_series(probe: &ConnProbe) -> ConnectiveStep {
    if !probe.first.is_te_de() {
        return ConnectiveStep::Pass;
    }
    let found = TE_SERIES_STAGES
        .iter()
        .find_map(|stage| stage(probe))
        .unwrap_or((ir::relation(Rel::And), 1));
    ConnectiveStep::Match(found.0, found.1)
}

fn te_kara(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_surface(pos::PARTICLE, "から")) {
        let after_kara = &probe.tokens[probe.cursor + 2..];
        return Some(match after_kara_focus(after_kara) {
            Some((particle, window)) => (ir::relation_focus(Rel::After, particle), 2 + window),
            None => (ir::relation(Rel::After), 2),
        });
    }
    None
}

fn after_kara_focus(rest: &[Token]) -> Option<(ir::Particle, usize)> {
    let input = AfterKaraRowIn { window: TokensIn::of(rest) };
    let ShapeLookup::Selected(Chosen { row, consumed }) =
        table_eval::select(AFTER_KARA_REF, &input)
    else {
        return None;
    };
    Some((particle_of(row.out()), consumed))
}

fn te_mo(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も")) {
        return Some((ir::relation(Rel::Even), 2));
    }
    None
}

fn te_koso(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "こそ")) {
        if probe.token_after(2).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "の")) {
            return Some((ir::TE_KOSO_NO, 3));
        }
        return Some((ir::TE_KOSO, 2));
    }
    None
}

fn te_hajimete(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "はじめて")) {
        return Some((ir::relation_focus(Rel::After, Particle::Koso), 2));
    }
    None
}

fn te_sae(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_lemma(pos::ADVERBIAL_PARTICLE, "さえ"))
        && probe
            .input
            .next_first()
            .is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), SemClass::PcTeSae))
    {
        if probe.token_after(2).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も")) {
            return Some((ir::TE_SAE_MO, 3));
        }
        return Some((ir::TE_SAE, 2));
    }
    None
}

fn te_made(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "まで")) {
        return Some((ir::TE_MADE, 2));
    }
    None
}

fn te_wa(probe: &ConnProbe) -> Option<Found> {
    if probe.token_after(1).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は")) {
        if probe.cursor + 2 == probe.tokens.len()
            && probe.input.next_first().is_some_and(|t| t.lemma.as_ref() == "如何")
        {
            return Some((ir::TE_WA_IKAGA, 2));
        }
        return Some((ir::relation_focus(Rel::Sequence, Particle::Topic), 2));
    }
    None
}

fn te_progressive_na(probe: &ConnProbe) -> Option<Found> {
    if probe.state.last == ChainTag::Progressive
        && probe.input.ctx.next.is_final()
        && probe.token_after(1).is_some_and(|t| t.is_lemma(pos::FINAL_PARTICLE, "な"))
        && probe.cursor + 2 == probe.tokens.len()
    {
        return Some((ir::relation(Rel::Sequence), 2));
    }
    None
}

fn cha_conjunctive(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_te_wa_fused() {
        return ConnectiveStep::Match(ir::relation(Rel::Condition), 1);
    }
    ConnectiveStep::Pass
}

fn cha_auxiliary(probe: &ConnProbe) -> ConnectiveStep {
    let first = probe.first;
    if first.is_lemma(pos::AUX_VERB, "じゃ")
        && semantic_class::has_sym(first.surface.sym(), SemClass::ChaAuxiliarySurface)
        && probe
            .previous_token()
            .is_some_and(|prev| prev.form.is(JaForm::Continuative))
    {
        return ConnectiveStep::Match(ir::relation(Rel::Condition), 1);
    }
    ConnectiveStep::Pass
}

fn tatte(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "たって") {
        return ConnectiveStep::Match(ir::relation(Rel::Even), 1);
    }
    ConnectiveStep::Pass
}

fn do_realis(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "ど")
        && matches!(probe.state.nucleus_form(probe.input), JaForm::Conditional | JaForm::Realis)
    {
        let has_mo = probe
            .token_after(1)
            .is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も"));
        return ConnectiveStep::Match(ir::relation(Rel::Even), 1 + usize::from(has_mo));
    }
    ConnectiveStep::Pass
}

fn adjective_volitional_concessive(probe: &ConnProbe) -> ConnectiveStep {
    let concessive_particle = probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "と")
        || probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "が");
    let adjective_volitional = probe
        .previous_token()
        .is_some_and(|previous| previous.is(pos::ADJECTIVE) && previous.form.is(JaForm::Volitional));
    if concessive_particle && adjective_volitional {
        return ConnectiveStep::Match(ir::relation(Rel::Even), 1);
    }
    ConnectiveStep::Pass
}

fn tomo_after_ku(probe: &ConnProbe) -> bool {
    if probe.cursor == 0 {
        probe.input.content.last().is_some_and(|token| {
            token.is(pos::ADJECTIVE) && token.form.is_plain(JaForm::Continuative)
        })
    } else {
        let previous = &probe.tokens[probe.cursor - 1];
        (previous.is_lemma(pos::AUX_VERB, "ず") && previous.surface.as_ref() != "ん")
            || (previous.is_lemma(pos::AUX_VERB, "ない")
                && previous.form.is_plain(JaForm::Continuative))
    }
}

fn go_malgo_connective(probe: &ConnProbe, previous: &Token) -> Option<Found> {
    let input = probe.input;
    let end_form = previous.form.is(JaForm::Terminal) || previous.form.is(JaForm::Adnominal);
    let verbal = previous.is(pos::VERB)
        || previous.is(pos::ADJECTIVE)
        || is_lemma_of(previous, pos::AUX_VERB, SemClass::GoMalgoVerbalAux);
    let polite = is_lemma_of(previous, pos::AUX_VERB, SemClass::GoMalgoPoliteAux)
        || previous.is_zu_n();
    let next = &input.ctx.next;
    let go_malgo_ok = if polite {
        input.closes_or_comma()
    } else {
        (next.kind().is_some() && next.is_terminal_punct() && !next.punct.ellipsis_only_next)
            || (next.kind().is_none() && !previous.is_ta_aux())
    };
    (end_form && verbal && go_malgo_ok).then_some((ir::GO_MALGO, 1))
}

fn tomo(probe: &ConnProbe) -> ConnectiveStep {
    if !probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "とも") {
        return ConnectiveStep::Pass;
    }
    if tomo_after_ku(probe) {
        return ConnectiveStep::Match(ir::relation(Rel::Even), 1);
    }
    if let Some(previous) = probe.previous_token() {
        if previous.form.is(JaForm::Volitional) {
            return ConnectiveStep::Match(ir::EVEN_VOLITIONAL, 1);
        }
        if let Some((ending, consumed)) = go_malgo_connective(probe, previous) {
            return ConnectiveStep::Match(ending, consumed);
        }
    }
    ConnectiveStep::Reject
}

fn tsutsu(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_lemma(pos::CONJUNCTIVE_PARTICLE, "つつ") {
        if probe.token_after(1).is_some_and(|mo| mo.is_surface(pos::BINDING_PARTICLE, "も")) {
            return ConnectiveStep::Match(ir::relation_focus(Rel::While, Particle::Also), 2);
        }
        return ConnectiveStep::Match(ir::relation(Rel::While), 1);
    }
    ConnectiveStep::Pass
}

fn ni_mo_despite(probe: &ConnProbe) -> ConnectiveStep {
    if let [ni, mo] = probe.rest()
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && let Some(next) = probe.input.next_first()
        && next.has_kakawaru_lemma()
    {
        return ConnectiveStep::Match(ir::DESPITE_NOUN, 2);
    }
    ConnectiveStep::Pass
}

fn ni_mo_intention(probe: &ConnProbe) -> ConnectiveStep {
    if let [ni, mo] = probe.rest()
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
        && probe
            .input
            .cform_before_or_head(probe.cursor)
            .is_some_and(|form| form.is(JaForm::Volitional))
    {
        return ConnectiveStep::Match(ir::INTENTION_ALSO, 2);
    }
    ConnectiveStep::Pass
}

fn terminal_ni_contrast(probe: &ConnProbe) -> ConnectiveStep {
    let predicate_head = probe.input.content.iter().chain(&probe.tokens[..probe.cursor]);
    let trailing: Vec<&Token> = predicate_head.collect();
    let judgment_adverbial = trailing.iter().rev().take(2).any(|token| {
        crate::semantic_class::has_sym(token.lemma.sym(), crate::semantic_class::SemClass::NiJudgmentAdverbial)
    });
    let after_terminal = probe.previous_token().is_some_and(|previous| {
        (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
            && (previous.form.is(JaForm::Terminal) || previous.form.is(JaForm::Adnominal))
    });
    if probe.first.is_surface(pos::CASE_PARTICLE, "に")
        && probe.cursor + 1 == probe.tokens.len()
        && (probe.input.ctx.next.kind().is_none() || probe.input.ctx.next.symbols_to_end())
        && after_terminal
        && !judgment_adverbial
    {
        return ConnectiveStep::Match(ir::relation(Rel::Background), 1);
    }
    ConnectiveStep::Pass
}

fn received_speech(probe: &ConnProbe) -> bool {
    probe.previous_token().is_some_and(|previous| previous.is_passive_aux())
        && probe.input.content.last().is_some_and(|verb| {
            semantic_class::has_text(verb.lemma.text(), SemClass::QuoteVerbCore)
        })
}

fn conjunctive_to_quotation(probe: &ConnProbe) -> ConnectiveStep {
    let (input, tokens, cursor) = (probe.input, probe.tokens, probe.cursor);
    if probe.first.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
        && cursor + 1 == tokens.len()
        && !received_speech(probe)
        && input.ctx.next.reports_clause_across_adjuncts(clause_host(input, cursor))
    {
        return ConnectiveStep::Match(ir::quotative(QuoteMood::Declarative), 1);
    }
    let after_masu = cursor > 0
        && tokens[cursor - 1].is_masu()
        && tokens[cursor - 1].form.is(JaForm::Terminal);
    let next_is_passive = input.next_function_first().is_some_and(|aux| aux.is_passive_aux());
    let factive = factive_conjunctive(probe);
    let reporting_verb = factive
        || input.next_first().is_some_and(|verb| {
            let lemma = verb.lemma.as_ref();
            semantic_class::has(lemma, SemClass::QuoteVerbReportTo)
                || (after_masu && semantic_class::has(lemma, SemClass::QuoteVerbMasuTo))
                || (next_is_passive && semantic_class::has(lemma, SemClass::QuoteVerbReportToPassive))
        });
    let quoted_by_predicate =
        input.ctx.next.kind() == Some(BunsetsuKind::Predicate) && reporting_verb;
    let quoted_past_subject =
        matches!(input.ctx.next.kind(), Some(BunsetsuKind::Nominal | BunsetsuKind::Symbol));
    if probe.first.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
        && cursor + 1 == tokens.len()
        && input.ctx.next.quote.licenses_tte_quote()
        && (quoted_by_predicate || quoted_past_subject)
    {
        let ending = if factive { ir::quote_factive() } else { ir::quotative(QuoteMood::Declarative) };
        return ConnectiveStep::Match(ending, 1);
    }
    ConnectiveStep::Pass
}

fn factive_conjunctive(probe: &ConnProbe) -> bool {
    let reading = probe.input.ctx.next.factive_to_reading(probe.previous_token());
    reading == Some(crate::transfer::grammar::FactiveToReading::Factive)
        && !negative_adnominal_before_noun(probe)
}

fn negative_adnominal_before_noun(probe: &ConnProbe) -> bool {
    let next = &probe.input.ctx.next;
    next.function_tokens.len() == 1
        && next
            .function_first_token
            .is_some_and(|aux| is_negative_aux(aux) && aux.form.is(JaForm::Adnominal))
        && next.next_next_kind == Some(BunsetsuKind::Nominal)
}

fn ba_to_condition(probe: &ConnProbe) -> ConnectiveStep {
    let first = probe.first;
    if first.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(first.surface.sym(), SemClass::BaToConditionSurface)
    {
        return ConnectiveStep::MatchTense(
            ir::relation(Rel::Condition),
            1,
            ConnectiveTense::of_condition_particle(first),
        );
    }
    ConnectiveStep::Pass
}

fn ta_conditional(probe: &ConnProbe) -> ConnectiveStep {
    let first = probe.first;
    if first.is_lemma(pos::AUX_VERB, "たら") && first.form.is_plain(JaForm::Conditional) {
        return ConnectiveStep::Match(ir::relation(Rel::Condition), 1);
    }
    ConnectiveStep::Pass
}

fn da_conditional(probe: &ConnProbe) -> ConnectiveStep {
    let first = probe.first;
    if first.is_da_aux() && first.form.is_plain(JaForm::Conditional) {
        if probe.token_after(1).is_some_and(|ba| ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")) {
            return ConnectiveStep::Match(ir::relation(Rel::CondDeclarative), 2);
        }
        return ConnectiveStep::Match(ir::relation(Rel::CondDeclarative), 1);
    }
    ConnectiveStep::Pass
}

fn to_ka_de(probe: &ConnProbe) -> ConnectiveStep {
    if let [to, ka, de] = probe.rest()
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && de.surface.as_ref() == "で"
    {
        return ConnectiveStep::Match(ir::CAUSAL_QUOTE, 3);
    }
    ConnectiveStep::Pass
}

fn kara_de(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && let [de] = &probe.tokens[probe.cursor + 1..]
        && de.surface.as_ref() == "で"
        && (de.is(pos::AUX_VERB) || de.is(pos::CASE_PARTICLE))
    {
        return ConnectiveStep::Match(ir::CAUSE, 2);
    }
    ConnectiveStep::Pass
}

fn kara_tte(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && probe
            .token_after(1)
            .is_some_and(|t| {
                t.is_surface(pos::ADVERBIAL_PARTICLE, "って")
                    || (is_tsuu_rentai(t)
                        && !probe.input.next_first().is_some_and(|n| {
                            semantic_class::has_sym(n.lemma.sym(), SemClass::PcKaraTte)
                        }))
            })
    {
        let quoted = probe.input.ctx.next.reason_quoted();
        return ConnectiveStep::Match(quoted.unwrap_or(ir::CAUSAL_QUOTE), 2);
    }
    ConnectiveStep::Pass
}

fn conj_tail(probe: &ConnProbe) -> ConnectiveStep {
    let (input, tokens, cursor) = (probe.input, probe.tokens, probe.cursor);
    let Some((head_conn, head_len)) = conj_tail_head(&tokens[cursor..]) else {
        return ConnectiveStep::Pass;
    };
    let misparsed_na = matches!(
        &tokens[cursor + head_len..],
        [na] if na.is_da_aux()
            && na.surface.as_ref() == "な"
            && na.form.is_plain(JaForm::Adnominal)
    );
    if (input.closes_or_comma() || misparsed_na)
        && (misparsed_na || trailing_final_particles_only(&tokens[cursor + head_len..]))
    {
        return ConnectiveStep::Match(head_conn, tokens.len() - cursor);
    }
    if ir::is_relation(head_conn, Rel::Background)
        && let [tte] = &tokens[cursor + head_len..]
        && tte.is_surface(pos::ADVERBIAL_PARTICLE, "って")
    {
        return ConnectiveStep::Match(ir::CONCESSIVE_QUOTE, head_len + 1);
    }
    let conn = if ir::is_relation(head_conn, Rel::Background) && !input.ctx.next.is_final() {
        ir::relation(Rel::Concessive)
    } else {
        head_conn
    };
    ConnectiveStep::Match(conn, head_len)
}

fn nominalizer_no(probe: &ConnProbe) -> ConnectiveStep {
    let (input, tokens, cursor, first) = (probe.input, probe.tokens, probe.cursor, probe.first);
    if !(first.is(pos::NOMINALIZING_PARTICLE)
        && semantic_class::has_sym(first.surface.sym(), SemClass::TailNominalizer))
    {
        return ConnectiveStep::Pass;
    }
    if probe
        .token_after(1)
        .is_some_and(|t| t.is_de_copula())
    {
        return ConnectiveStep::Match(ir::relation(Rel::Sequence), 2);
    }
    if first.surface.as_ref() == "の"
        && probe.token_after(1).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "に"))
    {
        let tail = &tokens[cursor + 2..];
        if let [mo] = tail
            && mo.is_surface(pos::BINDING_PARTICLE, "も")
        {
            let despite = input.next_first().is_some_and(|t| t.has_kakawaru_lemma());
            return ConnectiveStep::Match(if despite { ir::DESPITE_NOUN } else { ir::NOUN_IN_ALSO }, 3);
        }
        if input.closes_or_comma() && trailing_final_particles_only(tail) {
            return ConnectiveStep::Match(ir::relation(Rel::Background), tokens.len() - cursor);
        }
        return ConnectiveStep::Match(ir::relation(Rel::Background), 2);
    }
    ConnectiveStep::Reject
}

fn nari(probe: &ConnProbe) -> ConnectiveStep {
    let (input, first) = (probe.input, probe.first);
    if !(first.is(pos::ADVERBIAL_PARTICLE) && first.surface.as_ref() == "なり" && first.lemma.as_str().starts_with("なり")) {
        return ConnectiveStep::Pass;
    }
    let rest_ok = probe.tokens.len() == probe.cursor + 1;
    if rest_ok
        && let Some(previous) = probe.previous_token()
        && (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE))
        && previous.form.function.ends_clause()
    {
        if first.lemma.as_ref() == "なり-選択" {
            return ConnectiveStep::Match(ir::relation(Rel::Either), 1);
        }
        if previous.is(pos::VERB) {
            let does = input.next_first().is_some_and(|t| t.lemma.as_ref() == "為る");
            return ConnectiveStep::Match(if does { ir::EITHER_DO } else { ir::relation(Rel::AsSoonAs) }, 1);
        }
    }
    ConnectiveStep::Reject
}

fn dokoro(probe: &ConnProbe) -> ConnectiveStep {
    if probe.first.is_lemma(pos::ADVERBIAL_PARTICLE, "どころ")
        && probe.tokens.len() == probe.cursor + 2
        && probe.tokens[probe.cursor + 1].is_surface(pos::ADVERBIAL_PARTICLE, "か")
    {
        if let Some(previous) = probe.previous_token()
            && (previous.is(pos::VERB) || previous.is(pos::ADJECTIVE) || previous.is(pos::AUX_VERB))
            && previous.form.function.ends_clause()
        {
            return ConnectiveStep::Match(ir::DOKOROKA, 2);
        }
        return ConnectiveStep::Reject;
    }
    ConnectiveStep::Pass
}

fn nagara(probe: &ConnProbe) -> ConnectiveStep {
    if !probe.first.is_surface(pos::CONJUNCTIVE_PARTICLE, "ながら") {
        return ConnectiveStep::Pass;
    }
    if probe.token_after(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も")) {
        return ConnectiveStep::Match(ir::relation_focus(Rel::While, Particle::Also), 2);
    }
    let (ending, consumed) = nagara_tail(probe).unwrap_or((ir::relation(Rel::While), 1));
    ConnectiveStep::Match(ending, consumed)
}

fn nagara_tail(probe: &ConnProbe) -> Option<Found> {
    let input = probe.input;
    let after = &probe.tokens[probe.cursor + 1..];
    let innate = input
        .head_single_token
        .is_some_and(|head| semantic_class::has_exact_lemma(head, SemClass::NagaraInnateLemma));
    let is_ii = |t: &Token| t.is(pos::ADJECTIVE_NON_INDEPENDENT) && t.surface.as_ref() == "いい";
    match after {
        [no] if no.is_surface(pos::NOMINALIZING_PARTICLE, "の") || no.is_surface(pos::CASE_PARTICLE, "の") => {
            Some((if innate { ir::INNATE } else { ir::while_tail(" 하는") }, 2))
        }
        [de, mo] if de.is_de_copula() && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some((ir::while_tail("라도"), 3))
        }
        [de, ii, kara]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && is_ii(ii)
                && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") =>
        {
            Some((ir::while_tail("라도 좋으니까"), 4))
        }
        [de, ii, no, node]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && is_ii(ii)
                && no.is_surface(pos::NOMINALIZING_PARTICLE, "の")
                && node.is_de_copula() =>
        {
            Some((ir::while_tail("라도 좋으니까"), 5))
        }
        [de, ii, nara]
            if de.is_da_aux()
                && de.surface.as_ref() == "で"
                && is_ii(ii)
                && nara.surface.as_ref() == "なら" =>
        {
            Some((ir::while_tail("라도 좋다면"), 4))
        }
        [ni] if ni.is_surface(pos::CASE_PARTICLE, "に") => {
            Some((ir::while_tail(if innate { "부터" } else { "" }), 2))
        }
        [ni, shi, te]
            if ni.is_surface(pos::CASE_PARTICLE, "に")
                && shi.is_lemma(pos::VERB, "為る")
                && te.is_surface(pos::CONJUNCTIVE_PARTICLE, "て") =>
        {
            Some((ir::while_tail(if innate { "부터" } else { "" }), 4))
        }
        [ga] if ga.is_surface(pos::CASE_PARTICLE, "が") => Some((ir::while_tail("가"), 2)),
        [wa] if wa.is_lemma(pos::BINDING_PARTICLE, "は") => Some((ir::while_tail("는"), 2)),
        [da] if da.is_copula(CopulaForm::Plain) => {
            Some((ir::while_tail("다"), 2))
        }
        [da, to]
            if da.is_copula(CopulaForm::Plain)
                && (to.is_surface(pos::CASE_PARTICLE, "と")
                    || (to.is_surface(pos::CONJUNCTIVE_PARTICLE, "と") && !input.ctx.next.say_verb_ahead())) =>
        {
            Some((ir::while_tail("라면"), 3))
        }
        [datta, tara]
            if datta.is_copula(CopulaForm::PlainPast)
                && tara.is_lemma(pos::AUX_VERB, "たら")
                && tara.surface.as_ref() == "たら" =>
        {
            Some((ir::while_tail("라면"), 3))
        }
        [kashira] if kashira.is_surface(pos::FINAL_PARTICLE, "かしら") => Some((ir::while_tail("일까"), 2)),
        [nante, ..]
            if nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
                && !input.ctx.next.quote.nante_quote()
                && nante_tail_kind(after) == Some(FrameEnding::NANTE) =>
        {
            Some((ir::while_tail("라니"), 1 + after.len()))
        }
        _ => None,
    }
}

fn tari(probe: &ConnProbe) -> ConnectiveStep {
    if !probe.first.is_lemma(pos::ADVERBIAL_PARTICLE, "たり") {
        return ConnectiveStep::Pass;
    }
    let (ending, consumed) = tari_alternative(probe);
    ConnectiveStep::Match(ending, consumed)
}

fn tari_alternative(probe: &ConnProbe) -> Found {
    let input = probe.input;
    let after = &probe.tokens[probe.cursor + 1..];
    let tail_ends = |used: usize| after.len() == used;
    match after {
        [also, ..] if also.is_surface(pos::BINDING_PARTICLE, "も") => (ir::ALTERNATIVE_ALSO, 2),
        [ha] if ha.is_lemma(pos::BINDING_PARTICLE, "は") => {
            let does = input.next_first().is_some_and(|t| {
                semantic_class::has_untagged(&t.lemma, SemClass::TariHaDoesLemma)
            });
            (if does { ir::relation(Rel::Alternative) } else { ir::ALTERNATIVE_TOPIC }, 2)
        }
        [nanka, ..] if nanka.is_surface(pos::ADVERBIAL_PARTICLE, "なんか") => (ir::relation(Rel::Alternative), 2),
        [nante] if nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて") => (ir::ALTERNATIVE_NANTE, 2),
        [da, nante]
            if da.is_copula(CopulaForm::Plain)
                && nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて") =>
        {
            (ir::ALTERNATIVE_NANTE_DA, 3)
        }
        [de] if de.surface.as_ref() == "で" && tail_ends(1) => (ir::ALTERNATIVE_AND, 2),
        [to] if tail_ends(1) && to.is_enumeration_to() => (ir::relation(Rel::Alternative), 2),
        [tte] if tte.is_surface(pos::ADVERBIAL_PARTICLE, "って") && tail_ends(1) => (ir::ALTERNATIVE_QUOTE, 2),
        [to, ka, de]
            if to.surface.as_ref() == "と" && ka.surface.as_ref() == "か" && de.surface.as_ref() == "で" =>
        {
            (ir::ALTERNATIVE_AND, 4)
        }
        [to, ka, rest @ ..]
            if to.surface.as_ref() == "と"
                && ka.surface.as_ref() == "か"
                && (input.closes_or_comma() || !rest.is_empty())
                && (rest.is_empty() && input.ctx.next.is_final() || trailing_final_particles_only(rest)) =>
        {
            let ends = input.ctx.next.is_final();
            (if ends { ir::ALTERNATIVE_TOKA } else { ir::relation(Rel::Alternative) }, after.len() + 1)
        }
        [to, ka, ..] if to.surface.as_ref() == "と" && ka.surface.as_ref() == "か" => {
            (ir::relation(Rel::Alternative), 3)
        }
        _ => (ir::relation(Rel::Alternative), 1),
    }
}
