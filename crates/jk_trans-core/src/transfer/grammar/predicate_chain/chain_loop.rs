use crate::transfer::rule_log::{self, ChainOutcome, OpsVerdict, RuleEvent};
use super::*;
use super::tame::tame_reading;
use crate::token::joined_surface;

#[derive(Clone, Copy)]
struct ChainLogging {
    rule_log: bool,
    check_ops: bool,
}

enum MatcherFlow {
    Advance,
    Finish(Option<(Stem, Inflection)>),
    Unmatched,
}

enum TailFlow {
    Finish((Stem, Inflection)),
    Advance,
    NoRow,
}

pub fn run_chain_loop(
    mut state: ChainState,
    input: &ChainInput<'_>,
    mut trace: ChainTrace<'_>,
    ctl: &mut AltCtl,
) -> Option<(Stem, Inflection)> {
    let logged = rule_log::enabled() && ctl.steps_left.is_none();
    let logging = ChainLogging { rule_log: logged, check_ops: logged && rule_log::check_ops_enabled() };
    loop {
        if let Some(left) = ctl.steps_left.as_mut() {
            if *left == 0 {
                ctl.exhausted = true;
                return None;
            }
            *left -= 1;
        }
        if state.cursor >= input.tokens.len() {
            return close_at_end(state, input);
        }
        match run_matchers(&mut state, input, &mut trace, ctl, logging) {
            MatcherFlow::Advance => continue,
            MatcherFlow::Finish(result) => return result,
            MatcherFlow::Unmatched => {}
        }
        if !input.ctx.retried_prefix {
            match follow_chain_tail(&mut state, input, &mut trace, ctl) {
                TailFlow::Finish(result) => return Some(result),
                TailFlow::Advance => continue,
                TailFlow::NoRow => {}
            }
        }
        return fail_unsupported_token(&state, input, &mut trace);
    }
}

fn run_matchers(
    state: &mut ChainState,
    input: &ChainInput<'_>,
    trace: &mut ChainTrace<'_>,
    ctl: &mut AltCtl,
    logging: ChainLogging,
) -> MatcherFlow {
    let compete_on = trace.0.is_some() && input.ctx.compete;
    let before = (compete_on || ctl.record.is_some()).then(|| state.clone());
    let facts = first_token::facts(state, input);
    for (position, &(name, rule)) in baked_rules_data().chain_matchers.iter().enumerate() {
        let proposal = Matcher::Rule(rule).propose(state, input, facts.as_ref());
        if matches!(proposal, Proposal::NoMatch) {
            ctl.argument_shift = state.argument_shift;
            continue;
        }
        let cursor = state.cursor;
        let ops_before = (logging.check_ops && !matches!(proposal, Proposal::NoMatch | Proposal::Fail(_)))
            .then(|| ops_check::OpsBefore::of(state));
        let step = apply(state, input, trace, proposal);
        ctl.argument_shift = state.argument_shift;
        match &step {
            Step::Continue => ctl.note_reads(input, cursor, state.cursor),
            Step::Done(..) => ctl.note_reads(input, cursor, input.tokens.len()),
            Step::NoMatch | Step::Fail => {}
        }
        if logging.rule_log {
            log_chain_step(&step, position, cursor, state, logging.check_ops, &ops_before);
        }
        if let Some(before) = &before
            && matches!(step, Step::Continue | Step::Done(..))
        {
            if compete_on {
                let chosen = summarize_step(before, state, &step);
                note_competition(trace, input, before, position, name, chosen);
            }
            if let Some(record) = ctl.record.as_mut()
                && record.len() < ALT_MAX_POINTS
            {
                record.push((before.clone(), position));
            }
        }
        match step {
            Step::NoMatch => continue,
            Step::Continue => return MatcherFlow::Advance,
            Step::Done(stem, mut inflection) => {
                retarget_not_that_tail(&mut inflection, input);
                return MatcherFlow::Finish(Some((stem, inflection)));
            }
            Step::Fail => {
                note_fail(FailureType::UnsupportedGrammar, || FailReason::Refused {
                    matcher: name,
                    cursor: state.cursor,
                });
                return MatcherFlow::Finish(None);
            }
        }
    }
    MatcherFlow::Unmatched
}

