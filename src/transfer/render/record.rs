use std::ops::Range;
use jk_trans_core::transfer::gloss_sites::{
    GlossNode, GlossSites, NodeShape, SiteRecord, SourcePiece, SourceSpan, TokenFact, origin_coords,
};
use jk_trans_lexicon::lex_record::gloss_sites_recording;
use jk_trans_core::transfer::joiners::close_joiner_gaps;
use jk_trans_core::transfer::tracked_text::SiteId;
use super::*;

pub(in crate::transfer) struct RenderRecording<'r> {
    pub(in crate::transfer) expected_residuals: &'r [Range<usize>],
    pub(in crate::transfer) trace_segments: Option<TracedSegments<'r>>,
    pub(in crate::transfer) chain_trace_lines: Vec<String>,
    pub(in crate::transfer) census: Census,
    pub(in crate::transfer) records_cover: bool,
}

pub(in crate::transfer) fn render_plan_recording_cover(
    plan: TransferPlan,
    line: Line,
    options: &Options,
    recording: RenderRecording<'_>,
) -> (Translation, Vec<RenderedNode>) {
    let RenderRecording {
        expected_residuals,
        trace_segments,
        chain_trace_lines,
        census,
        records_cover,
    } = recording;
    let mut plan = plan;
    assert!(
        plan_has_complete_coverage(&plan.nodes, line.tokens().len(), expected_residuals),
        "transfer plan coverage invariant violated"
    );
    let mut pass = RenderPass::new(&mut plan, line, options, trace_segments, records_cover);
    for (index, node) in plan.nodes.iter_mut().enumerate() {
        pass.render_node(index, node);
    }
    pass.finish(plan.unknown, plan.reading, chain_trace_lines, census)
}

fn opening_trace_lines(
    line: Line,
    options: &Options,
    trace_segments: Option<TracedSegments>,
) -> Vec<String> {
    let (tokens, document) = (line.tokens(), line.document());
    let mut trace_lines = Vec::new();
    if let Some(original) = &document.original {
        if options.trace {
            for rewrite in &document.rewrites {
                trace_lines.push(crate::rewrite::trace_line(original, &document.source, rewrite));
            }
        }
        if options.ledger {
            for rewrite in crate::rewrite::punct_violations(
                original,
                &document.source,
                &document.rewrites,
                &document.quote_sites,
            ) {
                let entry = crate::rewrite::trace_line_bare(original, &document.source, rewrite);
                trace_lines.push(entry.replacen("#rewrite", "#ledger rewrite-punct", 1));
            }
        }
    }
    if let Some(TracedSegments { segments, tree }) = trace_segments {
        let indexed = segments.iter().enumerate();
        for (index, bunsetsu) in indexed.filter(|(_, bunsetsu)| bunsetsu.event().is_none()) {
            let content = plan_span_surface(tokens, &bunsetsu.content);
            let function = plan_span_surface(tokens, &bunsetsu.function);
            trace_lines.push(format!(
                "#seg {} {} {content}|{function} {}",
                bunsetsu_kind_label(bunsetsu.kind),
                <&str>::from(bunsetsu.rule_id),
                tree.trace_suffix(index),
            ));
        }
    }
    trace_lines
}

fn spelled_ranges(document: &NormalizedDocument) -> Vec<Range<usize>> {
    document
        .rewrites
        .iter()
        .filter(|rewrite| rewrite.kind == crate::rewrite::SPELLED_KIND)
        .map(|rewrite| rewrite.analysis.clone())
        .collect()
}

