use std::ops::Range;

use jk_trans_core::markup::{MarkedLine, Side, Tag};
use jk_trans_core::transfer::gloss_sites::GlossSites;
use jk_trans_core::transfer::tracked_text::{
    EditSink, Producer, RangeState, RewriteStage, SiteId,
};

use crate::Translation;

#[derive(Clone, Copy)]
struct Seam {
    source: usize,
    output: usize,
}

struct Node {
    site: SiteId,
    source: Range<usize>,
    output: Range<usize>,
    seams: Vec<Seam>,
}

impl Node {
    fn new(site: SiteId, source: Range<usize>, output: Range<usize>) -> Self {
        let mut node = Self { site, source: source.clone(), output, seams: Vec::new() };
        node.add_span(&source, &node.output.clone());
        node
    }

    fn add_span(&mut self, source: &Range<usize>, output: &Range<usize>) {
        self.seams.push(Seam { source: source.start, output: output.start });
        self.seams.push(Seam { source: source.end, output: output.end });
    }

    fn add_copied_runs(&mut self, visible: &str, text: &str) {
        let (Some(source), Some(output)) =
            (visible.get(self.source.clone()), text.get(self.output.clone()))
        else {
            return;
        };
        let mut searched = 0;
        let runs = source.split(|letter: char| !letter.is_ascii_graphic());
        for run in runs.filter(|run| !run.is_empty()) {
            let Some(found) = output[searched..].find(run) else { continue };
            let read = self.source.start + (run.as_ptr() as usize - source.as_ptr() as usize);
            let written = self.output.start + searched + found;
            self.add_span(&(read..read + run.len()), &(written..written + run.len()));
            searched += found + run.len();
        }
    }

    fn opening(&self, at: usize) -> usize {
        let before = self.seams.iter().filter(|seam| seam.source <= at);
        let nearest = before.max_by_key(|seam| (seam.source, seam.output));
        nearest.map_or(self.output.start, |seam| seam.output)
    }

    fn closing(&self, at: usize) -> usize {
        let after = self.seams.iter().filter(|seam| seam.source >= at);
        let nearest = after.min_by_key(|seam| (seam.source, seam.output));
        nearest.map_or(self.output.end, |seam| seam.output)
    }
}

struct Layout {
    nodes: Vec<Node>,
    length: usize,
}

impl Layout {
    fn of(visible: &str, sites: Option<&GlossSites>, text: &str) -> Self {
        let mut nodes = sites.map_or_else(Vec::new, |sites| placed_nodes(sites, text));
        if nodes.is_empty() {
            nodes.push(Node::new(SiteId::node(0), 0..visible.len(), 0..text.len()));
        }
        for node in &mut nodes {
            node.add_copied_runs(visible, text);
        }
        nodes.sort_by_key(|node| node.source.start);
        Self { nodes, length: text.len() }
    }

    fn opening(&self, at: usize) -> usize {
        let next = self.nodes.iter().find(|node| node.source.end > at);
        next.map_or(self.length, |node| node.opening(at.max(node.source.start)))
    }

    fn closing(&self, at: usize) -> usize {
        let previous = self.nodes.iter().rev().find(|node| node.source.start < at);
        previous.map_or(0, |node| node.closing(at.min(node.source.end)))
    }

    fn point(&self, at: usize) -> usize {
        let inside = |node: &Node| node.source.start < at && at < node.source.end;
        if self.nodes.iter().any(inside) { self.closing(at) } else { self.opening(at) }
    }

    fn hull(&self, from: usize, to: usize) -> Option<Range<usize>> {
        let overlapping = self.nodes.iter().filter(|node| {
            from < to && node.source.start < to && node.source.end > from
        });
        let parts = overlapping.map(|node| {
            let start = node.opening(from.max(node.source.start));
            let end = node.closing(to.min(node.source.end));
            start.min(end)..start.max(end)
        });
        parts.reduce(|hull, part| hull.start.min(part.start)..hull.end.max(part.end))
    }

    fn enclosure(&self, from: usize, to: usize) -> Range<usize> {
        self.hull(from, to).filter(|hull| !hull.is_empty()).unwrap_or_else(|| {
            let at = self.closing(from);
            at..at
        })
    }
}

fn trimmed(text: &str, range: Range<usize>) -> Option<Range<usize>> {
    let slice = text.get(range.clone())?;
    let start = range.start + (slice.len() - slice.trim_start().len());
    let length = slice.trim().len();
    (length > 0).then(|| start..start + length)
}

