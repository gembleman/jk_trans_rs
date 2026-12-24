use super::*;
use std::sync::OnceLock;
use crate::transfer::context::facts_native_u7::merge_frame_cond;
use crate::transfer::context::TreeFreeEnv;
use crate::transfer::grammar::predicate_chain::construction_frame::{
    frame_confirm, frame_select, host_form_of, NOMINAL_HOST_SLOTS,
};
use crate::transfer::grammar::predicate_chain::interp::frame_ending;
use crate::transfer::grammar::sentence_cue_before;
use crate::transfer::table_eval::columns::{EnumIn, Marked, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup, expect_column};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval::word_gate::{PresentWords, RowNeeds, WordGate, WordGateBuilder};
use crate::transfer::table_eval::{self, Boundary, RealizationFailure, enum_name};
use crate::transfer::table_eval::static_tables::{
    CONSTRUCTION_FRAME_REF, CONSTRUCTION_MERGE_REF, ConstructionFrameRow, ConstructionMergeRow,
    ConstructionMergeRowIn,
};
use jk_trans_rules_ir::generate_schema::{
    HostForm, MergeRecord, MergeSlot, MergeStart, SchemaEnum, SegKind, SentenceCue,
};
use jk_trans_rules_ir::generate_schema::FrameSlot;
use jk_trans_rules_ir::span_math::back;
use jk_trans_rules_ir::table_ir::fixed::{Absorption, ConstructionRecord};
use crate::transfer::rule_fault;
use jk_trans_rules_ir::table_ref::col;

expect_column!(ConstructionMergeRow::RUN: col::PrefixTokens);

struct TableMerge {
    row: &'static str,
    segments: usize,
    record: Option<ConstructionRecord>,
    absorbs: Option<Absorption>,
}

fn segment_kind(kind: BunsetsuKind) -> SegKind {
    match kind {
        BunsetsuKind::Nominal => SegKind::Nominal,
        BunsetsuKind::Predicate => SegKind::Predicate,
        BunsetsuKind::Adverbial => SegKind::Adverbial,
        BunsetsuKind::Independent => SegKind::Independent,
        BunsetsuKind::Symbol => SegKind::Symbol,
    }
}

fn boundary_at(segments: &[Bunsetsu], host: usize, position: usize) -> Boundary {
    let mut boundary = Boundary::default();
    for (offset, segment) in segments[host..].iter().enumerate() {
        if segment.span.start > position {
            break;
        }
        boundary.content_end |= segment.content.end == position && segment.content.start < position;
        boundary.segment_end |= segment.span.end == position;
        if offset > 0 && segment.span.start == position && boundary.segment_start.is_none() {
            boundary.segment_start = Some(segment_kind(segment.kind));
        }
    }
    boundary
}

fn host_head_start(host: &Bunsetsu, tokens: &[Token]) -> usize {
    host.content.start + host.honorific_prefix_len(tokens)
}

fn start_position(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    start: MergeStart,
) -> Option<usize> {
    let host = &segments[at];
    let inside_host = |position: &usize| *position >= host.span.start;
    match start {
        MergeStart::HostContent => {
            (!host.content.is_empty()).then(|| host_head_start(host, tokens))
        }
        MergeStart::HostFunction => (!host.function.is_empty()).then_some(host.function.start),
        MergeStart::HostLast => host.span.end.checked_sub(1).filter(inside_host),
        MergeStart::HostLastTwo => host.span.end.checked_sub(2).filter(inside_host),
        MergeStart::NextFirst => segments.get(at + 1).map(|next| next.span.start),
    }
}

struct SlotStartRows {
    start: MergeStart,
    admitted: table_eval::Admitted<ConstructionMergeRow>,
}

const START_COUNT: usize = MergeStart::ALL.len();

const MERGE_KEY_COUNT: usize = MergeSlot::ALL.len() * START_COUNT;

const _: () = assert!(MERGE_KEY_COUNT <= u128::BITS as usize);

const PREDICATE_FRAME_SLOTS: [FrameSlot; 2] = [FrameSlot::Construction, FrameSlot::AfterAux];

const fn slot_start_key(slot: MergeSlot, start_index: usize) -> usize {
    slot as usize * START_COUNT + start_index
}

struct SegmentGate {
    words: WordGate,
    merge_needs: RowNeeds,
    frame_needs: RowNeeds,
    merge_reach_rows: Vec<(u128, Vec<usize>)>,
    predicate_frame_rows: Vec<usize>,
    nominal_frame_rows: Vec<usize>,
}