fn node_number(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

struct LiteralNRestores {
    ends: Vec<usize>,
    next: usize,
    inserts: Vec<(usize, &'static str)>,
}

impl LiteralNRestores {
    fn of(document: &NormalizedDocument) -> Self {
        let ends = document
            .rewrites
            .iter()
            .filter(|rewrite| rewrite.kind == "literal-n")
            .map(|rewrite| rewrite.analysis.end)
            .collect();
        Self { ends, next: 0, inserts: Vec::new() }
    }

    fn restore_before(&mut self, source_range: Option<(usize, usize)>, before: usize, text: &str) {
        if self.next >= self.ends.len() {
            return;
        }
        let Some((node_start, node_end)) = source_range else {
            return;
        };
        let start_at = before.min(text.len());
        while self.next < self.ends.len() && self.ends[self.next] <= node_start {
            let leading_space = text.get(start_at..).is_some_and(|tail| tail.starts_with(' '));
            self.inserts.push(match (self.ends[self.next], leading_space) {
                (0, _) => (0, "n"),
                (_, true) => (start_at + 1, "n "),
                (_, false) if start_at == 0 => (0, "n "),
                (_, false) => (start_at, " n "),
            });
            self.next += 1;
        }
        while self.next < self.ends.len() && self.ends[self.next] < node_end {
            self.inserts.push((text.len(), " n"));
            self.next += 1;
        }
    }

    fn latest_insert(&self) -> usize {
        self.inserts.iter().map(|&(position, _)| position).max().unwrap_or(0)
    }

    fn restore_remaining(&mut self, text: &str) {
        for _ in self.next..self.ends.len() {
            self.inserts.push((text.len(), " n"));
        }
    }

    fn apply(mut self, text: &mut TrackedText, marked_ends: [&mut [usize]; 2]) {
        let [old_man_ends, genitive_ends] = marked_ends;
        self.inserts.sort_by_key(|&(position, _)| position);
        for &(position, mark) in self.inserts.iter().rev() {
            if text.is_char_boundary(position) {
                text.insert_str(position, mark, Producer::LiteralN);
                for end in old_man_ends.iter_mut().chain(genitive_ends.iter_mut()) {
                    if *end > position {
                        *end += mark.len();
                    }
                }
            }
        }
    }
}

struct NodeSite<'n> {
    index: usize,
    origin: &'n PlanOrigin,
    rule_id: &'static str,
    tag: NodeTag,
    by_cover: bool,
    joins_surname: bool,
    source_range: Option<(usize, usize)>,
    generator_missed: bool,
}

struct NodeNotes {
    facts: NodeFacts,
    trace_prefix: Option<(&'static str, (String, String))>,
    ir_body: Option<String>,
    ledger_inflection: Option<ledger::NodeInflection>,
    ledger_phrase_ops: Option<Vec<scope::Op>>,
}

struct NodeRecorder<'a> {
    line: Line<'a>,
    options: &'a Options,
    cover_sources: Vec<Option<CoverSource>>,
    fallbacks: Vec<node_state::FallbackSpan>,
    scopes: Vec<Option<scope::NodeScope>>,
    joins: Vec<Option<scope::Merged>>,
    op_spans: scope::OpSpans,
    phrase_decls: Vec<scope::PhraseDecl>,
    punct_on: bool,
    events_on: bool,
    records_cover: bool,
    trace_lines: Vec<String>,
    node_states: Vec<NodeState>,
    ledger_nodes: Vec<ledger::LedgerNode>,
    covered_nodes: Vec<RenderedNode>,
    punct_events: Vec<punct::PunctDrop>,
}

impl NodeRecorder<'_> {
    fn notes_for(
        &self,
        index: usize,
        node: &PlanNode,
        removed: Option<&BoundaryEvent>,
    ) -> NodeNotes {
        let options = self.options;
        let wanted = options.trace || (self.records_cover && node.by_cover());
        let trace_prefix =
            wanted.then(|| (node.rule_id(), plan_node_trace_prefix(self.line, node, removed)));
        let ir_body = options.trace.then(|| super::ir::trace_body(node.kind())).flatten();
        let ledger_inflection = options
            .ledger
            .then(|| ledger::node_inflection(node.kind()))
            .flatten();
        let ledger_phrase_ops = options
            .ledger
            .then(|| scope::phrase_row_ops(index, &self.phrase_decls))
            .flatten();
        NodeNotes {
            facts: NodeFacts::of(node),
            trace_prefix,
            ir_body,
            ledger_inflection,
            ledger_phrase_ops,
        }
    }

    fn record(&mut self, site: &NodeSite, notes: NodeNotes, output: &str, genmiss: &mut Vec<String>) {
        self.record_state(site, &notes.facts, output);
        self.record_trace(site, notes.trace_prefix, notes.ir_body, output, genmiss);
        if self.events_on {
            punct::node_absorbed(
                self.line.tokens(),
                site.origin,
                output,
                site.joins_surname,
                &mut self.punct_events,
            );
        }
        if self.options.ledger {
            ledger::record_node(
                &mut self.ledger_nodes,
                site.origin,
                (site.rule_id, site.tag),
                site.joins_surname,
                output,
                notes.ledger_inflection,
                notes.ledger_phrase_ops,
            );
        }
    }

    fn record_state(&mut self, site: &NodeSite, facts: &NodeFacts, output: &str) {
        let tokens = self.line.tokens();
        if let PlanOrigin::Tokens(span) = site.origin
            && span.start < span.end
            && let Some(source) = site.source_range
        {
            let shown_japanese = crate::analysis::count_japanese_chars(output) > 0;
            let status = node_status(shown_japanese, self.cover_sources[site.index], || {
                facts.failure(
                    site.generator_missed,
                    fallback_failure_at(&self.fallbacks, span.start),
                    || fail_reason::analysis_suspect(tokens, span),
                )
            });
            let token_span = (span.start, span.end);
            let content = facts.content;
            let mark = (self.options.node_marks && content && !matches!(status, NodeStatus::Unread(_)))
                .then(|| facts.mark(tokens, span))
                .flatten();
            self.node_states.push(NodeState {
                index: site.index,
                tokens: token_span,
                source,
                status,
                content,
                shown_japanese,
                mark,
            });
        }
    }

    fn record_trace(
        &mut self,
        site: &NodeSite,
        trace_prefix: Option<(&'static str, (String, String))>,
        ir_body: Option<String>,
        output: &str,
        genmiss: &mut Vec<String>,
    ) {
        if let Some((rule_id, (range_label, source))) = trace_prefix {
            let rendered = RenderedNode { rule_id, range_label, source, output: output.to_owned() };
            if self.options.trace {
                self.trace_lines.push(rendered.plan_line());
                if let Some(body) = ir_body {
                    self.trace_lines.push(format!("#ir {} {body}", rendered.range_label));
                }
                self.trace_lines.extend(scope::trace_line(&self.scopes, &self.joins, site.index));
                self.trace_lines.append(genmiss);
            }
            if self.records_cover && site.by_cover {
                self.covered_nodes.push(rendered);
            }
        }
    }

    fn append_chain_trace(&mut self, chain_trace_lines: Vec<String>) {
        for entry in chain_trace_lines {
            if is_self_tagged_trace_line(&entry) {
                self.trace_lines.push(entry);
            } else if self.options.trace {
                self.trace_lines.push(format!("#chain {entry}"));
            }
        }
    }

    fn reconcile_line(
        &mut self,
        text: &str,
        late_drops: punct::LateDrops,
        spelled_dots: usize,
        long_marks: usize,
        loanword_dots: usize,
    ) -> (LedgerSummary, PunctReport) {
        let options = self.options;
        let mut ledger_summary = LedgerSummary::default();
        if options.ledger {
            let (summary, lines) = ledger::evaluate(
                ledger::LedgerLine::of(self.line),
                &self.ledger_nodes,
                &late_drops,
                &self.punct_events,
                options.trace,
                !options.ledger_all,
            );
            ledger_summary = summary;
            self.trace_lines.extend(lines);
        }
        let mut punct_report = PunctReport::default();
        if self.punct_on {
            let (drops, report) = punct::reconcile(punct::LineFacts {
                document: self.line.document(),
                tokens: self.line.tokens(),
                late_drops,
                extra: std::mem::take(&mut self.punct_events),
                output: text,
                spelled_dots,
                long_marks,
                loanword_dots,
            });
            if options.trace {
                self.trace_lines.extend(punct::trace_lines(&drops, &report));
            }
            punct_report = report;
        }
        (ledger_summary, punct_report)
    }
}

fn is_self_tagged_trace_line(line: &str) -> bool {
    line.starts_with(COMPETE_LINE_PREFIX)
        || line.starts_with(ALT_LINE_PREFIX)
        || line.starts_with(DEAD_END_LINE_PREFIX)
        || line.starts_with(crate::case_frame::TRACE_PREFIX)
        || line.starts_with(crate::case_frame::FROM_TRACE_PREFIX)
        || line.starts_with(crate::case_frame::DE_TRACE_PREFIX)
        || line.starts_with(jk_trans_core::de_role::TRACE_PREFIX)
        || line.starts_with(jk_trans_core::to_role::TRACE_PREFIX)
        || line.starts_with(FAIL_LINE_PREFIX)
        || line.starts_with(PARTIAL_LINE_PREFIX)
        || line.starts_with(RETRY_LINE_PREFIX)
        || line.starts_with(COLLOCATION_LINE_PREFIX)
        || line.starts_with(VSENSE_LINE_PREFIX)
}

struct CapturedSite {
    kind: &'static str,
    records: Vec<SiteRecord>,
}

struct RenderPass<'a> {
    line: Line<'a>,
    options: &'a Options,
    renderer: PlanRenderer<'a>,
    recorder: NodeRecorder<'a>,
    dialogue_flags: Vec<NodeSpeech>,
    spelled_ranges: Vec<Range<usize>>,
    literal_n: LiteralNRestores,
    old_man_ends: Vec<usize>,
    spoken_genitive_ends: Vec<usize>,
    spelled_dots_inserted: usize,
    previous_last_token_surface: Option<&'a str>,
    bare_word: Option<BareWord<'a>>,
    planned_nodes: usize,
    gloss_nodes: Vec<GlossNode>,
    pieces: Vec<SourcePiece>,
}

