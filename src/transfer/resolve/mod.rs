mod detached_particle;
pub(crate) mod function_passes;
mod lone_kana;
mod node_facts;
mod orphan_particle;
mod residual_cover;
mod residual_function;
mod residual_predicate;
mod sino_last;
mod sino_name_context;
mod span;

use span::{adjoins, last_token, nodes_abut, run_token_span, token_end, token_start};

use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::context::punct::SENTENCE_END_MARKS_NO_ELLIPSIS;
use std::cell::RefCell;
use std::ops::Range;

use super::grammar::nominal_chain::{WordKind, default_word};
use super::planner::{LineFacts, UnknownEntry};
use super::punct::{self, PunctDrop, PunctReason};
use super::reading::{CoverSource, ReadingLedger};
use super::line::Line as DocumentLine;
use super::{NodeTag, PlanNode, PlanNodeKind, sentence_idiom};
use crate::dictionary::Dictionary;
use jk_trans_rules_ir::char_class::is_hiragana;

pub(super) struct ResolveCx<'a> {
    pub line: DocumentLine<'a>,
    pub line_cues: &'a super::grammar::LineCues,
    pub dictionary: &'a Dictionary,
    pub punct_planned: RefCell<Vec<PunctDrop>>,
    pub merged_facts: &'a LineFacts<'a>,
}

impl<'a> ResolveCx<'a> {
    pub(super) fn merged_facts(&self) -> &LineFacts<'a> {
        self.merged_facts
    }

    pub(super) fn plan_punct_drops(&self, text: &str, reason: PunctReason) {
        self.punct_planned.borrow_mut().extend(punct::planned_drops(text, reason));
    }

    pub(super) fn cover_run(&self, nodes: &[PlanNode], from: usize, len: usize) -> Range<usize> {
        sentence_idiom::one_token_run(&nodes[from..from + len])
            .filter(|tokens| self.line.run_is_boundary_free(tokens.clone()))
            .expect("a cover run is consecutive one-token nodes without a boundary event")
    }
}

enum LineRun {
    InPlace(fn(&ResolveCx, &mut [PlanNode])),
    Resizing(fn(&ResolveCx, &mut Vec<PlanNode>)),
}

impl LineRun {
    fn apply(&self, cx: &ResolveCx, nodes: &mut Vec<PlanNode>) {
        match self {
            Self::InPlace(run) => run(cx, nodes),
            Self::Resizing(run) => run(cx, nodes),
        }
    }
}

use LineRun::{InPlace, Resizing};

struct Pass {
    run: LineRun,
    cover: Option<CoverSource>,
}

struct Line {
    gate: Option<fn(&ResolveCx, &[PlanNode]) -> bool>,
    passes: &'static [Pass],
}

const LINES: &[Line] = &[
    Line {
        gate: Some(lone_kana::has_kana_unknown),
        passes: &[
            Pass { run: Resizing(lone_kana::apply_sole_function), cover: None },
            Pass { run: InPlace(lone_kana::apply_call_before_word), cover: None },
            Pass { run: Resizing(lone_kana::apply), cover: None },
            Pass { run: Resizing(lone_kana::attach_to_sound), cover: None },
            Pass { run: Resizing(lone_kana::apply_sound_start), cover: None },
            Pass { run: Resizing(lone_kana::apply_head_stutter), cover: None },
        ],
    },
    Line {
        gate: None,
        passes: &[
            Pass {
                run: InPlace(function_passes::apply_quote_head),
                cover: Some(CoverSource::QuoteHead),
            },
            Pass {
                run: InPlace(function_passes::apply_lone_function),
                cover: Some(CoverSource::LoneFunction),
            },
            Pass {
                run: InPlace(function_passes::apply_orphan_tail),
                cover: Some(CoverSource::OrphanTail),
            },
            Pass {
                run: InPlace(orphan_particle::apply_early),
                cover: Some(CoverSource::OrphanParticle),
            },
            Pass {
                run: InPlace(orphan_particle::apply),
                cover: Some(CoverSource::OrphanParticleTable),
            },
        ],
    },
    Line { gate: None, passes: &[Pass { run: InPlace(sino_last::apply), cover: None }] },
    Line {
        gate: None,
        passes: &[
            Pass { run: Resizing(residual_function::reparse), cover: None },
            Pass { run: InPlace(residual_function::apply), cover: None },
            Pass {
                run: Resizing(residual_function::apply_orphan_dake),
                cover: Some(CoverSource::OrphanDake),
            },
            Pass {
                run: Resizing(residual_predicate::apply),
                cover: Some(CoverSource::ResidualPredicate),
            },
            Pass { run: InPlace(residual_function::apply_quote), cover: Some(CoverSource::Quote) },
            Pass {
                run: InPlace(residual_function::apply_quote_list),
                cover: Some(CoverSource::QuoteList),
            },
        ],
    },
    Line {
        gate: None,
        passes: &[Pass { run: InPlace(lone_kana::apply_unseparated_stutter), cover: None }],
    },
];

