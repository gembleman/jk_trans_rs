use super::super::token_repair::elongation_base;
use super::*;
use crate::analysis::elongation::{PROLONGED_SOUND_MARK, is_elongation_mark};
use crate::transfer::rule_fault;
use jk_trans_rules_ir::span_math::{TokenRange, ordered_disjoint};
use jk_trans_text::kana_char::is_long_mark;

struct Found {
    first: usize,
    span: u32,
    row: u16,
    offsets: Offsets,
}

struct Replace {
    from: usize,
    to: usize,
    new: Vec<NormalizedToken>,
}

fn replaces_fit(replaces: &[Replace], floor: usize, len: usize) -> bool {
    let ranges: Option<Vec<TokenRange>> = replaces
        .iter()
        .map(|replace| TokenRange::new(replace.from, replace.to + 1, len))
        .collect();
    ranges.is_some_and(|ranges| ordered_disjoint(&ranges, floor))
}

fn analysis_replaces(
    row: &Row,
    offsets: &Offsets,
    tokens: &[NormalizedToken],
) -> Option<Vec<Replace>> {
    let mut replaces = Vec::new();
    for (slot, slot_act) in row.acts.iter().enumerate() {
        let Some(slot_act) = slot_act else { continue };
        for at in slot_tokens(&row.slots, offsets, slot) {
            let Some(act) = slot_act.pick((row, tokens), offsets, (slot, at)) else { continue };
            replaces.push(analysis_replace(row, (slot_act, act), slot, at, offsets, tokens)?);
        }
    }
    Some(replaces)
}

fn touching_run(tokens: &[NormalizedToken], first: usize, last: usize) -> bool {
    (first + 1..=last).all(|index| At::new(tokens, index).is_some_and(|at| at.adjacent()))
}

fn absorbs_negation(tokens: &[NormalizedToken], first: usize, last: usize) -> bool {
    let context = first.saturating_sub(ledger::NEGATION_CONTEXT_PIECES);
    let pieces: Vec<Token> = tokens[context..=last].iter().map(|piece| piece.token.clone()).collect();
    ledger::merged_negation(&pieces, first - context..pieces.len())
}

fn last_consumed(row: &Row, offsets: &Offsets, first: usize, last: usize) -> usize {
    (first..=last)
        .rev()
        .map(|slot| slot_tokens(&row.slots, offsets, slot))
        .find(|tokens| !tokens.is_empty())
        .map(|tokens| tokens.end - 1)
        .expect("the first slot of a merge consumes one token")
}

fn tail_stretch(tail: &Token) -> Option<&str> {
    if !tail.mark.elongated {
        return None;
    }
    let base = elongation_base(&tail.surface)?;
    tail.surface.strip_prefix(base.as_str())
}

fn restore_tail_stretch(token: &mut Token, tail: &Token, covered: &Range<usize>) {
    let Some(stretch) = tail_stretch(tail) else { return };
    if token.surface.len() < covered.len() && token.surface.len() + stretch.len() == covered.len() {
        let restored = format!("{}{stretch}", &*token.surface);
        token.surface = restored.into();
    }
}

fn mark_merged_tail_long_mark(token: &mut Token, tail: &Token) {
    let Some(stretch) = tail_stretch(tail) else { return };
    token.mark.long_mark |=
        !token.mark.elongated && stretch.contains(PROLONGED_SOUND_MARK) && token.surface.ends_with(stretch);
}

fn source_text(pieces: &[NormalizedToken], covered: &Range<usize>) -> Option<String> {
    let text: String = pieces.iter().map(|piece| piece.token.surface.as_ref()).collect();
    (text.len() == covered.len()).then_some(text)
}

fn drawn_len(source: &str, word: &str) -> Option<usize> {
    let mut letters = word.chars().peekable();
    let mut taken = 0;
    for letter in source.chars() {
        let drawn_out = match letters.peek() {
            Some(&next) if next == letter => {
                letters.next();
                true
            }
            Some(_) => taken > 0 && is_elongation_mark(letter),
            None => is_long_mark(letter),
        };
        if !drawn_out {
            break;
        }
        taken += letter.len_utf8();
    }
    letters.next().is_none().then_some(taken)
}