impl<'a> RenderPass<'a> {
    fn new(
        plan: &mut TransferPlan,
        line: Line<'a>,
        options: &'a Options,
        trace_segments: Option<TracedSegments>,
        records_cover: bool,
    ) -> Self {
        let document = line.document();
        let planned_nodes =
            plan.nodes.iter().filter(|node| node.effect != NodeEffect::CoverageOnly).count();
        let dialogue_flags = plan_dialogue_flags(line, &plan.nodes);
        let renderer = PlanRenderer::new(options, line);
        let cover_sources = plan.reading.sources_by_node(plan.nodes.len());
        let trace_lines = opening_trace_lines(line, options, trace_segments);
        let punct_on = options.trace || options.punct;
        let scope_on = options.trace || options.ops.is_some();
        let scopes = if scope_on {
            scope::node_scopes(&plan.nodes, line, &plan.phrase_decls, options.ops.unwrap_or(scope::ScopeView::Decision))
        } else {
            Vec::new()
        };
        let joins = if scope_on {
            scope::resolve_joins(&plan.nodes, line.tokens(), &scopes)
        } else {
            Vec::new()
        };
        let op_spans = if options.ops.is_some() {
            scope::op_spans(&plan.nodes, line, &scopes, &joins, &plan.phrase_decls)
                .into_original(&document.rewrites)
        } else {
            scope::OpSpans::default()
        };
        let phrase_decls = std::mem::take(&mut plan.phrase_decls);
        let recorder = NodeRecorder {
            line,
            options,
            cover_sources,
            fallbacks: std::mem::take(&mut plan.fallbacks),
            scopes,
            joins,
            op_spans,
            phrase_decls,
            punct_on,
            events_on: punct_on || options.ledger,
            records_cover,
            trace_lines,
            node_states: Vec::with_capacity(plan.nodes.len()),
            ledger_nodes: Vec::new(),
            covered_nodes: Vec::new(),
            punct_events: std::mem::take(&mut plan.punct_planned),
        };
        Self {
            line,
            options,
            renderer,
            recorder,
            dialogue_flags,
            spelled_ranges: spelled_ranges(document),
            literal_n: LiteralNRestores::of(document),
            old_man_ends: Vec::new(),
            spoken_genitive_ends: Vec::new(),
            spelled_dots_inserted: 0,
            previous_last_token_surface: None,
            bare_word: None,
            planned_nodes,
            gloss_nodes: Vec::new(),
            pieces: Vec::new(),
        }
    }

