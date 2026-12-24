use super::row::{MatchStop, OUTPUT_TOKEN_KEYS, record_token};
use super::*;
use crate::transfer::pattern_trace::{self, Outcome, Phase};

const MIN_CONSTRUCTION_SLOTS: usize = 2;
const MAX_NEAR_MISSES_PER_BAND: usize = 32;

type GrammarCandidate = (usize, usize, u16);

pub struct GrammarCandidates {
    by_band: BandCandidates<GrammarCandidate>,
}

impl GrammarCandidates {
    fn collect(table: &Table, tokens: &[Token], from_band: usize) -> Self {
        let token_rows: Vec<TokenRows> = tokens.iter().map(|token| table.token_rows(token)).collect();
        let by_band = collect_candidates(
            table,
            (tokens, &token_rows, from_band),
            |token| token,
            |row, row_no, start| (row.pass, start, row_no),
        );
        Self { by_band }
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum BandTable {
    Grammar,
    Branch,
}

impl BandTable {
    fn table(self) -> &'static Table {
        match self {
            BandTable::Grammar => grammar_table(),
            BandTable::Branch => branch_table(),
        }
    }

    fn reads_tree(self) -> bool {
        matches!(self, BandTable::Branch)
    }

    fn phase(self) -> Phase {
        match self {
            BandTable::Grammar => Phase::Repair,
            BandTable::Branch => Phase::Branch,
        }
    }
}

struct NearMissTrace {
    which: BandTable,
    recorded: usize,
}

impl NearMissTrace {
    fn matched(&mut self, row: &Row, line: &GrammarLine, start: usize) -> Option<Offsets> {
        if !pattern_trace::enabled() {
            return row.matches_gated(line, start);
        }
        match row.matches_stopped(line, start) {
            Ok(offsets) => Some(offsets),
            Err(stop) => {
                self.note(row, start, stop);
                None
            }
        }
    }