pub(super) fn run(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, unknown: &mut [UnknownEntry], reading: &mut ReadingLedger) {
    let mut before = failing(nodes);
    let mut index = 0;
    while index < nodes.len() {
        detached_particle::apply_at(cx, nodes, index);
        index += 1;
    }
    retire(unknown, &advance(&mut before, nodes));
    for line in LINES {
        if line.gate.is_some_and(|gate| !gate(cx, nodes)) {
            continue;
        }
        for pass in line.passes {
            pass.run.apply(cx, nodes);
            let gone = advance(&mut before, nodes);
            if let Some(source) = pass.cover {
                for failed in &gone {
                    reading.record(source, failed.start, &failed.surface);
                }
            }
            retire(unknown, &gone);
        }
    }
    unread_markers(cx, nodes, reading);
    kana_guess_markers(cx, nodes, reading);
}

fn advance(before: &mut Vec<Failed>, nodes: &[PlanNode]) -> Vec<Failed> {
    if failing_entries(nodes).eq(before.iter().map(|item| (item.start, item.end, item.surface.as_str()))) {
        return Vec::new();
    }
    let gone = consumed(before, nodes);
    *before = failing(nodes);
    gone
}

pub(super) fn cover(cx: &ResolveCx, nodes: &mut Vec<PlanNode>, unknown: &mut [UnknownEntry]) -> usize {
    let before = failing(nodes);
    residual_cover::apply(cx, nodes);
    let gone = consumed(&before, nodes);
    retire(unknown, &gone);
    gone.iter().map(|failed| failed.surface.chars().count()).sum()
}


fn unread_markers(cx: &ResolveCx, nodes: &[PlanNode], reading: &mut ReadingLedger) {
    let mut sentence_start = true;
    for node in nodes {
        let at_start = sentence_start;
        match node.kind() {
            kind if kind.is_blank() => {}
            PlanNodeKind::Punctuation { text, opening, .. } => {
                sentence_start = *opening
                    || text.chars().any(|c| SENTENCE_END_MARKS_NO_ELLIPSIS.contains(&c));
            }
            _ => sentence_start = false,
        }
        if at_start {
            continue;
        }
        if !is_transliterated(node) {
            continue;
        }
        let Some((start, end)) = sentence_idiom::occupied_span(node) else {
            continue;
        };
        for (offset, token) in cx.line.tokens()[start..end].iter().enumerate() {
            if token.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(token, SemClass::TaNaiNuLemma) {
                reading.record(CoverSource::UnreadAuxiliary, start + offset, &token.surface);
            }
        }
    }
}

fn is_transliterated(node: &PlanNode) -> bool {
    node.rule_id() == "lex.kana_transliterate"
        || node.tag() == NodeTag::KanaTransliterate
        || matches!(node.kind(), PlanNodeKind::Nominal(chain)
            if chain.words.iter().any(|word| word.kind == WordKind::KanaTransliterate))
}

const MIN_GUESSED_KANA_CHARS: usize = 2;