    fn render_node(&mut self, index: usize, node: &mut PlanNode) {
        debug_assert!(plan_origin_is_valid(&node.origin));
        if node.effect == NodeEffect::CoverageOnly {
            return;
        }
        let probe = NodeProbe::of(self.line, node);
        self.aim_renderer(index, node, &probe);
        let notes = self.recorder.notes_for(index, node, probe.removed);
        let output_start = self.renderer.text.len();
        let generator_misses_before = self.renderer.generator_misses;
        present_in_place(node.kind_mut(), probe.removed, self.line);
        let word_node = WordNode::of(self.line.tokens(), node, self.bare_word.is_some());
        let captured = self.take_site_records(node);
        self.renderer.render(std::mem::replace(node.kind_mut(), PlanNodeKind::StutterFiller));
        let joins_surname = node.effect == NodeEffect::JoinNext;
        let before = self.settle_node_output(output_start, joins_surname, &probe);
        if probe.writes_long_mark {
            self.renderer.write_long_mark(before);
        }
        let before = self.say_repeated_word_once(&word_node, before);
        let retro_mark = self.renderer.retro_mark.take();
        self.place_node_site(index, node, (captured, probe.source_range), (before, retro_mark.is_none()));
        let output = match &retro_mark {
            Some(mark) => mark.as_str(),
            None => self.renderer.text.get(before..).unwrap_or(""),
        };
        let site = NodeSite {
            index,
            origin: &node.origin,
            rule_id: node.rule_id(),
            tag: node.tag(),
            by_cover: node.by_cover(),
            joins_surname,
            source_range: probe.source_range,
            generator_missed: self.renderer.generator_misses > generator_misses_before,
        };
        self.recorder.record(&site, notes, output, &mut self.renderer.genmiss);
        if let Some(eligible) = probe.kana_tail_eligibility {
            self.renderer.kana_tail_active = eligible;
        }
        self.previous_last_token_surface = probe.edges.map(|(_, last)| last);
    }