    fn note(&mut self, row: &Row, start: usize, stop: MatchStop) {
        let construction = row.slots.len() >= MIN_CONSTRUCTION_SLOTS && stop.passed_first_slot();
        if !construction || self.recorded >= MAX_NEAR_MISSES_PER_BAND {
            return;
        }
        self.recorded += 1;
        pattern_trace::record(|record| {
            record
                .phase(self.which.phase())
                .event("rewrite_miss")
                .text("table", self.which.into())
                .text("row", row.id)
                .number("at", start)
                .text("group", stop.group());
            match stop.slot() {
                Some(slot) => record.number("slot", slot),
                None => record.unavailable("slot"),
            };
            record.result(Outcome::Failed);
        });
    }
}

fn trace_rewrite(which: BandTable, row: &Row, offsets: &Offsets, edits: &[RowEdit]) {
    pattern_trace::record(|record| {
        let consumed = (0..row.slots.len())
            .map(|slot| slot_tokens(&row.slots, offsets, slot))
            .filter(|range| !range.is_empty())
            .map(|range| (range.start, range.end));
        let edited_as = |kind: EditKind| {
            edits.iter().filter(move |edit| edit.kind == kind).map(|edit| (edit.at, edit.at + 1))
        };
        record
            .phase(which.phase())
            .event("rewrite")
            .text("table", which.into())
            .text("row", row.id)
            .number("band", row.band)
            .number("pass", row.pass)
            .intervals("g", consumed)
            .intervals("edited", edited_as(EditKind::Edited))
            .intervals("blanked", edited_as(EditKind::Blanked))
            .intervals("kept", edited_as(EditKind::Kept))
            .text("reorder", if row.order.is_some() { "yes" } else { "no" })
            .result(Outcome::Selected);
    });
    if pattern_trace::enabled() {
        edits.iter().for_each(|edit| trace_edit(which, row, edit));
    }
}

fn trace_edit(which: BandTable, row: &Row, edit: &RowEdit) {
    pattern_trace::record(|record| {
        let kind = match edit.kind {
            EditKind::Kept => "kept",
            EditKind::Edited => "edited",
            EditKind::Blanked => "blanked",
        };
        record
            .phase(which.phase())
            .event("rewrite_edit")
            .text("row", row.id)
            .interval("g", edit.at, edit.at + 1)
            .text("edit", kind);
        record_token(record, &edit.token, &OUTPUT_TOKEN_KEYS);
        record.text("mark", edit.token.mark.retag.map_or("-", <&str>::from));
    });
}

pub fn grammar_band(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    (which, band): (BandTable, usize),
    candidates: &mut Option<GrammarCandidates>,
    cache: &mut BranchTreeCache,
) {
    let table = which.table();
    if table.bands[band] == 0 {
        return;
    }
    debug_assert_eq!(tokens.len(), document.tokens.len());
    let candidates_now =
        candidates.get_or_insert_with(|| GrammarCandidates::collect(table, tokens, band));
    if !candidates_now.by_band.holds(band) {
        return;
    }
    let mut found: Vec<GrammarCandidate> = candidates_now.by_band.band(band).collect();
    found.sort_unstable();
    let mut next = 0;
    let mut near_misses = NearMissTrace { which, recorded: 0 };
    loop {
        let matched = {
            let tree = which.reads_tree().then_some(BranchTreeView { cache: &*cache, tokens, document, dictionary });
            let line = GrammarLine { line: DocumentLine::slotted(document, tokens), dictionary, tree };
            next_grammar_match(table, &line, &found, (&mut next, &mut near_misses))
        };
        let Some(GrammarMatch { key, offsets, edits }) = matched else { break };
        let (_, start, row_no) = key;
        let row = &table.rows[usize::from(row_no)];
        log_rewrite(<&str>::from(which), row, start);
        trace_rewrite(which, row, &offsets, &edits);
        tokens.apply_row(edits);
        if let Some(order) = &row.order {
            reorder(tokens, &row.slots, &offsets, order);
        }
        *candidates = None;
        cache.clear();
        let mut rebuilt = grammar_candidates(tokens, table, band);
        rebuilt.retain(|&candidate| candidate > key);
        found = rebuilt;
        next = 0;
    }
}

struct GrammarMatch {
    key: GrammarCandidate,
    offsets: Offsets,
    edits: Vec<RowEdit>,
}

fn next_grammar_match(
    table: &Table,
    line: &GrammarLine,
    found: &[GrammarCandidate],
    (next, near_misses): (&mut usize, &mut NearMissTrace),
) -> Option<GrammarMatch> {
    while *next < found.len() {
        let key @ (_, start, row_no) = found[*next];
        *next += 1;
        let row = &table.rows[usize::from(row_no)];
        let Some(offsets) = near_misses.matched(row, line, start) else { continue };
        let edits = grammar_edits(row, line, &offsets);
        if !edits.is_empty() || row.order.is_some() {
            return Some(GrammarMatch { key, offsets, edits });
        }
    }
    None
}

fn grammar_edits(row: &Row, line: &GrammarLine, offsets: &Offsets) -> Vec<RowEdit> {
    let mut edits = Vec::new();
    for (slot, slot_act) in row.acts.iter().enumerate() {
        let Some(slot_act) = slot_act else { continue };
        let range = slot_tokens(&row.slots, offsets, slot);
        if range.is_empty() {
            continue;
        }
        let origin = slot_act.reads_origin.then(|| Origin::new(line, row, offsets, slot));
        for at in range {
            let Some(act) = slot_act.pick((row, line), offsets, (slot, at)) else { continue };
            let token = act_token(act, line.token(at), origin.as_ref());
            edits.push(RowEdit { at, kind: edit_kind(act, &token), token });
        }
    }
    edits
}

fn grammar_candidates(
    tokens: &SlottedTokens,
    table: &Table,
    band: usize,
) -> Vec<(usize, usize, u16)> {
    let mut found: Vec<(usize, usize, u16)> = Vec::new();
    let token_at = |index: usize| &tokens[index];
    for (j, token) in tokens.iter().enumerate() {
        for &RowVisit { row: row_no, slot } in table.rows_in_band(&table.token_rows(token), band) {
            let row = &table.rows[usize::from(row_no)];
            let Some(start) = j.checked_sub(usize::from(slot)) else { continue };
            if row.pos_gate_passes_at(tokens.len(), start, &token_at) {
                found.push((row.pass, start, row_no));
            }
        }
    }
    found.sort_unstable();
    found
}

fn reorder(tokens: &mut SlottedTokens, slots: &[Slot], offsets: &Offsets, order: &OrderSpec) {
    let spans: Vec<Range<usize>> =
        (order.from..=order.to).map(|slot| slot_tokens(slots, offsets, slot)).collect();
    let Some(first) = spans.iter().filter(|span| !span.is_empty())
        .map(|span| span.start).min() else { return };
    let taken_from: Vec<usize> = order.perm.iter()
        .flat_map(|&slot| spans[slot - order.from].clone()).collect();
    tokens.reorder_from(first, &taken_from);
}
