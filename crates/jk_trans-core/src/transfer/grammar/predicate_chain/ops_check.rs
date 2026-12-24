use super::*;
use crate::transfer::rule_log::{self, ChainOutcome, OpsVerdict};
use crate::transfer::scope::{self, Op, ScopeView};

pub struct OpsBefore {
    stem: Vec<Op>,
    polarity: Vec<Op>,
    time: Vec<Op>,
    whole: Vec<Op>,
}

fn neutral(state: &ChainState, polarity: Polarity, tense: Tense, past_korean_only: bool) -> Inflection {
    let mut inflection = state.inflection(FrameEnding::DECLARATIVE, "chain.check_ops");
    inflection.polarity = polarity;
    inflection.tense = tense;
    inflection.past_korean_only = past_korean_only;
    inflection
}

impl OpsBefore {
    pub fn of(state: &ChainState) -> Self {
        let stem = scope::node_scope(Some(&state.stem), &neutral(state, Polarity::Affirmative, Tense::NonPast, false), ScopeView::Decision);
        let polarity = if state.polarity == Polarity::Negative { vec![Op::Neg] } else { Vec::new() };
        let source_past = state.tense.source() == Tense::Past && !state.tense.completed_pending();
        let time = if source_past { vec![Op::Past] } else { Vec::new() };
        let whole = scope::node_scope(
            Some(&state.stem),
            &neutral(state, state.polarity, state.tense.effective(), state.tense.completed_pending()),
            ScopeView::Decision,
        );
        Self { stem, polarity, time, whole }
    }

    pub fn verdict(&self, id: &str, outcome: ChainOutcome, after: &[Op]) -> OpsVerdict {
        let names = |ops: &[Op]| -> Vec<&'static str> { ops.iter().map(|op| op.name()).collect() };
        rule_log::judge_chain_ops(id, outcome, &names(&self.stem), &names(&self.polarity), &names(&self.time), &names(after))
    }

    pub fn relation(&self, after: &[Op]) -> String {
        let flat: Vec<Op> = [&self.stem, &self.polarity, &self.time].into_iter().flatten().copied().collect();
        let mark = if flat == self.whole { "" } else { "!" };
        if after == self.whole.as_slice() {
            return format!("{mark}x -> x");
        }
        let captures = [("$stem", &self.stem), ("$polarity", &self.polarity), ("$time", &self.time)];
        let lhs: Vec<&str> = captures.iter().filter(|(_, ops)| !ops.is_empty()).map(|(name, _)| *name).collect();
        let lhs = if lhs.is_empty() { "e".to_owned() } else { lhs.join(" ++ ") };
        let mut used = [false; 3];
        let mut items: Vec<String> = Vec::new();
        let mut at = 0;
        while at < after.len() {
            let hit = captures
                .iter()
                .enumerate()
                .find(|(index, (_, ops))| !used[*index] && !ops.is_empty() && after[at..].starts_with(ops));
            if let Some((index, (name, ops))) = hit {
                used[index] = true;
                items.push((*name).to_owned());
                at += ops.len();
            } else {
                let inner = if items.is_empty() { "e".to_owned() } else { items.join(" ++ ") };
                items = vec![format!("{}({inner})", after[at].name())];
                at += 1;
            }
        }
        let rhs = if items.is_empty() { "e".to_owned() } else { items.join(" ++ ") };
        format!("{mark}{lhs} -> {rhs}")
    }
}

pub fn after_ops(state: &ChainState, step: &Step) -> Option<Vec<Op>> {
    match step {
        Step::Continue => Some(scope::node_scope(
            Some(&state.stem),
            &neutral(state, state.polarity, state.tense.effective(), state.tense.completed_pending()),
            ScopeView::Decision,
        )),
        Step::Done(stem, inflection) => Some(scope::node_scope(Some(stem), inflection, ScopeView::Decision)),
        Step::NoMatch | Step::Fail => None,
    }
}
