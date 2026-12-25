use std::cell::RefCell;
use std::collections::BTreeMap;

use super::kara_sites::original_char_end;
use super::line::Line;
use crate::adopt_policy::escape_tsv_cell;
use crate::markup::MarkedLine;
use crate::tame_intent::TameReading;

const FEATURE_SEPARATOR: &str = "\u{1f}";

type Recorded = BTreeMap<usize, (TameReading, Vec<String>)>;

thread_local! {
    static RECORDED: RefCell<Option<Recorded>> = const { RefCell::new(None) };
}

pub fn start_recording(on: bool) {
    RECORDED.set(on.then(Recorded::new));
}

pub fn is_recording() -> bool {
    RECORDED.with_borrow(Option::is_some)
}

pub fn record(token: usize, rule: TameReading, features: &[String]) {
    RECORDED.with_borrow_mut(|recorded| {
        if let Some(recorded) = recorded {
            recorded.insert(token, (rule, features.to_vec()));
        }
    });
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TameSite {
    end: usize,
    rule: &'static str,
    features: Vec<String>,
}

impl TameSite {
    pub const HEADER: &'static str = "line\tend\trule\tfeatures";

    pub fn collect(line: Line) -> Vec<Self> {
        let recorded = RECORDED.take().unwrap_or_default();
        recorded
            .into_iter()
            .filter(|&(at, _)| line.tokens().get(at).is_some_and(|token| token.is_tame_noun()))
            .map(|(at, (rule, features))| {
                let rule = match rule {
                    TameReading::Purpose => "purpose",
                    TameReading::Cause => "cause",
                };
                Self { end: original_char_end(line, at), rule, features }
            })
            .collect()
    }

    pub fn return_markup(&mut self, marked: &MarkedLine) {
        self.end = marked.raw_char_end(self.end);
    }

    pub fn tsv_row(&self, line_number: usize) -> String {
        let features = self.features.join(FEATURE_SEPARATOR);
        format!("{line_number}\t{}\t{}\t{}", self.end, self.rule, escape_tsv_cell(&features))
    }
}