fn respell_as_drawn(token: &mut Token, source: Option<&str>) {
    let Some(source) = source else { return };
    if token.surface.as_ref() != source && drawn_len(source, &token.surface) == Some(source.len()) {
        token.surface = source.into();
    }
}

fn joined_readings(pieces: &[NormalizedToken], reading: fn(&Token) -> &str) -> String {
    let readings: Vec<&str> = pieces.iter().map(|piece| reading(&piece.token)).collect();
    if readings.contains(&"") { String::new() } else { readings.concat() }
}

fn analysis_replace(
    row: &Row,
    (slot_act, act): (&SlotAct, &Act),
    slot: usize,
    at: usize,
    offsets: &Offsets,
    tokens: &[NormalizedToken],
) -> Option<Replace> {
    let view = &tokens[at];
    let origin = slot_act.reads_origin.then(|| Origin::new(tokens, row, offsets, slot));
    let origin = origin.as_ref();
    let (to, new) = match act {
        Act::Edit(edit) => {
            let mut token = apply_edit(&view.token, None, None, edit, origin);
            restore_tail_stretch(&mut token, &view.token, &view.source_range);
            let source = source_text(&tokens[at..=at], &view.source_range);
            respell_as_drawn(&mut token, source.as_deref());
            (at, vec![NormalizedToken { token, source_range: view.source_range.clone() }])
        }
        Act::Merge { last, edit } => {
            let to = last_consumed(row, offsets, slot, *last);
            if !touching_run(tokens, at, to) {
                return None;
            }
            let joined: String = tokens[at..=to].iter().map(|t| t.token.surface.as_ref()).collect();
            let kana: String = if edit.joins_kana {
                tokens[at..=to].iter().map(|t| t.token.kana.as_ref()).collect()
            } else {
                String::new()
            };
            let pieces = &tokens[at..=to];
            let lemma_bases: String =
                pieces.iter().map(|piece| piece.token.lemma.untagged_without_gloss()).collect();
            let surface_reading = joined_readings(pieces, |token| token.kana.as_ref());
            let lemma_reading = joined_readings(pieces, |token| token.lemma_kana.as_ref());
            let merged = MergedText {
                surface: &joined,
                kana: &kana,
                lemma_bases: &lemma_bases,
                surface_reading: &surface_reading,
                lemma_reading: &lemma_reading,
            };
            let mut token =
                apply_edit(&view.token, Some(&tokens[to].token), Some(merged), edit, origin);
            token.mark.absorbed_negation = absorbs_negation(tokens, at, to);
            let (tail, marks) = (&tokens[to].token, &edit.plan.marks);
            token.mark.elongated = marks.elongated_after(tail.mark.elongated, tail, &token);
            let covered = view.source_range.start..tokens[to].source_range.end;
            restore_tail_stretch(&mut token, tail, &covered);
            respell_as_drawn(&mut token, source_text(pieces, &covered).as_deref());
            mark_merged_tail_long_mark(&mut token, tail);
            (to, vec![NormalizedToken { token, source_range: covered }])
        }
        Act::Split { last, pieces } => {
            let to = offsets[*last] as usize;
            if !touching_run(tokens, at, to) {
                return None;
            }
            let range = &(view.source_range.start..tokens[to].source_range.end);
            let written: String = pieces
                .iter()
                .filter_map(|edit| match &edit.surface {
                    Text::Read(cut) => Some(eval_read(cut, &ActionRead { surface: "", kana: "", origin })),
                    Text::Keep => None,
                })
                .collect();
            let source = source_text(&tokens[at..=to], range).filter(|text| *text != written);
            let source_from = |start: usize| source.as_ref().map(|text| &text[start - range.start..]);
            let mut start = range.start;
            let mut new = Vec::with_capacity(pieces.len());
            for (index, edit) in pieces.iter().enumerate() {
                let end = match (index + 1 == pieces.len(), &edit.surface) {
                    (true, _) => range.end,
                    (false, Text::Read(cut)) => {
                        let word = eval_read(cut, &ActionRead { surface: "", kana: "", origin });
                        start + source_from(start).and_then(|rest| drawn_len(rest, &word)).unwrap_or(word.len())
                    }
                    (false, Text::Keep) => unreachable!("the surface of a split piece is written as letters"),
                };
                if end <= start || end > range.end {
                    return None;
                }
                let mut token = apply_edit(&view.token, None, None, edit, origin);
                let (tail, marks) = (&tokens[to].token, &edit.plan.marks);
                let tail_stretch = tail.mark.elongated && end == range.end;
                token.mark.elongated = marks.elongated_after(tail_stretch, tail, &token);
                if end == range.end {
                    restore_tail_stretch(&mut token, tail, &(start..end));
                }
                respell_as_drawn(&mut token, source_from(start).and_then(|rest| rest.get(..end - start)));
                new.push(NormalizedToken { token, source_range: start..end });
                start = end;
            }
            (to, new)
        }
        Act::Blank(_) | Act::Copy(_) | Act::Keep => {
            unreachable!("analysis stage tables do not use blank·copy·keep")
        }
    };
    Some(Replace { from: at, to, new })
}

