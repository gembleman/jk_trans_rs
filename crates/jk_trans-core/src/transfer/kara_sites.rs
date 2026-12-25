use super::line::Line;
use crate::adopt_policy::escape_tsv_cell;
use crate::kara_intent;
use crate::markup::MarkedLine;

const FEATURE_SEPARATOR: &str = "\u{1f}";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KaraSite {
    end: usize,
    logit: String,
    features: Vec<String>,
}

pub(super) fn original_char_end(line: Line, token: usize) -> usize {
    let document = line.document();
    let tail = document.original_tail_after(line.source_end(token));
    document.original_source().chars().count() - tail.chars().count()
}

impl KaraSite {
    pub const HEADER: &'static str = "line\tend\tlogit\tfeatures";

    pub fn collect(line: Line) -> Vec<Self> {
        let tokens = line.tokens();
        (0..tokens.len())
            .filter(|&at| kara_intent::is_site(tokens, at))
            .map(|at| {
                let features = kara_intent::features(tokens, at);
                let logit = format!("{:.6}", kara_intent::score(&features).logit);
                Self { end: original_char_end(line, at), logit, features }
            })
            .collect()
    }

    pub fn return_markup(&mut self, marked: &MarkedLine) {
        self.end = marked.raw_char_end(self.end);
    }

    pub fn tsv_row(&self, line_number: usize) -> String {
        let features = self.features.join(FEATURE_SEPARATOR);
        format!("{line_number}\t{}\t{}\t{}", self.end, self.logit, escape_tsv_cell(&features))
    }
}