fn is_hiragana_surface(surface: &str) -> bool {
    surface.chars().all(|c| is_hiragana(c) || c == 'ー') && surface.chars().any(|c| c != 'ー')
}

fn is_guessed_function_token(token: &Token) -> bool {
    is_hiragana_surface(&token.surface)
        && (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
        && token.mark.stutter.is_none()
        && !token.mark.stutter_filler
        && !token.mark.kana_name
}

fn guessed_kana_tokens(cx: &ResolveCx, node: &PlanNode, (start, end): (usize, usize)) -> Vec<usize> {
    let tokens = cx.line.tokens();
    if matches!(node.kind(), PlanNodeKind::Word { .. }) {
        let whole_node = (start..end).all(|at| is_guessed_function_token(&tokens[at]));
        return if whole_node { (start..end).collect() } else { Vec::new() };
    }
    (start..end)
        .filter(|&at| is_guessed_function_token(&tokens[at]))
        .filter(|&at| default_word(cx.dictionary, &tokens[at]).kind == WordKind::KanaTransliterate)
        .collect()
}

fn is_phrase_break(token: Option<&Token>) -> bool {
    token.is_none_or(|token| token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::WHITESPACE))
}

fn is_standalone_utterance(tokens: &[Token], (start, end): (usize, usize)) -> bool {
    let previous = start.checked_sub(1).and_then(|at| tokens.get(at));
    is_phrase_break(previous) && is_phrase_break(tokens.get(end))
}

fn kana_guess_markers(cx: &ResolveCx, nodes: &[PlanNode], reading: &mut ReadingLedger) {
    for node in nodes.iter().filter(|node| is_transliterated(node)) {
        let Some(span) = sentence_idiom::occupied_span(node) else {
            continue;
        };
        if is_standalone_utterance(cx.line.tokens(), span) {
            continue;
        }
        let guessed = guessed_kana_tokens(cx, node, span);
        let surface: String = guessed.iter().map(|&at| cx.line.tokens()[at].surface.as_ref()).collect();
        if let Some(&first) = guessed.first()
            && surface.chars().count() >= MIN_GUESSED_KANA_CHARS
        {
            reading.record(CoverSource::KanaGuess, first, &surface);
        }
    }
}

pub(super) struct Failed {
    start: usize,
    end: usize,
    surface: String,
}

fn failing_surfaces(node: &PlanNode) -> impl Iterator<Item = &str> {
    let word = node.unknown_word_text();
    let chain_words = match node.kind() {
        PlanNodeKind::Nominal(chain) => Some(chain.words.iter().filter(|word| word.unknown).map(|word| word.korean.as_str())),
        _ => None,
    };
    word.into_iter().chain(chain_words.into_iter().flatten())
}

fn failing_entries(nodes: &[PlanNode]) -> impl Iterator<Item = (usize, usize, &str)> {
    nodes
        .iter()
        .filter_map(|node| sentence_idiom::occupied_span(node).map(|(start, end)| (node, start, end)))
        .flat_map(|(node, start, end)| failing_surfaces(node).map(move |surface| (start, end, surface)))
}

pub(super) fn failing(nodes: &[PlanNode]) -> Vec<Failed> {
    failing_entries(nodes)
        .map(|(start, end, surface)| Failed { start, end, surface: surface.to_owned() })
        .collect()
}

pub(super) fn consumed(before: &[Failed], nodes: &[PlanNode]) -> Vec<Failed> {
    if before.is_empty() {
        return Vec::new();
    }
    before
        .iter()
        .filter(|item| !failing_entries(nodes).any(|(start, _, surface)| start == item.start && surface == item.surface))
        .map(|item| Failed { start: item.start, end: item.end, surface: item.surface.clone() })
        .collect()
}

pub(super) fn retire(unknown: &mut [UnknownEntry], gone: &[Failed]) {
    for failed in gone {
        for entry in unknown.iter_mut() {
            if entry.surface == failed.surface && (failed.start..failed.end).contains(&entry.start) {
                entry.resolved = true;
            }
        }
    }
}