fn frame_rows_in(slots: [FrameSlot; 2]) -> Vec<usize> {
    table_eval::rows(CONSTRUCTION_FRAME_REF)
        .enumerate()
        .filter(|(_, row)| slots.into_iter().any(|slot| row.enums(ConstructionFrameRow::SLOT).allows(slot)))
        .map(|(row, _)| row)
        .collect()
}

impl SegmentGate {
    fn build() -> Self {
        let row_merges: Vec<u128> = table_eval::rows(CONSTRUCTION_MERGE_REF)
            .map(|row| {
                let mut merges = 0;
                for &slot in MergeSlot::ALL {
                    for (start_index, start) in MergeStart::ALL.iter().copied().enumerate() {
                        if admits(&row, slot, start) {
                            merges |= 1 << slot_start_key(slot, start_index);
                        }
                    }
                }
                merges
            })
            .collect();
        let mut rows_by_merges: Vec<(u128, Vec<usize>)> = Vec::new();
        for (row, &merges) in row_merges.iter().enumerate() {
            match rows_by_merges.iter_mut().find(|(known, _)| *known == merges) {
                Some((_, rows)) => rows.push(row),
                None => rows_by_merges.push((merges, vec![row])),
            }
        }
        let mut builder = WordGateBuilder::default();
        let merge_needs = builder.needs(CONSTRUCTION_MERGE_REF, ConstructionMergeRow::RUN);
        let frame_needs = builder.needs(CONSTRUCTION_FRAME_REF, ConstructionFrameRow::RUN);
        let merge_reach_rows = rows_by_merges
            .into_iter()
            .map(|(merges, rows)| (merges, merge_needs.least_demanding(rows)))
            .collect();
        let predicate_frame_rows = frame_needs.least_demanding(frame_rows_in(PREDICATE_FRAME_SLOTS));
        let nominal_frame_rows = frame_needs.least_demanding(frame_rows_in(NOMINAL_HOST_SLOTS));
        Self {
            words: builder.finish(),
            merge_needs,
            frame_needs,
            merge_reach_rows,
            predicate_frame_rows,
            nominal_frame_rows,
        }
    }
}

pub struct LineWords {
    gate: &'static SegmentGate,
    present: PresentWords,
    merge_limits: [u32; MERGE_KEY_COUNT],
    predicate_frame_limit: u32,
    nominal_frame_limit: u32,
    traced: bool,
}

impl LineWords {
    pub fn of(tokens: &[Token]) -> Self {
        static GATE: OnceLock<SegmentGate> = OnceLock::new();
        let gate = GATE.get_or_init(SegmentGate::build);
        let present = gate.words.present(tokens);
        let traced = pattern_trace::enabled();
        let reach = |needs: &RowNeeds, rows: &[usize]| {
            if traced { u32::MAX } else { needs.max_start_limit(rows, &present) }
        };
        let mut merge_limits = [0; MERGE_KEY_COUNT];
        for (merges, rows) in &gate.merge_reach_rows {
            let limit = reach(&gate.merge_needs, rows);
            let mut keys = if limit == 0 { 0 } else { *merges };
            while keys != 0 {
                let key = keys.trailing_zeros() as usize;
                merge_limits[key] = limit.max(merge_limits[key]);
                keys &= keys - 1;
            }
        }
        let predicate_frame_limit = reach(&gate.frame_needs, &gate.predicate_frame_rows);
        let nominal_frame_limit = reach(&gate.frame_needs, &gate.nominal_frame_rows);
        Self { gate, present, merge_limits, predicate_frame_limit, nominal_frame_limit, traced }
    }

    fn merge_limit(&self, slot: MergeSlot, start_index: usize) -> usize {
        self.merge_limits[slot_start_key(slot, start_index)] as usize
    }

    fn merge_rows_from(&self, from: usize) -> impl Fn(usize) -> bool + Copy + '_ {
        move |row| self.traced || self.gate.merge_needs.possible_from(row, &self.present, from)
    }

    fn frame_rows_from(&self, from: usize) -> impl Fn(usize) -> bool + Copy + '_ {
        move |row| self.traced || self.gate.frame_needs.possible_from(row, &self.present, from)
    }
}

fn admits(row: &table_eval::handle::Row<ConstructionMergeRow>, slot: MergeSlot, start: MergeStart) -> bool {
    row.enums(ConstructionMergeRow::SLOT).allows(slot) && row.enums(ConstructionMergeRow::START).allows(start)
}