    fn cut_said_word(&mut self, cut: Range<usize>) {
        for ends in [&mut self.old_man_ends, &mut self.spoken_genitive_ends] {
            ends.retain(|end| !cut.contains(end));
            ends.iter_mut().filter(|end| **end >= cut.end).for_each(|end| *end -= cut.len());
        }
        self.renderer.cut_word(cut);
    }

    fn say_repeated_word_once(&mut self, node: &WordNode<'a>, before: usize) -> usize {
        let previous = self.bare_word.take();
        if node.separates_name && self.renderer.text.get(before..) == Some(" ") {
            self.bare_word = previous.map(|word| BareWord { in_split_name: true, ..word });
            return before;
        }
        if self.renderer.text.get(before..) == Some("") {
            self.bare_word = previous;
            return before;
        }
        let mut before = before;
        if let Some(word) = previous.filter(|word| word.is_said_by(node, &self.renderer.text))
            && self.renderer.may_cut_from(word.text.start)
        {
            let cut = word.text.start..word.text.end + 1;
            before = before.saturating_sub(cut.len()).max(cut.start);
            self.cut_said_word(cut);
        }
        if let Some(cut) = again_said_twice(&self.renderer.text, before)
            && self.renderer.may_cut_from(cut.start)
        {
            self.cut_said_word(cut);
        }
        self.bare_word = node.bare_word(&self.renderer.text, before);
        before
    }

    fn take_site_records(&self, node: &mut PlanNode) -> CapturedSite {
        let kind = node.kind().label();
        let (rule_id, tag) = (node.rule_id(), node.tag());
        let records = if gloss_sites_recording() {
            node.kind_mut().take_lex_records(rule_id, tag)
        } else {
            Vec::new()
        };
        CapturedSite { kind, records }
    }