fn log_chain_step(
    step: &Step,
    position: usize,
    cursor: usize,
    state: &ChainState,
    check_ops: bool,
    ops_before: &Option<ops_check::OpsBefore>,
) {
    let outcome = match step {
        Step::NoMatch => None,
        Step::Continue => Some(ChainOutcome::Apply),
        Step::Done(..) => Some(ChainOutcome::Done),
        Step::Fail => Some(ChainOutcome::Fail),
    };
    let Some(outcome) = outcome else {
        return;
    };
    let (id, class) = baked_rules_data().chain_groups[position];
    rule_log::push(RuleEvent::Chain {
        id,
        class,
        outcome,
        from: cursor as u32,
        to: state.cursor as u32,
    });
    let stem = match step {
        Step::Done(stem, _) => Some(stem),
        Step::Continue => Some(&state.stem),
        Step::NoMatch | Step::Fail => None,
    };
    if let Some(stem) = stem {
        rule_log::push(RuleEvent::ChainStem {
            id,
            from: cursor as u32,
            to: state.cursor as u32,
            text: stem.text.clone(),
            layers: crate::transfer::scope::layer_labels(stem.layer_slice()),
            outer_op: stem.outer_op(),
            source_benefactive: state.source_benefactive,
        });
    }
    if check_ops {
        let (relation, verdict) = match (ops_before, ops_check::after_ops(state, step)) {
            (Some(before), Some(after)) => (before.relation(&after), before.verdict(id, outcome, &after)),
            _ => ("-".to_owned(), OpsVerdict::Fail),
        };
        rule_log::push(RuleEvent::ChainOps { id, class, outcome, relation, verdict });
    }
}

fn is_adnominal_before_common_noun(input: &ChainInput<'_>) -> bool {
    let next = &input.ctx.next;
    input.tokens.last().is_some_and(|nai| {
        nai.is(pos::ADJECTIVE_NON_INDEPENDENT) && nai.form.is_plain(JaForm::Adnominal)
    }) && next.head_is_nominal
        && !next.is_comma()
        && next.content_first_token.is_some_and(|noun| {
            noun.is(pos::NOUN_COMMON_GENERAL)
                && (semantic_class::has_sym(noun.surface.sym(), SemClass::PcIsAdnominalBeforeCommonNoun)
                    || !noun.surface.chars().all(crate::kana::is_kana_char))
        })
}

fn retarget_not_that_tail(inflection: &mut Inflection, input: &ChainInput<'_>) {
    if ir::not_that_parts(inflection.ending).is_some_and(|parts| {
        parts.tail.same_tail(&ir::NotThatEnd::MAYBE) || parts.tail.same_tail(&ir::NotThatEnd::MAYBE_POLITE)
    }) && input.ctx.next.next_is_shireru()
    {
        inflection.ending = ir::with_not_that_tail(inflection.ending, ir::NotThatEnd::MAYBE_STEM);
    }
    if ir::not_that_parts(inflection.ending).is_some_and(|parts| parts.tail.same_tail(&ir::NotThatEnd::bare(false)))
        && is_adnominal_before_common_noun(input)
    {
        inflection.ending = ir::with_not_that_tail(inflection.ending, ir::NotThatEnd::ADNOMINAL);
    }
    if ir::not_that_parts(inflection.ending).is_some_and(|parts| parts.tail.same_tail(&ir::NotThatEnd::QUOTED)) {
        let next = &input.ctx.next;
        if input.ctx.next.head_is_nominal && !next.is_comma() {
            inflection.ending = ir::with_not_that_tail(inflection.ending, ir::NotThatEnd::QUOTED_ADNOMINAL);
        } else if next.kind() == Some(BunsetsuKind::Predicate)
            && next.content_first_token.is_some_and(|t| {
                semantic_class::has_sym(t.lemma.sym(), SemClass::PcRetargetNotThatTail)
            })
        {
            inflection.ending = ir::with_not_that_tail(inflection.ending, ir::NotThatEnd::QUOTE_WONDER);
        }
    }
}

fn state_closed_by(stem: &Stem, inflection: &Inflection, input: &ChainInput<'_>) -> ChainState {
    let cursor = input.tokens.len();
    ChainState {
        cursor,
        stem: stem.clone(),
        polarity: inflection.polarity,
        tense: TenseSlot::of_closed(
            inflection.tense,
            inflection.past_korean_only,
            inflection.negated_teiru.is_some_and(|negated| negated.is_perfect()),
        ),
        polite: inflection.polite,
        rule_id: inflection.rule_id,
        last: ChainTag::Other,
        allow_bare_copula: false,
        allow_hearsay_copula: false,
        head_is_potential_like: input.head_is_potential_like,
        argument_shift: ArgumentShift::Unchanged,
        negated_teiru: inflection.negated_teiru,
        past_folded_into_adnominal: inflection.past_folded_into_adnominal,
        source_benefactive: false,
        you_ni_quote: None,
        head: head_before(input, cursor),
        head_form: head_form_before(input, cursor),
    }
}

