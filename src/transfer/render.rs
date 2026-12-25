use super::*;
use jk_trans_core::transfer::tracked_text::{EditSink, Producer, RewriteStage, SiteId, TrackedText};
use std::cell::OnceCell;

mod absence;
mod chain_particle;
mod chain_render;
mod dative;
mod dialogue;
mod geot;
mod mark_join;
mod matter;
mod node_probe;
mod particle_suffix;
mod record;
mod renderer;
mod renderer_facts;
mod repeated_word;
mod say_ka;
mod sentence_suffix;
mod spelled;

use crate::transfer::context::punct::{
    COMMA_MARKS, SENTENCE_END_MARKS, SENTENCE_END_MARKS_NO_ELLIPSIS, TEXT_SENTENCE_END_MARKS,
    is_dialogue_elongation,
};
use absence::*;
use chain_particle::*;
use dative::*;
use dialogue::*;
use geot::*;
use mark_join::*;
use matter::*;
use node_probe::*;
use particle_suffix::*;
use repeated_word::*;
use say_ka::*;
use spelled::*;

pub(super) use dialogue::is_spoken_register_line;
pub(super) use record::{RenderRecording, render_plan_recording_cover};
pub(super) use renderer::check_refusing_nouns;
pub(super) use sentence_suffix::SentenceSuffixFacts;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Previous {
    None,
    Word,
    Punctuation { opening: bool },
    Whitespace,
}

pub(super) fn render_plan(
    plan: TransferPlan,
    line: Line,
    options: &Options,
    expected_residuals: &[std::ops::Range<usize>],
    trace_segments: Option<TracedSegments>,
    chain_trace_lines: Vec<String>,
    census: Census,
) -> Translation {
    let recording = RenderRecording {
        expected_residuals,
        trace_segments,
        chain_trace_lines,
        census,
        records_cover: false,
    };
    render_plan_recording_cover(plan, line, options, recording).0
}

struct PlanRenderer<'a> {
    text: TrackedText,
    previous: Previous,
    options: &'a Options,
    origins: Origins<'a>,
    sentence_suffix_facts: OnceCell<SentenceSuffixFacts>,
    dialogue: bool,
    polite_sentence: bool,
    spoken_line: bool,
    particle_after_ellipsis: bool,
    sokuon_stands_alone: bool,
    suppress_next_space: bool,
    start_shift: isize,
    late_drops: punct::LateDrops,
    retro_mark: Option<String>,
    transliterated_node: bool,
    kana_tail_active: bool,
    node_number: u32,
    part_reads: Vec<(u32, std::sync::Arc<str>)>,
    pending_stutters: Vec<PendingStutter>,
    tokens: &'a [Token],
    node_span: (usize, usize),
    sentence_seal: SentenceSeal,
    genmiss: Vec<String>,
    generator_misses: usize,
    mark_join: MarkJoin,
    genitive_end: Option<usize>,
    genitive_is_noun_end: bool,
    long_marks: usize,
    loanword_dots: usize,
    gap_start: Option<usize>,
    deferred_insert_end: usize,
}

struct PendingStutter {
    position: usize,
    repeat_count: usize,
    fallback: Option<String>,
    literal: bool,
}