    fn node_shape(&self, node: &PlanNode, kind: &'static str, source: Option<(usize, usize)>) -> NodeShape {
        let document = self.line.document();
        let original_text = document.original_source();
        let char_offset = |byte: usize| {
            u32::try_from(original_text.get(..byte).map_or(0, |head| head.chars().count())).unwrap_or(u32::MAX)
        };
        let source = source.map(|(start, end)| {
            let original = jk_trans_text::rewrite::original_range(&document.rewrites, start..end);
            let text = original_text.get(original.clone()).unwrap_or_default().to_owned();
            SourceSpan { start: char_offset(original.start), end: char_offset(original.end), text }
        });
        let token_span = match &node.origin {
            PlanOrigin::Tokens(span) => {
                Some((u32::try_from(span.start).unwrap_or(u32::MAX), u32::try_from(span.end).unwrap_or(u32::MAX)))
            }
            PlanOrigin::Residual(_) => None,
        };
        let tokens = match &node.origin {
            PlanOrigin::Tokens(span) => self.line.tokens()[span.start..span.end]
                .iter()
                .map(|token| TokenFact {
                    surface: token.surface.to_string(),
                    lemma: token.lemma.to_string(),
                    reading: token.kana.to_string(),
                    pos: token.pos.to_string(),
                })
                .collect(),
            PlanOrigin::Residual(_) => Vec::new(),
        };
        NodeShape { kind, tag: format!("{:?}", node.tag()), source, token_span, tokens }
    }

    fn place_node_site(
        &mut self,
        index: usize,
        node: &PlanNode,
        (captured, source): (CapturedSite, Option<(usize, usize)>),
        (before, placed): (usize, bool),
    ) {
        if !self.renderer.text.is_collecting() {
            return;
        }
        let site = SiteId::node(node_number(index));
        if gloss_sites_recording() {
            let CapturedSite { kind, mut records } = captured;
            let (run, owner) = origin_coords(&node.origin);
            records.iter_mut().for_each(|record| record.locate(run, owner));
            let (rule, by_cover) = (node.rule_id(), node.by_cover());
            let shape = self.node_shape(node, kind, source);
            self.gloss_nodes.push(GlossNode { site, rule, by_cover, records, shape });
        }
        if placed {
            let end = self.renderer.text.len();
            self.renderer.text.mark_site(site, before.min(end)..end);
        }
        self.place_pieces(site, source);
    }

    fn place_pieces(&mut self, site: SiteId, source: Option<(usize, usize)>) {
        let reads = std::mem::take(&mut self.renderer.part_reads);
        let Some((start, end)) = source else { return };
        let document = self.line.document();
        let original = |range| jk_trans_text::rewrite::original_range(&document.rewrites, range);
        self.pieces.push(SourcePiece { site, source: original(start..end) });
        let mut cursor = start;
        for (part, read) in reads {
            let rest = document.source.get(cursor..end).unwrap_or_default();
            let Some(skipped) = rest.find(read.as_ref()) else { break };
            let site = SiteId { node: site.node, part };
            let from = cursor + skipped;
            cursor = from + read.len();
            self.pieces.push(SourcePiece { site, source: original(from..cursor) });
        }
    }