fn slot_start_rows() -> &'static [SlotStartRows] {
    static ROWS: OnceLock<Vec<SlotStartRows>> = OnceLock::new();
    ROWS.get_or_init(|| {
        (0..MergeSlot::ALL.len() * START_COUNT)
            .map(|key| {
                let slot = MergeSlot::ALL[key / START_COUNT];
                let start = MergeStart::ALL[key % START_COUNT];
                let admitted = table_eval::admit(CONSTRUCTION_MERGE_REF, |row| admits(&row, slot, start));
                SlotStartRows { start, admitted }
            })
            .collect()
    })
}

fn slot_start_at(slot: MergeSlot, start_index: usize) -> &'static SlotStartRows {
    &slot_start_rows()[slot_start_key(slot, start_index)]
}

fn merge_from(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    keys: (MergeSlot, &SlotStartRows),
    first: usize,
    words: &LineWords,
) -> Option<TableMerge> {
    let Some(host_last) = segments[at].span.end.checked_sub(1).and_then(|last| tokens.get(last)) else {
        RealizationFailure::HostPos.record(Phase::Merge, "merge_from", |record| {
            record.number("segment", at).interval("g", segments[at].span.start, segments[at].span.end);
        });
        return None;
    };
    let boundary = |relative: usize| boundary_at(segments, at, first + relative);
    let cue = |relative: usize, sentence_cue: SentenceCue| {
        sentence_cue_before(tokens, first + relative, sentence_cue)
    };
    let (slot, start) = keys;
    let input = ConstructionMergeRowIn {
        slot: EnumIn::Value(slot),
        start: EnumIn::Value(start.start),
        run: Marked { tokens: TokensIn::of(&tokens[first..]), boundary: &boundary, cue: &cue },
        host: Some(host_last),
    };
    let possible = words.merge_rows_from(first);
    let lookup = table_eval::select_admitted(CONSTRUCTION_MERGE_REF, &input, &start.admitted, possible);
    let (row, consumed) = match lookup {
        ShapeLookup::Selected(Chosen { row, consumed }) => (row, consumed),
        ShapeLookup::NoCandidate => {
            RealizationFailure::NoCandidate.record(Phase::Merge, "merge_from", |record| {
                record.text("slot", enum_name(slot)).text("start", enum_name(start.start)).interval("g", first, first);
            });
            return None;
        }
        ShapeLookup::RequireRejected => {
            RealizationFailure::RequireRejected.record(Phase::Merge, "merge_from", |record| {
                record.text("slot", enum_name(slot)).text("start", enum_name(start.start)).interval("g", first, first);
            });
            return None;
        }
    };
    let merge = row.out();
    if merge.keeps() {
        pattern_trace::record(|record| {
            record
                .phase(Phase::Merge)
                .event("merge")
                .result(Outcome::Veto)
                .text("row", row.id())
                .text("slot", enum_name(slot))
                .interval("g", first, first + consumed);
        });
        return None;
    }
    let merged = usize::from(merge.segments);
    let run_end = first + consumed;
    let Some(last) = segments.get(at + merged) else {
        RealizationFailure::Boundary.record(Phase::Merge, "merge_from", |record| {
            record.text("row", row.id()).number("merged", merged).interval("g", first, run_end);
        });
        return None;
    };
    let within_last = run_end > last.span.start && run_end <= last.span.end;
    if !within_last {
        RealizationFailure::Boundary.record(Phase::Merge, "merge_from", |record| {
            record
                .text("row", row.id())
                .interval("g", first, run_end)
                .interval("last_segment", last.span.start, last.span.end);
        });
        return None;
    }
    pattern_trace::record(|record| {
        record
            .phase(Phase::Merge)
            .event("merge")
            .result(Outcome::Confirmed)
            .text("row", row.id())
            .text("slot", enum_name(slot))
            .number("segments", merged + 1)
            .interval("g", first, run_end);
    });
    Some(TableMerge { row: row.id(), segments: merged, record: merge.record, absorbs: merge.absorbs })
}

fn table_merge(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    slot: MergeSlot,
    words: &LineWords,
) -> Option<TableMerge> {
    MergeStart::ALL.iter().copied().enumerate().find_map(|(start_index, start)| {
        let limit = words.merge_limit(slot, start_index);
        if limit == 0 {
            return None;
        }
        let rows = slot_start_at(slot, start_index);
        let Some(first) = start_position(tokens, segments, at, start) else {
            RealizationFailure::HostPos.record(Phase::Merge, "table_merge", |record| {
                record.text("slot", enum_name(slot)).text("start", enum_name(start)).number("segment", at);
            });
            return None;
        };
        if first >= limit {
            return None;
        }
        merge_from(tokens, segments, at, (slot, rows), first, words)
    })
}

