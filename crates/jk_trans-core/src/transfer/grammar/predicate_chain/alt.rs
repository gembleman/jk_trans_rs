use super::*;
use crate::token::joined_surface;
use crate::transfer::inflection::{Register, realize};

pub const ALT_MAX_POINTS: usize = 8;
const ALT_MAX_PER_POINT: usize = 2;
const ALT_MAX_STEPS: usize = 64;

#[derive(Default)]
pub struct AltCtl {
    pub record: Option<Vec<(ChainState, usize)>>,
    pub steps_left: Option<usize>,
    pub exhausted: bool,
    pub reads: Vec<(usize, ReadRole)>,
    pub argument_shift: ArgumentShift,
}

impl AltCtl {
    pub fn note_reads(&mut self, input: &ChainInput<'_>, from: usize, to: usize) {
        let end = to.min(input.tokens.len());
        self.reads.reserve(end.saturating_sub(from));
        for at in from..end {
            self.reads.push((input.function_start + at, read_role_of(input.tokens, at)));
        }
    }
}

fn is_nominalizer(token: &Token) -> bool {
    (token.is(pos::NOMINALIZING_PARTICLE) || token.is(pos::FINAL_PARTICLE)) && token.lemma.as_ref() == "の"
}

fn read_role_of(tokens: &[Token], at: usize) -> ReadRole {
    let token = &tokens[at];
    if is_nominalizer(token) {
        let case_follows = tokens
            .get(at + 1)
            .is_some_and(|next| next.is(pos::CASE_PARTICLE) || next.is(pos::BINDING_PARTICLE) || next.is(pos::ADVERBIAL_PARTICLE));
        return if case_follows { ReadRole::Nominalized } else { ReadRole::Explanation };
    }
    if token.is(pos::ADVERBIAL_PARTICLE) && token.lemma.as_ref() == "だけ" {
        return ReadRole::Only;
    }
    ReadRole::Consumed
}

enum Outcome {
    Fail { exhausted: bool },
    Done { text: String, ops: String },
}

impl Outcome {
    fn of(result: Option<(Stem, Inflection)>, exhausted: bool) -> Self {
        let Some((stem, inflection)) = result else {
            return Outcome::Fail { exhausted };
        };
        let register = if inflection.polite { Register::Haeyo } else { Register::Plain };
        let text = realize(&stem, &inflection, register).filter(|text| !text.is_empty());
        let ops = crate::transfer::scope::notation(&crate::transfer::scope::node_scope(Some(&stem), &inflection, crate::transfer::scope::ScopeView::Decision));
        Outcome::Done { text: text.unwrap_or_else(|| "?".to_owned()), ops }
    }

    fn fields(&self) -> String {
        match self {
            Outcome::Fail { exhausted: false } => "F\t\t".to_owned(),
            Outcome::Fail { exhausted: true } => "X\t\t".to_owned(),
            Outcome::Done { text, ops } => format!("D\t{text}\t{ops}"),
        }
    }
}

fn classify(original: &Outcome, alternative: &Outcome) -> char {
    match (original, alternative) {
        (Outcome::Fail { .. }, Outcome::Done { .. }) => 'A',
        (Outcome::Done { ops: before, text: a }, Outcome::Done { ops: after, text: b }) => {
            if before != after {
                'B'
            } else if a != b {
                'C'
            } else {
                'D'
            }
        }
        _ => 'D',
    }
}

fn rank(class: char) -> u8 {
    match class {
        'A' => 3,
        'B' => 2,
        'C' => 1,
        _ => 0,
    }
}

pub fn run_with_alternatives(
    state: ChainState,
    input: &ChainInput<'_>,
    mut trace: ChainTrace<'_>,
    reads: &mut Vec<(usize, ReadRole)>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    let matchers = baked_rules_data().chain_matchers;
    let record = Some(Vec::new());
    let mut ctl = AltCtl { record, argument_shift: state.argument_shift, ..AltCtl::default() };
    let result = run_chain_loop(state, input, ChainTrace(trace.0.as_deref_mut()), &mut ctl);
    *reads = std::mem::take(&mut ctl.reads);
    *argument_shift = ctl.argument_shift;
    let points = ctl.record.take().unwrap_or_default();
    let original = Outcome::of(result.clone(), false);

    let fail_reason_mode = crate::transfer::fail_reason::mode();
    crate::transfer::fail_reason::set_mode(crate::transfer::fail_reason::RecordMode::Off);
    let mut alternatives: Vec<String> = Vec::new();
    let mut best = 0u8;
    let mut best_class = 'D';
    for (index, (before, position)) in points.iter().enumerate() {
        let chosen = matchers[*position].0;
        let mut picked_here = 0;
        let facts = first_token::facts(before, input);
        for &(alt_name, rule) in &matchers[position + 1..] {
            if picked_here >= ALT_MAX_PER_POINT {
                break;
            }
            let proposal = Matcher::Rule(rule).propose(before, input, facts.as_ref());
            if matches!(proposal, Proposal::NoMatch | Proposal::Fail(_)) {
                continue;
            }
            let mut alt_state = before.clone();
            let step = apply(&mut alt_state, input, &mut ChainTrace(None), proposal);
            let outcome = match step {
                Step::Done(stem, inflection) => Outcome::of(Some((stem, inflection)), false),
                Step::Continue => {
                    let mut branch = AltCtl { steps_left: Some(ALT_MAX_STEPS), ..AltCtl::default() };
                    let branch_result = run_chain_loop(alt_state, input, ChainTrace(None), &mut branch);
                    Outcome::of(branch_result, branch.exhausted)
                }
                Step::NoMatch | Step::Fail => continue,
            };
            picked_here += 1;
            let class = classify(&original, &outcome);
            if rank(class) > best {
                best = rank(class);
                best_class = class;
            }
            alternatives.push(format!("{index}\t{chosen}\t{alt_name}\t{class}\t{}", outcome.fields()));
        }
    }
    crate::transfer::fail_reason::set_mode(fail_reason_mode);

    if let Some(lines) = trace.0.as_deref_mut() {
        let chosen_names: Vec<String> = points
            .iter()
            .map(|(before, position)| format!("{}@{}", matchers[*position].0, before.cursor))
            .collect();
        let class = if alternatives.is_empty() { 'N' } else { best_class };
        let head = format!(
            "{}{class}\t{}|{}\t{}\t{}\t{}",
            crate::transfer::ALT_LINE_PREFIX,
            joined_surface(input.content),
            joined_surface(input.tokens),
            original.fields(),
            points.len(),
            chosen_names.join(",")
        );
        let mut line = head;
        for alternative in alternatives {
            line.push('\t');
            line.push_str(&alternative);
        }
        lines.push(line);
    }
    result
}
