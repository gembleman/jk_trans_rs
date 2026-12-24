use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::bunsetsu::BunsetsuKind;
use crate::effects::{self, NoStore};
use super::grammar::site::{Closure, ForceReason};
use super::grammar::ClauseSite;

const HEADER: &str = concat!(
    "#site-stats content_kind\tis_terminal_punct\tis_question_punct\tis_comma",
    "\tis_closing_bracket_only\topens_bracket\tis_event_stand_in\ttail_follows\tclosure",
    "\tkind!=content_kind\t횟수\n",
);

const OVERRIDE_HEADER: &str = concat!(
    "#site-overrides override\tcontent_kind\tis_terminal_punct\tis_question_punct\tis_comma",
    "\tis_closing_bracket_only\topens_bracket\tis_event_stand_in\ttail_follows\tclosure",
    "\t횟수\n",
);

static STATS_ON: AtomicBool = AtomicBool::new(false);
static TALLY: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());
static OVERRIDE_TALLY: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

pub fn set_stats(on: bool) {
    STATS_ON.store(on, Ordering::Relaxed);
}

pub fn record(site: &ClauseSite, bunsetsu_kind: Option<BunsetsuKind>) {
    if !STATS_ON.load(Ordering::Relaxed) {
        return;
    }
    effects::unmodelled(NoStore::SITE_STATS);
    let override_kind =
        if bunsetsu_kind == site.kind() { "-".to_owned() } else { label(bunsetsu_kind) };
    let row = format!("{}\t{override_kind}", physical_columns(site));
    let mut tally = TALLY.lock().expect("the site_stats total is not poisoned");
    *tally.entry(row).or_default() += 1;
}

pub fn record_override(name: &str, before: &ClauseSite) {
    if !STATS_ON.load(Ordering::Relaxed) {
        return;
    }
    effects::unmodelled(NoStore::SITE_STATS);
    let row = format!("{name}\t{}", physical_columns(before));
    let mut tally = OVERRIDE_TALLY.lock().expect("the site_stats total is not poisoned");
    *tally.entry(row).or_default() += 1;
}

fn physical_columns(site: &ClauseSite) -> String {
    format!(
        "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
        label(site.kind()),
        site.is_terminal_punct(),
        site.is_question_punct(),
        site.is_comma(),
        site.is_closing_bracket_only(),
        site.opens_bracket(),
        site.is_event_stand_in(),
        site.tail_follows(),
        closure_label(site.closure()),
    )
}

fn label(kind: Option<BunsetsuKind>) -> String {
    kind.map_or_else(|| "None".to_owned(), |kind| format!("{kind:?}"))
}

fn closure_label(closure: Closure) -> &'static str {
    match closure {
        Closure::Open => "open",
        Closure::TerminalForced(ForceReason::Polite) => "polite",
        Closure::TerminalForced(ForceReason::Contextual) => "contextual",
        Closure::TerminalForced(ForceReason::QuoteInner) => "quote_inner",
        Closure::FinalForced => "final",
    }
}

pub fn stats_report() -> String {
    effects::boundary_op();
    let mut text = String::from(HEADER);
    push_rows(&mut text, &TALLY);
    text.push_str(OVERRIDE_HEADER);
    push_rows(&mut text, &OVERRIDE_TALLY);
    text
}

fn push_rows(text: &mut String, tally: &Mutex<BTreeMap<String, u64>>) {
    let tally = tally.lock().expect("the site_stats total is not poisoned");
    let mut rows: Vec<(&String, &u64)> = tally.iter().collect();
    rows.sort_by(|left, right| right.1.cmp(left.1).then_with(|| left.0.cmp(right.0)));
    for (row, count) in rows {
        text.push_str(&format!("{row}\t{count}\n"));
    }
}