pub fn relates_nouns(stem: &Stem, inflection: &Inflection, input: &ChainInput<'_>) -> bool {
    inflection.ending.same_shape(FrameEnding::ADNOMINAL)
        && inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && semantic_class::has(&stem.text, SemClass::RelationGlossStem)
        && input.prev_last().is_some_and(Token::is_ni_case_or_copula)
        && input
            .head_single_token
            .is_some_and(|verb| semantic_class::has_untagged(&verb.lemma, SemClass::RelationVerbLemma))
}

pub fn retarget_before_no_reason(inflection: &mut Inflection, input: &ChainInput<'_>) {
    if inflection.ending.same_shape(FrameEnding::ADNOMINAL)
        && inflection.tense == Tense::NonPast
        && super::closing::is_wake_nai_prospective(input, input.adnominal_head_first())
    {
        inflection.replace_ending(FrameEnding::ADNOMINAL_PROSPECTIVE);
    }
}

pub fn retarget_tame_head(stem: &Stem, inflection: &mut Inflection, input: &ChainInput<'_>) {
    if !inflection.ending.same_shape(FrameEnding::ADNOMINAL) || input.ctx.retried_prefix {
        return;
    }
    let next = &input.ctx.next;
    let Some(head) = next.lone_head_noun() else {
        return;
    };
    let decided = std::cell::OnceCell::new();
    let decide = || {
        *decided.get_or_init(|| {
            tame_reading(&state_closed_by(stem, inflection, input), input, next.function_tokens)
        })
    };
    let tense = inflection.tense;
    if gi_head_row(head, tense, &|| Some(decide())).is_none() {
        return;
    }
    let reading = decide();
    inflection.replace_ending(FrameEnding::NOMINALIZED_FOLDED);
    inflection.role = crate::transfer::inflection::InflectionRole::TameClause(reading);
}

fn follow_chain_tail(
    state: &mut ChainState,
    input: &ChainInput<'_>,
    trace: &mut ChainTrace<'_>,
    ctl: &mut AltCtl,
) -> TailFlow {
    let rest = &input.tokens[state.cursor..];
    let prev = last_token_before(input, state.cursor);
    let follow = crate::transfer::chain_tail::Follow {
        next: input.next_first(),
        question: input.ctx.next.is_question_punct(),
        final_or_symbol: input.closes_or_symbol(),
    };
    let Some(row) = crate::transfer::chain_tail::lookup(rest, prev, follow) else {
        return TailFlow::NoRow;
    };
    let Some(outcome) = row.apply(&state.stem, state.polarity, state.tense.effective(), state.polite) else {
        return TailFlow::NoRow;
    };
    match outcome {
        crate::transfer::chain_tail::Outcome::Finish(stem, inflection) => {
            ctl.note_reads(input, state.cursor, input.tokens.len());
            if let Some(lines) = trace.0.as_deref_mut() {
                let surface = joined_surface(rest);
                lines.push(format!("{surface}→tail.{}", row.id));
            }
            TailFlow::Finish((stem, inflection))
        }
        crate::transfer::chain_tail::Outcome::Continue { stem, polarity, consumed } => {
            let consumed = consumed.get();
            ctl.note_reads(input, state.cursor, state.cursor + consumed);
            if let Some(lines) = trace.0.as_deref_mut() {
                let surface = joined_surface(&rest[..consumed]);
                lines.push(format!("{surface}→tail.{}+", row.id));
            }
            state.stem = stem;
            state.polarity = polarity;
            state.advance(input, consumed);
            state.set_other("chain.tail_continue");
            TailFlow::Advance
        }
    }
}

fn fail_unsupported_token(
    state: &ChainState,
    input: &ChainInput<'_>,
    trace: &mut ChainTrace<'_>,
) -> Option<(Stem, Inflection)> {
    trace.note(
        input.tokens,
        state.cursor,
        (state.cursor + 1).min(input.tokens.len()),
        "UNSUPPORTED",
    );
    note_fail(FailureType::UnsupportedGrammar, || FailReason::Unsupported {
        cursor: state.cursor,
        token: token_label(&input.tokens[state.cursor]),
    });
    note_partial_state(state, input);
    None
}
