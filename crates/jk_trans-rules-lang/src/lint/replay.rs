use crate::lint::{Model, PROBES};
use crate::rewrite_ir::{PredicateIR, RewriteIR, RuleIR};

pub struct Target<'a> {
    pub rule: usize,
    pub slot: usize,
    pub band: usize,
    pub id: &'a str,
    pub texts: Option<Vec<String>>,
}

pub fn text_seeds(view: &RewriteIR<'_>, rule: &RuleIR) -> Vec<String> {
    let mut wholes: Vec<String> = Vec::new();
    let mut marks: Vec<char> = Vec::new();
    let mut singles: Vec<char> = Vec::new();
    for cond in view.slice(rule.texts) {
        marks.extend(view.text(cond.trim).chars().chain(view.text(cond.strip).chars()));
        for cond in view.slice(cond.terms).iter().flat_map(|term| view.slice(term.conds)).filter(|cond| !cond.neg) {
            match cond.pred {
                PredicateIR::Compare { values, .. } => wholes.extend(view.slice(values).iter().map(|pat| view.text(pat.text).to_string())),
                PredicateIR::Contains { needles, .. } => wholes.extend(view.slice(needles).iter().map(|&needle| view.text(needle).to_string())),
                PredicateIR::Class { set, .. } => singles.extend(view.text(set).chars()),
                _ => {}
            }
        }
    }
    let marked: Vec<String> = wholes.iter().flat_map(|whole| marks.iter().map(move |mark| format!("{whole}{mark}"))).collect();
    let mut seeds: Vec<String> = Vec::new();
    let candidates = wholes.into_iter().chain(marked).chain(singles.into_iter().chain(PROBES).chain(marks).map(String::from));
    for seed in candidates {
        if !seeds.contains(&seed) {
            seeds.push(seed);
        }
    }
    seeds
}

#[derive(Default)]
pub struct Stats {
    pub skeletons: usize,
    pub nodes: usize,
    pub hit_calls: usize,
    pub el_mismatch: usize,
    pub no_target_hit: usize,
    pub earlier_hit: usize,
}

impl Stats {
    pub fn add(&mut self, other: &Stats) {
        self.skeletons += other.skeletons;
        self.nodes += other.nodes;
        self.hit_calls += other.hit_calls;
        self.el_mismatch += other.el_mismatch;
        self.no_target_hit += other.no_target_hit;
        self.earlier_hit += other.earlier_hit;
    }

    pub fn describe(&self) -> String {
        format!(
            "replay attempts: {} skeletons, {} nodes, {} hit computations; failed atoms: elongation mismatch {}, target act not satisfied {}, earlier act succeeded {}",
            self.skeletons, self.nodes, self.hit_calls, self.el_mismatch, self.no_target_hit, self.earlier_hit
        )
    }
}

pub enum Replayed {
    Found(String),
    Off(String),
    Tried(Stats),
}

pub trait Replayer: Sync {
    fn confirm(&self, model: &Model<'_>, target: &Target) -> Replayed;
}

pub type NewReplayer<'a> = &'a dyn Fn(&[&str]) -> Box<dyn Replayer>;
