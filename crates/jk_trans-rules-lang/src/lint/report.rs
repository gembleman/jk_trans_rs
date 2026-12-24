use super::*;
use serde::{Serialize, Serializer};

pub struct Origin {
    pub(super) rows: Vec<RuleProv>,
    pub(super) longest_bands: BTreeSet<usize>,
}

impl Origin {
    pub fn from_provenance(provenance: Provenance) -> Self {
        Self { rows: provenance.rules, longest_bands: BTreeSet::new() }
    }

    pub fn with_longest_bands(mut self, bands: impl IntoIterator<Item = usize>) -> Self {
        self.longest_bands = bands.into_iter().collect();
        self
    }

    pub(super) fn is_longest(&self, band: usize) -> bool {
        self.longest_bands.contains(&band)
    }

    fn span_at(&self, row: usize, (line, col): (usize, usize), field: &str, offset: Option<usize>, len: usize, note: &str) -> Span {
        Span {
            file: self.rows[row].file.clone(),
            line,
            column: offset.map(|o| col + o + 1).or(Some(col + 1)),
            field: field.to_string(),
            offset,
            len,
            note: note.to_string(),
            file_only: false,
        }
    }

    pub(super) fn span_of(&self, row: usize, loc: &ProvPlace, offset: Option<usize>, len: usize, note: &str) -> Span {
        self.span_at(row, (loc.line, loc.col), &loc.field, offset, len, note)
    }

    pub(super) fn locate(&self, row: usize, cell: Cell, cond: Option<CondRange>, note: &str) -> (Span, String) {
        let origin = &self.rows[row];
        let item = match cell {
            Cell::Slot(k) => origin.slots.get(k),
            Cell::Left => origin.left.as_ref(),
            Cell::Right => origin.right.as_ref(),
            Cell::Not(t) => origin.rejects.get(t),
        };
        let Some(item) = item else {
            return (self.span_of(row, &origin.whole, None, 0, note), String::new());
        };
        let at = |offset: Option<usize>, len: usize| self.span_at(row, (item.line, item.col), &item.field, offset, len, note);
        if item.whole {
            return (at(None, item.len), item.text.clone());
        }
        match cond {
            Some(range) if item.conds => {
                let (start, end) = (item.test_start + range.start as usize, item.test_start + range.end as usize);
                (at(Some(item.start + start), end - start), item.text[start..end].to_string())
            }
            _ => (at(Some(item.start), item.len), item.text.clone()),
        }
    }

    pub(super) fn act_span(&self, row: usize, slot: usize, note: &str) -> Span {
        let origin = &self.rows[row];
        match origin.acts.iter().find(|(from, to, _)| (*from..=*to).contains(&slot)) {
            Some((_, _, loc)) => self.span_of(row, loc, None, loc.text.len(), note),
            None => self.span_of(row, &origin.whole, None, 0, note),
        }
    }
}

#[derive(Serialize)]
pub struct Summary {
    pub stage: String,
    pub rules: usize,
    #[serde(rename = "self_contradiction_proven")]
    pub contradictions: usize,
    #[serde(rename = "shadow_proven_rules")]
    pub shadowed_rules: usize,
    #[serde(rename = "shadow_proven_acts")]
    pub shadowed_acts: usize,
    pub unknown: BTreeMap<String, usize>,
    pub other: BTreeMap<&'static str, usize>,
    #[serde(serialize_with = "serialize_milliseconds")]
    pub seconds: f64,
}

#[derive(Serialize)]
struct SummaryLine<T: Serialize> {
    summary: T,
}

pub fn summary_json(summary: impl Serialize) -> String {
    serde_json::to_string(&SummaryLine { summary })
        .expect("summary fields are plain strings and numbers")
}

fn serialize_milliseconds<S: Serializer>(seconds: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_f64((seconds * 1000.0).round() / 1000.0)
}

impl Summary {
    pub fn human(&self) -> String {
        let unknown_total: usize = self.unknown.values().sum();
        let reasons: Vec<String> = self.unknown.iter().map(|(reason, count)| format!("{reason} {count}")).collect();
        let other: Vec<String> = self.other.iter().map(|(code, count)| format!("{code} {count}")).collect();
        format!(
            "summary stage={} rules={} contradiction(Proven)={} shadowed(Proven)=rules {}·act {} Unknown={unknown_total} [{}] other [{}] analysis={:.2}s",
            self.stage,
            self.rules,
            self.contradictions,
            self.shadowed_rules,
            self.shadowed_acts,
            reasons.join(", "),
            other.join(", "),
            self.seconds
        )
    }

    pub fn json(&self) -> String {
        summary_json(self)
    }
}

pub struct Report {
    pub diags: Vec<Diagnostic>,
    pub summary: Summary,
}
