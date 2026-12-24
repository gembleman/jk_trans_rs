use jk_trans_text::feature_index::KeyHash;

use crate::adopt_policy::escape_tsv_cell;
use crate::feature_dump::DECIMAL_DIGITS;
use crate::linear_model::BinaryScore;
use crate::token::Token;
use crate::transfer::grammar::nominal_chain::ParticleKind;
use crate::transfer::inflection::{Inflection, Polarity, Tense};
use crate::transfer::particle_omission::{self, OmissionCandidate, OmittedParticle};
use crate::transfer::plan::{PlanNode, PlanNodeKind, previous_nonblank_node};

const UNKNOWN_CELL: &str = "unknown";
const NONE_CELL: &str = "none";
const FEATURE_SEPARATOR: &str = "\u{1f}";
const FEATURE_COUNT_CAP: usize = 12;
const FEATURE_COUNT: usize = 22;

#[derive(Clone, Debug, Eq, PartialEq)]
struct PlannedPredicate {
    ending: String,
    politeness: &'static str,
    tense: &'static str,
    negation: &'static str,
}

impl PlannedPredicate {
    fn of(inflection: &Inflection) -> Self {
        Self {
            ending: format!("{:?}", inflection.frames().as_slice()),
            politeness: if inflection.polite { "polite" } else { "plain" },
            tense: match inflection.tense {
                Tense::NonPast => "nonpast",
                Tense::Past => "past",
            },
            negation: match inflection.polarity {
                Polarity::Affirmative => "affirmative",
                Polarity::Negative => "negative",
            },
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PreviousNode {
    kind: &'static str,
    particles: String,
    ending: String,
}

impl PreviousNode {
    fn of(node: &PlanNode) -> Self {
        let particles = match node.kind() {
            PlanNodeKind::Nominal(chain) if !chain.particles.is_empty() => {
                particle_cell(&chain.particles)
            }
            _ => NONE_CELL.to_owned(),
        };
        let ending = inflection_of(node)
            .map_or_else(|| NONE_CELL.to_owned(), |found| PlannedPredicate::of(found).ending);
        Self { kind: node.kind().label(), particles, ending }
    }
}

fn particle_cell(particles: &[ParticleKind]) -> String {
    let names: Vec<String> = particles.iter().map(|particle| format!("{particle:?}")).collect();
    names.join(",")
}

fn inflection_of(node: &PlanNode) -> Option<&Inflection> {
    match node.kind() {
        PlanNodeKind::Predicate(chain) => Some(&chain.inflection),
        PlanNodeKind::Nominal(chain) => chain.tail.inflection(),
        _ => None,
    }
}

fn ends_sentence(node: &PlanNode) -> bool {
    matches!(
        node.kind(),
        PlanNodeKind::Punctuation { text, opening: false, .. }
            if text.chars().any(Token::is_sentence_end_char)
    )
}

fn trailing_marks(nodes: &[PlanNode]) -> Option<String> {
    let mut marks: Vec<&str> = nodes
        .iter()
        .rev()
        .filter(|node| !node.kind().is_blank())
        .map_while(|node| match node.kind() {
            PlanNodeKind::Punctuation { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    marks.reverse();
    (!marks.is_empty()).then(|| marks.concat())
}

fn clauses_before(nodes: &[PlanNode], index: usize) -> usize {
    nodes[..index].iter().filter(|node| particle_omission::closes_clause(node)).count()
}

fn is_word_node(node: &PlanNode) -> bool {
    !node.kind().is_blank_or_punct()
}

fn word_count(nodes: &[PlanNode]) -> usize {
    nodes.iter().filter(|node| is_word_node(node)).count()
}

struct Bounds {
    start: usize,
    end: usize,
}

impl Bounds {
    fn around(nodes: &[PlanNode], index: usize, closes: fn(&PlanNode) -> bool) -> Self {
        let start = nodes[..index].iter().rposition(closes).map_or(0, |at| at + 1);
        let end = nodes[index..].iter().position(closes).map_or(nodes.len(), |at| index + at + 1);
        Self { start, end }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OmissionSite {
    particle: OmittedParticle,
    noun: String,
    next_word: String,
    predicate: Option<PlannedPredicate>,
    sentence_ending: Option<String>,
    final_punct: Option<String>,
    previous: Option<PreviousNode>,
    clause: usize,
    clause_position: usize,
    clause_length: usize,
    sentence_position: usize,
    sentence_length: usize,
}

impl OmissionSite {
    pub const HEADER: &'static str = "line\tfamily\tnoun\tnext\tclause\trule\tfeatures\tscore";

    pub fn collect(nodes: &[PlanNode]) -> Vec<Self> {
        (0..nodes.len())
            .filter_map(|index| {
                let found = particle_omission::candidate(nodes, index)?;
                Some(Self::read(nodes, index, found))
            })
            .collect()
    }

    pub(super) fn read(
        nodes: &[PlanNode],
        index: usize,
        found: OmissionCandidate<'_>,
    ) -> Self {
        let clause = Bounds::around(nodes, index, particle_omission::closes_clause);
        let sentence = Bounds::around(nodes, index, ends_sentence);
        let in_sentence = &nodes[sentence.start..sentence.end];
        let predicate = nodes[index + 1..clause.end].iter().find_map(inflection_of);
        let sentence_ending = in_sentence.iter().rev().find_map(inflection_of);
        let final_punct = trailing_marks(in_sentence);
        Self {
            particle: found.particle,
            noun: found.noun.to_owned(),
            next_word: found.next_word.to_owned(),
            predicate: predicate.map(PlannedPredicate::of),
            sentence_ending: sentence_ending.map(|found| PlannedPredicate::of(found).ending),
            final_punct,
            previous: previous_nonblank_node(nodes, index).map(|at| PreviousNode::of(&nodes[at])),
            clause: clauses_before(nodes, index),
            clause_position: word_count(&nodes[clause.start..index]),
            clause_length: word_count(&nodes[clause.start..clause.end]),
            sentence_position: word_count(&nodes[sentence.start..index]),
            sentence_length: word_count(in_sentence),
        }
    }

    fn visit_features(&self, mut visit: impl FnMut(&[&str])) {
        let predicate = self.predicate.as_ref();
        let previous = self.previous.as_ref();
        let noun = escape_tsv_cell(&self.noun);
        let next = escape_tsv_cell(&self.next_word);
        let ending = predicate.map_or(UNKNOWN_CELL, |found| &found.ending);
        let final_punct =
            self.final_punct.as_deref().map_or_else(|| NONE_CELL.to_owned(), escape_tsv_cell);
        let rules = particle_omission::RULES.get();
        let noun_class = rules.noun_class(&self.noun).unwrap_or(NONE_CELL);
        let next_class = rules.next_class(&self.next_word).unwrap_or(NONE_CELL);
        let named = [
            ("noun", noun.as_str()),
            ("next", next.as_str()),
            ("noun_class", noun_class),
            ("next_class", next_class),
            ("ending", ending),
            ("sentence_ending", self.sentence_ending.as_deref().unwrap_or(UNKNOWN_CELL)),
            ("final_punct", final_punct.as_str()),
            ("politeness", predicate.map_or(UNKNOWN_CELL, |found| found.politeness)),
            ("tense", predicate.map_or(UNKNOWN_CELL, |found| found.tense)),
            ("negation", predicate.map_or(UNKNOWN_CELL, |found| found.negation)),
            ("prev_kind", previous.map_or(NONE_CELL, |found| found.kind)),
            ("prev_particle", previous.map_or(NONE_CELL, |found| &found.particles)),
            ("prev_ending", previous.map_or(NONE_CELL, |found| &found.ending)),
        ];
        let counted = [
            ("clause", self.clause),
            ("clause_position", self.clause_position),
            ("clause_length", self.clause_length),
            ("sentence_position", self.sentence_position),
            ("sentence_length", self.sentence_length),
        ];
        for (name, value) in named {
            visit(&[name, "=", value]);
        }
        for (name, count) in counted {
            let count = count.min(FEATURE_COUNT_CAP);
            let tens = if count < 10 { "" } else { &DECIMAL_DIGITS[count / 10..][..1] };
            visit(&[name, "=", tens, &DECIMAL_DIGITS[count % 10..][..1]]);
        }
        visit(&["pair=", &noun, "|", &next]);
        visit(&["class_pair=", noun_class, "|", next_class]);
        visit(&["next_ending=", &next, "|", ending]);
        let next_is_last = self.sentence_position + 2 >= self.sentence_length;
        visit(&["next_is_last=", if next_is_last { "1" } else { "0" }]);
    }

    fn features(&self) -> Vec<String> {
        let mut features = Vec::new();
        self.visit_features(|parts| features.push(parts.concat()));
        features
    }

    fn rule_cell(&self) -> &'static str {
        particle_omission::RULES
            .get()
            .decide(self.particle, &self.noun, &self.next_word)
            .map_or(NONE_CELL, Into::into)
    }

    pub(super) fn score(&self) -> Option<BinaryScore> {
        let model = self.particle.model()?;
        let index = model.feature_index();
        let mut ids = Vec::with_capacity(FEATURE_COUNT);
        let mut key = String::new();
        self.visit_features(|parts| {
            key.clear();
            key.extend(parts.iter().copied());
            ids.push(index.find(KeyHash::of(&key)));
        });
        Some(model.score_ids(ids))
    }

    pub fn tsv_row(&self, line_number: usize) -> String {
        let family: &'static str = self.particle.into();
        let cells = [
            line_number.to_string(),
            family.to_owned(),
            escape_tsv_cell(&self.noun),
            escape_tsv_cell(&self.next_word),
            self.clause.to_string(),
            self.rule_cell().to_owned(),
            self.features().join(FEATURE_SEPARATOR),
            self.score().map_or_else(|| NONE_CELL.to_owned(), |found| found.logit.to_string()),
        ];
        cells.join("\t")
    }
}