fn placed_nodes(sites: &GlossSites, text: &str) -> Vec<Node> {
    let mut nodes: Vec<Node> = Vec::new();
    for piece in sites.pieces() {
        let Some(tracked) = sites.registry().range_of(piece.site) else { continue };
        let whole = piece.site.part == SiteId::WHOLE_NODE;
        let usable = match tracked.state {
            RangeState::Ok => true,
            RangeState::Edited => whole,
            RangeState::Deleted => false,
        };
        let written = tracked.range.start as usize..tracked.range.end as usize;
        let Some(output) = trimmed(text, written).filter(|_| usable) else { continue };
        if whole {
            nodes.push(Node::new(piece.site, piece.source.clone(), output));
        } else if let Some(node) = nodes.last_mut()
            && node.site.node == piece.site.node
        {
            node.add_span(&piece.source, &output);
        }
    }
    nodes
}

struct Pair {
    open: usize,
    close: usize,
    output: Range<usize>,
}

impl Pair {
    fn encloses(&self, tag: usize) -> bool {
        self.open < tag && tag < self.close
    }
}

fn within(range: Range<usize>, outer: &Range<usize>) -> Range<usize> {
    let start = range.start.clamp(outer.start, outer.end);
    start..range.end.clamp(start, outer.end)
}

fn placed_pairs(tags: &[Tag], layout: &Layout) -> Vec<Pair> {
    let mut placed: Vec<Pair> = Vec::new();
    for (open, tag) in tags.iter().enumerate() {
        let Some(close) = tag.partner.filter(|_| tag.side == Side::Open) else { continue };
        let outer = placed.iter().filter(|pair| pair.encloses(open) && pair.encloses(close));
        let whole = layout.enclosure(tag.at, tags[close].at);
        let output = outer.fold(whole, |output, pair| within(output, &pair.output));
        placed.push(Pair { open, close, output });
    }
    placed
}

fn alone(tags: &[Tag], index: usize, layout: &Layout, pairs: &[Pair]) -> usize {
    let tag = &tags[index];
    let at = match tag.side {
        Side::Open => layout.opening(tag.at),
        Side::Close => layout.closing(tag.at),
        Side::Point => layout.point(tag.at),
    };
    let outer = pairs.iter().filter(|pair| pair.encloses(index));
    outer.fold(at, |at, pair| at.clamp(pair.output.start, pair.output.end))
}

fn positions(tags: &[Tag], layout: &Layout) -> Vec<usize> {
    let pairs = placed_pairs(tags, layout);
    let mut found = vec![0; tags.len()];
    let mut following = layout.length;
    for index in (0..tags.len()).rev() {
        let own = pairs.iter().find(|pair| pair.open == index || pair.close == index);
        following = match own {
            Some(pair) if pair.open == index => pair.output.start,
            Some(pair) => pair.output.end,
            None => alone(tags, index, layout, &pairs).min(following),
        };
        found[index] = following;
    }
    let mut preceding = 0;
    for at in &mut found {
        preceding = preceding.max(*at);
        *at = preceding;
    }
    found
}

pub(crate) fn restore(marked: &MarkedLine, translation: &mut Translation) {
    let sites = translation.gloss_sites.as_deref();
    let layout = Layout::of(marked.visible(), sites, &translation.text);
    let mut tagged = String::with_capacity(translation.text.len() + marked.line().len());
    let mut sink = EditSink::new(true);
    let mut copied = 0;
    for (tag, at) in marked.tags().iter().zip(positions(marked.tags(), &layout)) {
        let raw = marked.raw(tag);
        tagged.push_str(&translation.text[copied..at]);
        tagged.push_str(raw);
        copied = at;
        sink.report(Producer::MarkupReturn, at, 0, raw);
    }
    tagged.push_str(&translation.text[copied..]);
    let untagged = std::mem::replace(&mut translation.text, tagged);
    if let Some(sites) = translation.gloss_sites.as_mut() {
        let registry = sites.registry_mut();
        registry.record_rewrite(RewriteStage::Markup, sink, &untagged, &translation.text);
    }
}

fn with_last_resort_alone(text: &str) -> String {
    Translation { text: text.to_owned(), ..Translation::default() }.with_last_resort().text
}

pub(crate) fn between_tags(marked: &MarkedLine) -> String {
    let line = marked.line();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    for tag in marked.tags() {
        output.push_str(&with_last_resort_alone(&line[cursor..tag.raw.start]));
        output.push_str(marked.raw(tag));
        cursor = tag.raw.end;
    }
    output.push_str(&with_last_resort_alone(&line[cursor..]));
    output
}
