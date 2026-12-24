use super::sense_outcome::{SenseOutcome, SenseOutcomes};
use super::*;
use crate::conjugate::{TextOrigin, TextSource};
use jk_trans_core::feature_dump::{SpanProvenance, original_run_provenance, push_escaped};
use jk_trans_core::sense_choice::{SenseSettlement, SenseState, Unrealized};
use sentence_idiom::occupied_span;

const DEFAULT_LABEL: &str = "default";
const USED_LABEL: &str = "used";
const COLLOCATION_LABEL: &str = "coll";
const FALLTHROUGH_LABEL: &str = "coll-fallthrough";
const TAIL_RULE_LABEL: &str = "tail-rule";
const LOST_MERGE_LABEL: &str = "lost-merge";
const LOST_LEMMA_LABEL: &str = "lost-lemma";
const BYPASS_LABEL: &str = "bypass";
const ABSENT_FIELD: &str = "-";
const STEM_PREFIX: &str = "stem:";
const OUTPUT_PREFIX: &str = "out:";
const OWN_PREFIX: &str = "own=";
const SRC_PREFIX: &str = "src=";
const OWN_SELF: &str = "self";
const OTHER_HEAD_PREFIX: &str = "other:";
const GLOSS_SOURCE_PREFIX: &str = "gloss:";
const COLLOCATION_SOURCE_PREFIX: &str = "coll:";
const RULE_SOURCE_PREFIX: &str = "rule:";
const PATH_SEPARATOR_WINDOWS: char = '\\';

fn unrealized_label(reason: Unrealized) -> &'static str {
    match reason {
        Unrealized::Collocation => COLLOCATION_LABEL,
        Unrealized::Bypass => BYPASS_LABEL,
    }
}

fn outcome_label(outcome: SenseOutcome) -> &'static str {
    match outcome {
        SenseOutcome::Used => USED_LABEL,
        SenseOutcome::CollocationFallthrough => FALLTHROUGH_LABEL,
        SenseOutcome::Unrealized(reason) => unrealized_label(reason),
    }
}

fn label(settlement: &SenseSettlement, outcomes: &SenseOutcomes<'_>) -> &'static str {
    match (settlement.state, settlement.prediction.class.key) {
        (SenseState::Default, _) => DEFAULT_LABEL,
        (SenseState::TailRule, _) => TAIL_RULE_LABEL,
        (SenseState::LostMerge, _) => LOST_MERGE_LABEL,
        (SenseState::LostLemma, _) => LOST_LEMMA_LABEL,
        (SenseState::Withdrawn { reason }, _) => unrealized_label(reason),
        (SenseState::Chosen { grammar_token }, Some(key)) => {
            outcome_label(outcomes.of_chosen(grammar_token, key))
        }
        (SenseState::Chosen { .. }, None) => DEFAULT_LABEL,
    }
}

fn token_span(document: &NormalizedDocument, token: usize) -> SpanProvenance {
    original_run_provenance(document, token..token + 1)
}

fn korean_field(node: &PlanNode) -> String {
    let mut field = String::new();
    match node.kind() {
        PlanNodeKind::Predicate(chain) => {
            field.push_str(STEM_PREFIX);
            push_escaped(&mut field, &chain.stem.text);
        }
        PlanNodeKind::Word { text, .. } => {
            field.push_str(OUTPUT_PREFIX);
            push_escaped(&mut field, text);
        }
        PlanNodeKind::Nominal(chain) => {
            let words: Vec<&str> = chain.words.iter().map(|word| word.korean.as_str()).collect();
            field.push_str(OUTPUT_PREFIX);
            push_escaped(&mut field, &words.join(" "));
        }
        _ => field.push_str(ABSENT_FIELD),
    }
    field
}

fn source_field(origin: Option<&TextOrigin>) -> String {
    let Some(origin) = origin else {
        return ABSENT_FIELD.to_owned();
    };
    let mut field = String::new();
    match &origin.source {
        TextSource::Gloss(form) => {
            field.push_str(GLOSS_SOURCE_PREFIX);
            push_escaped(&mut field, form);
        }
        TextSource::Collocation(row) => {
            field.push_str(COLLOCATION_SOURCE_PREFIX);
            push_escaped(&mut field, row);
        }
        TextSource::Rule(location) => {
            field.push_str(RULE_SOURCE_PREFIX);
            push_escaped(&mut field, &location.file().replace(PATH_SEPARATOR_WINDOWS, "/"));
            field.push(':');
            field.push_str(&location.line().to_string());
        }
    }
    field
}

fn owner_field(origin: Option<&TextOrigin>, token: usize) -> String {
    match origin.and_then(TextOrigin::owner) {
        Some(owner) if owner == token => OWN_SELF.to_owned(),
        Some(owner) => format!("{OTHER_HEAD_PREFIX}{owner}"),
        None => ABSENT_FIELD.to_owned(),
    }
}

fn own_src_fields(own: &str, src: &str) -> String {
    format!("{OWN_PREFIX}{own} {SRC_PREFIX}{src}")
}

fn provenance_fields(node: &PlanNode, token: usize) -> String {
    match node.kind() {
        PlanNodeKind::Predicate(chain) => {
            let origin = chain.stem.text_origin.as_deref();
            own_src_fields(&owner_field(origin, token), &source_field(origin))
        }
        _ => own_src_fields(ABSENT_FIELD, ABSENT_FIELD),
    }
}

fn plan_fields(nodes: &[PlanNode], owner: Option<usize>) -> String {
    let found = owner.and_then(|token| {
        nodes.iter().find_map(|node| {
            let (start, end) = occupied_span(node)?;
            (start..end).contains(&token).then_some((node, start, end, token))
        })
    });
    match found {
        Some((node, start, end, token)) => format!(
            "node={}:{start}..{end} ko={} {}",
            node.rule_id(),
            korean_field(node),
            provenance_fields(node, token)
        ),
        None => format!(
            "node={ABSENT_FIELD} ko={ABSENT_FIELD} {}",
            own_src_fields(ABSENT_FIELD, ABSENT_FIELD)
        ),
    }
}

pub(super) fn trace_lines(
    line: Line<'_>,
    senses: &[SenseSettlement],
    outcomes: &SenseOutcomes<'_>,
) -> Vec<String> {
    let origins = line.origins();
    let origins = origins.slice(0..origins.len());
    senses
        .iter()
        .map(|settlement| {
            let prediction = settlement.prediction;
            let mut class = String::new();
            push_escaped(&mut class, prediction.class.name);
            format!(
                "{VSENSE_LINE_PREFIX}@{} {} {class} p={} {} {} {}",
                prediction.token,
                prediction.class.lemma,
                prediction.probability,
                label(settlement, outcomes),
                token_span(line.document(), prediction.token),
                plan_fields(outcomes.nodes, sense_settle::owner_of(prediction, origins))
            )
        })
        .collect()
}