    fn aim_renderer(&mut self, index: usize, node: &PlanNode, probe: &NodeProbe) {
        let tokens = self.line.tokens();
        let renderer = &mut self.renderer;
        renderer.node_number = node_number(index);
        let NodeSpeech { dialogue, polite_sentence } = self.dialogue_flags[index];
        renderer.dialogue = dialogue;
        renderer.polite_sentence = polite_sentence;
        renderer.particle_after_ellipsis = particle_follows_ellipsis(tokens, &node.origin);
        if let Some((first_surface, _)) = probe.edges
            && let PlanOrigin::Tokens(span) = &node.origin
            && let Some(previous_surface) = self.previous_last_token_surface
            && lexicon::is_ascii_graphic_run(previous_surface)
            && (lexicon::is_ascii_graphic_run(first_surface) || lexicon::is_unit_sign_run(first_surface))
            && !self.line.gap_before(span.start)
            && !follows_shouted_sentence(tokens, span.start)
        {
            renderer.suppress_next_space = true;
        }
        if node.effect == NodeEffect::AttachToPrevious
            || (matches!(renderer.previous, Previous::Word)
                && (node_starts_with_plural_suffix(tokens, node)
                    || node_continues_sound_chunk(self.line, node)))
        {
            renderer.suppress_next_space = true;
        }
        renderer.sokuon_stands_alone = sokuon_stands_alone(tokens, &node.origin);
        renderer.transliterated_node = matches!(node.tag(), NodeTag::KanaTransliterate | NodeTag::LoneKana);
        renderer.node_span = match &node.origin {
            PlanOrigin::Tokens(span) => (span.start, span.end),
            PlanOrigin::Residual(_) => (0, 0),
        };
        renderer.sentence_seal = node.sentence_seal;
        renderer.mark_join = match (&node.origin, probe.edges) {
            (PlanOrigin::Tokens(span), Some((first, _))) => {
                mark_join_of(self.line, &self.spelled_ranges, span, first)
            }
            _ => MarkJoin::Spaced,
        };
    }

    fn settle_node_output(&mut self, output_start: usize, joins_surname: bool, probe: &NodeProbe) -> usize {
        let mut before = output_start.saturating_add_signed(std::mem::take(&mut self.renderer.start_shift));
        self.separate_spelled_syllables(before, probe.source_range);
        if probe.marks.old_man_ja {
            self.old_man_ends.push(self.renderer.text.len());
        }
        if probe.marks.spoken_drops_genitive && !self.renderer.genitive_is_noun_end {
            self.spoken_genitive_ends.push(self.renderer.text.len());
        }
        if joins_surname {
            self.renderer.suppress_next_space = true;
        }
        if probe.is_content_node && !self.renderer.pending_stutters.is_empty() {
            before += self.renderer.resolve_pending_stutters(before);
        }
        self.literal_n.restore_before(probe.source_range, before, &self.renderer.text);
        self.renderer.defer_insert_at(self.literal_n.latest_insert());
        before
    }

    fn separate_spelled_syllables(&mut self, before: usize, source_range: Option<(usize, usize)>) {
        if !self.spelled_ranges.is_empty()
            && let Some((node_start, node_end)) = source_range
            && self.spelled_ranges.iter().any(|range| range.start <= node_start && node_end <= range.end)
            && let Some(output) = self.renderer.text.get(before..)
        {
            let (separated, inserted) = separate_syllables(output);
            if inserted > 0 {
                let output_len = self.renderer.text.len() - before;
                self.renderer.text.replace_tail(output_len, &separated, Producer::SpelledSeparate);
                self.spelled_dots_inserted += inserted;
            }
        }
    }