fn record_match(
    (row, record): (&'static str, ConstructionRecord),
    segments: &[Bunsetsu],
    at: usize,
    span_count: usize,
) -> Option<ConstructionMatch> {
    let host = &segments[at];
    let second = &segments[at + 1];
    let behind_host = || {
        let start = back(host.span.end, usize::from(record.host_width()), host.span.start);
        if start.is_none() {
            rule_fault::record(row);
        }
        start
    };
    let (op, tail) = match record {
        ConstructionRecord::Fixed(MergeRecord::CopulaEru) => {
            (ConstructionOp::CopulaEru, NormalizedSpan::new(behind_host()?, second.content.end))
        }
        ConstructionRecord::Fixed(MergeRecord::ShapedYouNi) => {
            (ConstructionOp::ShapedYouNi, second.content.clone())
        }
        ConstructionRecord::Fixed(MergeRecord::YamuWoEru) => {
            (ConstructionOp::YamuWoEru, NormalizedSpan::new(host.function.start, second.content.end))
        }
        ConstructionRecord::Fixed(MergeRecord::Zaru) => {
            (ConstructionOp::Zaru, NormalizedSpan::new(behind_host()?, second.content.end))
        }
        ConstructionRecord::CompoundTail(ending) => (
            ConstructionOp::CompoundTail(frame_ending(ending)),
            NormalizedSpan::new(behind_host()?, second.span.end),
        ),
    };
    Some(ConstructionMatch { len: span_count, tail, op, inner: None })
}

pub fn table_slot(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    slot: MergeSlot,
    words: &LineWords,
) -> Option<FoundMerge> {
    let merge = table_merge(tokens, segments, at, slot, words)?;
    let span_count = merge.segments + 1;
    let matched = match merge.record {
        Some(record) => Some(record_match((merge.row, record), segments, at, span_count)?),
        None => None,
    };
    Some(FoundMerge { len: span_count, construction: matched, frame: None, absorbs: merge.absorbs })
}

const FRAME_MERGE_MAX_SEGMENTS: usize = 3;

fn frame_run_reach(
    slot: FrameSlot,
    from_position: &[Token],
    admits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let partition = (ConstructionFrameRow::SLOT, slot);
    let key = ConstructionFrameRow::RUN;
    let table = CONSTRUCTION_FRAME_REF;
    table_eval::handle::first_token_run_reach(table, partition, key, from_position, admits)
}

fn frame_merge_at(
    env: &TreeFreeEnv,
    words: &LineWords,
    at: usize,
    position: usize,
    (slot, host_form): (FrameSlot, HostForm),
    prev: Option<&Token>,
    record_slots: &[FrameSlot],
) -> Option<(usize, NormalizedSpan, FrameMatch)> {
    let (tokens, segments) = (env.tokens, env.segments);
    let Some(from_position) = tokens.get(position..) else {
        RealizationFailure::HostPos.record(Phase::Merge, "frame_merge_at", |record| {
            record.text("slot", enum_name(slot)).number("position", position).number("tokens", tokens.len());
        });
        return None;
    };
    let admits = words.frame_rows_from(position);
    let Some(reach) = frame_run_reach(slot, from_position, admits) else {
        RealizationFailure::NoIndexKey.record(Phase::Merge, "frame_merge_at", |record| {
            record
                .text("slot", enum_name(slot))
                .text("host", enum_name(host_form))
                .interval("g", position, position + 1);
        });
        return None;
    };
    let host = &segments[at];
    let tracing = pattern_trace::enabled();
    (1..=FRAME_MERGE_MAX_SEGMENTS).find_map(|merged| {
        let last = segments.get(at + merged)?;
        if !tracing && position.saturating_add(reach) <= last.span.start {
            return None;
        }
        let follow = tokens.get(last.span.end);
        let run = tokens.get(position..last.span.end)?;
        let fact = |cond| merge_frame_cond(env, cond, at);
        let select = frame_select(slot, host_form, run, prev, follow, admits)?;
        let (row, _, consumed) = frame_confirm(&select, slot, host_form, run, prev, follow, &fact).ok()?;
        let run_end = position + consumed;
        let enters_last = run_end > last.span.start && run_end <= last.span.end;
        let merges = run_end > host.span.end && enters_last;
        if tracing && !merges {
            RealizationFailure::Boundary.record(Phase::Merge, "frame_merge_at", |record| {
                record
                    .text("row", row)
                    .number("merged", merged)
                    .interval("g", position, run_end)
                    .interval("host", host.span.start, host.span.end)
                    .interval("last_segment", last.span.start, last.span.end);
            });
        }
        merges.then(|| {
            let mut candidates = [None, None];
            for (place, record_slot) in record_slots.iter().enumerate() {
                let select = frame_select(*record_slot, host_form, run, prev, follow, admits);
                candidates[place] = select.map(|select| FrameCandidate { slot: *record_slot, select });
            }
            let record = FrameMatch {
                host_form,
                host: host.span.clone(),
                tail: NormalizedSpan::new(host.span.end, last.span.end),
                position,
                connector: position - function_start(host),
                candidates,
            };
            (merged, NormalizedSpan::new(position, run_end), record)
        })
    })
}

fn frame_head_record(
    tokens: &[Token],
    host: &Bunsetsu,
    span_count: usize,
    run: &NormalizedSpan,
) -> Option<ConstructionMatch> {
    let head = (run.start..run.end).find(|&index| !tokens[index].is(pos::AUX_VERB))?;
    let tail = NormalizedSpan::new(head, head + 1);
    (head >= host.span.end && tokens[head].is(pos::NOUN))
        .then(|| ConstructionMatch::own(span_count, tail, ConstructionOp::FrameHead))
}

fn is_compound_particle_verb(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> bool {
    at.checked_sub(1).is_some_and(|before| {
        segments[before].kind == BunsetsuKind::Nominal
            && compound_particle_merge_match(tokens, segments, before, context).is_some()
    })
}

fn function_start(host: &Bunsetsu) -> usize {
    if host.function.is_empty() { host.content.end } else { host.function.start }
}

pub fn nominal_frame_merge(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let host = &segments[at];
    let start = function_start(host);
    if start >= context.words.nominal_frame_limit as usize {
        return None;
    }
    let Some(function) = tokens.get(start..) else {
        RealizationFailure::HostPos.record(Phase::Merge, "nominal_frame_merge", |record| {
            record.number("start", start).number("tokens", tokens.len());
        });
        return None;
    };
    let (host_form, connector) = host_form_of(function);
    let position = start + connector;
    let prev = host.content(tokens).last();
    let env = TreeFreeEnv::new(tokens, context.origins, segments);
    NOMINAL_HOST_SLOTS
        .into_iter()
        .find_map(|slot| {
            let kind = (slot, host_form);
            frame_merge_at(&env, context.words, at, position, kind, prev, &NOMINAL_HOST_SLOTS)
        })
        .map(|(merged, _, record)| FoundMerge {
            len: merged + 1,
            construction: None,
            frame: Some(Box::new(record)),
            absorbs: None,
        })
}

pub fn frame_merge(
    tokens: &[Token],
    segments: &[Bunsetsu],
    at: usize,
    context: MergeContext,
) -> Option<FoundMerge> {
    let host = &segments[at];
    if host.kind != BunsetsuKind::Predicate {
        return None;
    }
    let compound_verb = || {
        let found = is_compound_particle_verb(tokens, segments, at, context);
        if found {
            RealizationFailure::GuardFailed.record(Phase::Merge, "frame_merge", |record| {
                record.number("segment", at).text("detail", "compound_particle_verb");
            });
        }
        found
    };
    let traced = pattern_trace::enabled();
    if traced && compound_verb() {
        return None;
    }
    let start = function_start(host);
    let limit = context.words.predicate_frame_limit as usize;
    if start >= limit {
        return None;
    }
    let env = TreeFreeEnv::new(tokens, context.origins, segments);
    (start..=host.span.end.min(limit - 1))
        .find_map(|position| {
            let slot = if position == start {
                FrameSlot::Construction
            } else {
                FrameSlot::AfterAux
            };
            let prev = position.checked_sub(1).and_then(|index| tokens.get(index));
            let kind = (slot, HostForm::Pred);
            frame_merge_at(&env, context.words, at, position, kind, prev, &[slot])
        })
        .filter(|_| traced || !compound_verb())
        .map(|(merged, run, record)| {
            let span_count = merged + 1;
            FoundMerge {
                len: span_count,
                construction: frame_head_record(tokens, host, span_count, &run),
                frame: Some(Box::new(record)),
                absorbs: None,
            }
        })
}
