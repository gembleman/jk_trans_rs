use std::ops::Range;

use jk_trans_lexicon::lex_record::{LexRecord, TraceCoord};

use super::plan::PlanOrigin;
use super::tracked_text::{Registry, SiteId, TrackedRange};

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::Display)]
#[strum(serialize_all = "snake_case")]
pub enum Carrier {
    WordNode,
    ChainWord,
    PredicateStem,
    Residual,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteRecord {
    pub carrier: Carrier,
    pub lex: LexRecord,
}

impl SiteRecord {
    pub fn locate(&mut self, run: TraceCoord, owner: TraceCoord) {
        if self.lex.run == TraceCoord::Unlocated {
            self.lex.run = run;
        }
        if self.lex.owner == TraceCoord::Unlocated {
            self.lex.owner = owner;
        }
    }

    fn line(&self, site: SiteId) -> String {
        let LexRecord { stage, row, gloss, base_gloss, run, owner, group, .. } = &self.lex;
        let group = group.map_or_else(
            || "-".to_owned(),
            |group| format!("{}:{}", group.id, group.role.label()),
        );
        let base = base_gloss.as_deref().unwrap_or_default();
        let head = format!("#gloss {} carrier={} stage={stage} row={row}", site.node, self.carrier);
        format!("{head} grp={group} run={run} own={owner}\t{}\t{}", escaped(gloss), escaped(base))
    }
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

pub fn origin_coords(origin: &PlanOrigin) -> (TraceCoord, TraceCoord) {
    let PlanOrigin::Tokens(span) = origin else {
        return (TraceCoord::Unlocated, TraceCoord::Unlocated);
    };
    let coord = |start: usize, end: usize| TraceCoord::Grammar {
        start: u32::try_from(start).unwrap_or(u32::MAX),
        end: u32::try_from(end).unwrap_or(u32::MAX),
    };
    let run = coord(span.start, span.end);
    let owner = if span.end.saturating_sub(span.start) == 1 { run } else { TraceCoord::Unlocated };
    (run, owner)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TokenFact {
    pub surface: String,
    pub lemma: String,
    pub reading: String,
    pub pos: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceSpan {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NodeShape {
    pub kind: &'static str,
    pub tag: String,
    pub source: Option<SourceSpan>,
    pub token_span: Option<(u32, u32)>,
    pub tokens: Vec<TokenFact>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GlossNode {
    pub site: SiteId,
    pub rule: &'static str,
    pub by_cover: bool,
    pub records: Vec<SiteRecord>,
    pub shape: NodeShape,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourcePiece {
    pub site: SiteId,
    pub source: Range<usize>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GlossSites {
    pieces: Vec<SourcePiece>,
    nodes: Vec<GlossNode>,
    planned_nodes: usize,
    record_count: usize,
    registry: Registry,
}

impl GlossSites {
    pub fn with_nodes(
        registry: Box<Registry>,
        nodes: Vec<GlossNode>,
        pieces: Vec<SourcePiece>,
        planned_nodes: usize,
    ) -> Box<Self> {
        let record_count = nodes.iter().map(|node| node.records.len()).sum();
        Box::new(Self { pieces, nodes, planned_nodes, record_count, registry: *registry })
    }

    pub fn pieces(&self) -> &[SourcePiece] {
        &self.pieces
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn planned_nodes(&self) -> usize {
        self.planned_nodes
    }

    pub fn nodes(&self) -> &[GlossNode] {
        &self.nodes
    }

    pub fn range_of(&self, node: &GlossNode) -> Option<&TrackedRange> {
        self.registry.range_of(node.site)
    }

    pub fn node_line(&self, node: &GlossNode, text: &str) -> String {
        let (state, slice) = match self.range_of(node) {
            Some(tracked) => {
                let (start, end) = (tracked.range.start as usize, tracked.range.end as usize);
                (tracked.state.label(), text.get(start..end).unwrap_or_default())
            }
            None => ("unplaced", ""),
        };
        let cover = u8::from(node.by_cover);
        format!("#gnode {} st={state} cov={cover} rule={} slice={slice}", node.site.node, node.rule)
    }

    pub fn gloss_lines<'a>(&self, node: &'a GlossNode) -> impl Iterator<Item = String> + 'a {
        let site = node.site;
        node.records.iter().map(move |record| record.line(site))
    }

    pub fn record_count(&self) -> usize {
        self.record_count
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut Registry {
        &mut self.registry
    }

    pub fn into_registry(self) -> Registry {
        self.registry
    }
}