type AnalysisCandidate = (u16, usize);

pub struct AnalysisCandidates {
    token_rows: Vec<TokenRows>,
    by_band: Option<BandCandidates<AnalysisCandidate>>,
}

impl AnalysisCandidates {
    fn of(table: &Table, tokens: &[NormalizedToken]) -> Self {
        let token_rows = tokens.iter().map(|view| table.token_rows(&view.token)).collect();
        Self { token_rows, by_band: None }
    }

    fn by_band(&mut self, table: &Table, tokens: &[NormalizedToken], from_band: usize) -> &BandCandidates<AnalysisCandidate> {
        self.by_band.get_or_insert_with(|| {
            let line = (tokens, &*self.token_rows, from_band);
            collect_candidates(table, line, |view| &view.token, |_, row_no, start| (row_no, start))
        })
    }
}

pub fn analysis_band(
    tokens: Vec<NormalizedToken>,
    band: usize,
    candidates: &mut Option<AnalysisCandidates>,
) -> Vec<NormalizedToken> {
    let table = analysis_table();
    if table.bands[band] == 0 {
        return tokens;
    }
    let candidates = candidates.get_or_insert_with(|| AnalysisCandidates::of(table, &tokens));
    let by_band = candidates.by_band(table, &tokens, band);
    let mut found: Vec<Found> = Vec::new();
    let mut try_row = |row_no: u16, start: usize| {
        let row = &table.rows[usize::from(row_no)];
        let Some(offsets) = row.matches_gated(tokens.as_slice(), start) else { return };
        let first = row
            .acts
            .iter()
            .enumerate()
            .find(|(slot, act)| act.is_some() && offsets[*slot] != NONE)
            .map(|(slot, _)| offsets[slot] as usize);
        if let Some(first) = first {
            found.push(Found { first, span: match_span(&offsets, start), row: row_no, offsets });
        }
    };
    for (row_no, start) in by_band.band(band) {
        try_row(row_no, start);
    }
    if found.is_empty() {
        return tokens;
    }
    let longest = band_plan::band_selection(Stage::Analysis, band).is_longest();
    found.sort_by_key(|f| (f.first, longest.then_some(Reverse(f.span)), f.row));
    let mut result = Vec::with_capacity(tokens.len() + 2);
    let mut result_rows = Vec::with_capacity(tokens.len() + 2);
    let token_rows = std::mem::take(&mut candidates.token_rows);
    let mut done = 0;
    for hit in &found {
        if hit.first < done {
            continue;
        }
        let row = &table.rows[usize::from(hit.row)];
        let Some(replaces) = analysis_replaces(row, &hit.offsets, &tokens) else { continue };
        if !replaces_fit(&replaces, done, tokens.len()) {
            rule_fault::record(row.id);
            continue;
        }
        candidates.by_band = None;
        log_rewrite("analysis", row, hit.first);
        for replace in replaces {
            result.extend_from_slice(&tokens[done..replace.from]);
            result_rows.extend_from_slice(&token_rows[done..replace.from]);
            result_rows.extend(replace.new.iter().map(|view| table.token_rows(&view.token)));
            result.extend(replace.new);
            done = replace.to + 1;
        }
    }
    result.extend_from_slice(&tokens[done..]);
    result_rows.extend_from_slice(&token_rows[done..]);
    candidates.token_rows = result_rows;
    result
}