    fn finish(
        mut self,
        unknown: Vec<String>,
        reading: ReadingLedger,
        chain_trace_lines: Vec<String>,
        census: Census,
    ) -> (Translation, Vec<RenderedNode>) {
        let options = self.options;
        self.literal_n.restore_remaining(&self.renderer.text);
        let marked_ends = [&mut self.old_man_ends[..], &mut self.spoken_genitive_ends[..]];
        self.literal_n.apply(&mut self.renderer.text, marked_ends);
        self.recorder.append_chain_trace(chain_trace_lines);
        let renderer_late_drops = self.renderer.late_drops;
        let long_marks = self.renderer.long_marks;
        let loanword_dots = self.renderer.loanword_dots;
        let text_before = options.trace.then(|| self.renderer.text.to_string());
        let tokens = self.line.tokens();
        let mut buffer = self.renderer.text;
        let ends = SentenceEnds { old_man: &self.old_man_ends, spoken_genitive: &self.spoken_genitive_ends };
        let written_line = is_written_line(tokens);
        if joins_matter(tokens) {
            buffer.rewrite_with(RewriteStage::Matter, |text, sink| {
                state_formal_matter(text, options.polite, sink)
            });
        }
        if !written_line && says_wondering(tokens) {
            buffer.rewrite_with(RewriteStage::SayWonder, contract_say_wonder);
        }
        buffer.rewrite_with(RewriteStage::Geot, |text, sink| {
            contract_colloquial_geot(text, ends, options.polite, written_line, sink)
        });
        if !is_plain_dialogue_line(tokens) {
            buffer.rewrite_with(RewriteStage::Dative, formal_dative);
        }
        buffer.rewrite_with(RewriteStage::WordGap, close_word_gaps);
        if let Some(before) = text_before
            && buffer.as_str() != before
        {
            let text = buffer.as_str();
            self.recorder.trace_lines.push(format!("#post contract_geot {before} => {text}"));
        }
        let source_marks = self.line.document().quote_marks();
        let mut quote_restore_missed = false;
        buffer.rewrite_with(RewriteStage::Quotes, |text, sink| {
            let QuoteMarks { text: converted, restore_missed } = korean_quote_marks(text, &source_marks, sink);
            quote_restore_missed = restore_missed;
            converted
        });
        if quote_restore_missed && options.trace {
            self.recorder.trace_lines.push("#quote restore_miss".to_string());
        }
        let source = &self.line.document().source;
        buffer.rewrite_with(RewriteStage::Joiners, |text, sink| {
            close_joiner_gaps(text, source, sink)
        });
        let text = buffer.as_str();
        let (ledger_summary, punct_report) = self.recorder.reconcile_line(
            text,
            renderer_late_drops,
            self.spelled_dots_inserted,
            long_marks,
            loanword_dots,
        );
        let ops = if options.ops.is_some() {
            scope::line_notations(&self.recorder.scopes, &self.recorder.joins)
        } else {
            Vec::new()
        };
        let (rendered_text, registry) = buffer.into_parts();
        let gloss_nodes = std::mem::take(&mut self.gloss_nodes);
        let pieces = std::mem::take(&mut self.pieces);
        let planned_nodes = self.planned_nodes;
        let translation = Translation {
            text: rendered_text,
            unknown,
            trace: self.recorder.trace_lines,
            census,
            ledger: ledger_summary,
            punct: punct_report,
            retried_tokens: Vec::new(),
            retried_rewrites: Vec::new(),
            retried_grammar_tokens: Vec::new(),
            reading,
            ops,
            op_spans: std::mem::take(&mut self.recorder.op_spans),
            rule_events: Vec::new(),
            discarded_rule_events: Vec::new(),
            cover: None,
            covered_runs: Vec::new(),
            node_states: self.recorder.node_states,
            adopt_dump: None,
            late_tails_inert: false,
            fallback: None,
            last_resort: crate::last_resort::LastResortReport::default(),
            hou_sites: Vec::new(),
            teiru_sites: Vec::new(),
            kara_sites: Vec::new(),
            tame_sites: Vec::new(),
            benefactive_frames: Vec::new(),
            omission_sites: Vec::new(),
            gloss_sites: registry
                .map(|registry| GlossSites::with_nodes(registry, gloss_nodes, pieces, planned_nodes)),
        };
        (translation, self.recorder.covered_nodes)
    }
}

fn follows_shouted_sentence(tokens: &[Token], start: usize) -> bool {
    let starts_word = tokens
        .get(start)
        .is_some_and(|token| token.surface.starts_with(|c: char| c.is_ascii_alphanumeric()));
    let is_shout = |token: &&Token| token.surface.chars().all(|c| matches!(c, '!' | '?'));
    let marks = tokens[..start].iter().rev().take_while(is_shout).count();
    starts_word
        && marks > 0
        && start
            .checked_sub(marks + 1)
            .is_some_and(|before| !lexicon::is_ascii_graphic_run(tokens[before].surface.as_ref()))
}
