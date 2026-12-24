use super::bunsetsu::Bunsetsu;
use super::grammar::nominal_chain as nominal;
use super::plan::{PlanNode, PlanNodeKind, PlanOrigin};
use super::token_origins::Origins;
use crate::adopt_policy::escape_tsv_cell;
use crate::token::{HouSense, HouSettled, HouSource, Token};
use std::fmt::Debug;

const ABSENT_CELL: &str = "-";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HouRealized {
    #[default]
    Unread,
    Bun,
    BunDeul,
    Jjok,
    Pyeon,
    Geo,
    Geot,
    Other,
}

impl HouRealized {
    fn of_korean(text: &str) -> Self {
        match text {
            "거" => Self::Geo,
            "것" => Self::Geot,
            _ if text.ends_with("분들") => Self::BunDeul,
            _ if text.ends_with('분') => Self::Bun,
            _ if text.ends_with('쪽') => Self::Jjok,
            _ if text.ends_with('편') => Self::Pyeon,
            _ => Self::Other,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unread => ABSENT_CELL,
            Self::Bun => "분",
            Self::BunDeul => "분들",
            Self::Jjok => "쪽",
            Self::Pyeon => "편",
            Self::Geo => "거",
            Self::Geot => "것",
            Self::Other => "other",
        }
    }

    fn in_plan(nodes: &[PlanNode], index: usize) -> Self {
        let covering = nodes.iter().find_map(|node| match (&node.origin, node.kind()) {
            (PlanOrigin::Tokens(span), PlanNodeKind::Nominal(chain))
                if span.start <= index && index < span.end =>
            {
                Some((span.start, chain))
            }
            _ => None,
        });
        let Some((start, chain)) = covering else {
            return Self::Unread;
        };
        let word = if start == index { chain.words.first() } else { chain.words.last() };
        word.map_or(Self::Unread, |word| Self::of_korean(&word.korean))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct HouBunsetsuReading {
    planner_comparison: bool,
    person: bool,
    kata: bool,
}

impl HouBunsetsuReading {
    fn of(tokens: &[Token], segment: &Bunsetsu) -> Self {
        Self {
            planner_comparison: nominal::hou_reads_comparison(tokens, segment),
            person: nominal::is_person_hou_bunsetsu(tokens, segment),
            kata: nominal::is_kata_bunsetsu(tokens, segment),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HouSite {
    token_index: usize,
    document_index: Option<usize>,
    surface: String,
    raw_mark: HouSense,
    source: HouSource,
    settled: Option<HouSettled>,
    bunsetsu: Option<HouBunsetsuReading>,
    realized: HouRealized,
}

fn flag_cell(value: Option<bool>) -> String {
    value.map_or_else(|| ABSENT_CELL.to_owned(), |flag| u8::from(flag).to_string())
}

fn debug_cell(value: Option<impl Debug>) -> String {
    value.map_or_else(|| ABSENT_CELL.to_owned(), |value| format!("{value:?}"))
}

fn source_cell(source: HouSource) -> String {
    match source {
        HouSource::Rule(id) => format!("Rule:{id}"),
        HouSource::None | HouSource::Classifier => format!("{source:?}"),
    }
}

impl HouSite {
    pub const HEADER: &'static str = "line_no\ttoken_index\tsurface\traw_mark\tsource\tsense\
        \tperson_evidence\tperson_settled\tcmp_settle_veto\tcmp_yori\tcmp_planner\
        \tis_person_hou_bunsetsu\tis_kata_bunsetsu\trealized\tko_line\tdocument_index";

    pub fn collect(
        tokens: &[Token],
        segments: &[Bunsetsu],
        nodes: &[PlanNode],
        origins: Origins<'_>,
    ) -> Vec<Self> {
        (0..tokens.len())
            .filter(|&index| nominal::is_hou_noun_at(tokens, index))
            .map(|index| Self::read(tokens, segments, nodes, origins, index))
            .collect()
    }

    fn read(
        tokens: &[Token],
        segments: &[Bunsetsu],
        nodes: &[PlanNode],
        origins: Origins<'_>,
        index: usize,
    ) -> Self {
        let token = &tokens[index];
        let reading = token.mark.hou_reading();
        let surface: &str = token.surface.as_ref();
        Self {
            token_index: index,
            document_index: origins.anchor_at(index),
            surface: surface.to_owned(),
            raw_mark: token.mark.hou(),
            source: reading.source,
            settled: reading.settled,
            bunsetsu: segments
                .iter()
                .find(|segment| segment.content.start == index)
                .map(|segment| HouBunsetsuReading::of(tokens, segment)),
            realized: HouRealized::in_plan(nodes, index),
        }
    }

    pub fn tsv_row(&self, line_number: usize, ko_line: &str) -> String {
        let comparison = self.settled.map(|settled| settled.comparison);
        let cells = [
            line_number.to_string(),
            self.token_index.to_string(),
            escape_tsv_cell(&self.surface),
            format!("{:?}", self.raw_mark),
            source_cell(self.source),
            debug_cell(self.settled.map(|settled| settled.sense)),
            debug_cell(self.settled.map(|settled| settled.person_evidence)),
            flag_cell(self.settled.map(|settled| settled.person_settled)),
            flag_cell(comparison.map(|comparison| comparison.settle_veto)),
            flag_cell(comparison.map(|comparison| comparison.yori)),
            flag_cell(self.bunsetsu.map(|bunsetsu| bunsetsu.planner_comparison)),
            flag_cell(self.bunsetsu.map(|bunsetsu| bunsetsu.person)),
            flag_cell(self.bunsetsu.map(|bunsetsu| bunsetsu.kata)),
            self.realized.label().to_owned(),
            escape_tsv_cell(ko_line),
            debug_cell(self.document_index),
        ];
        cells.join("\t")
    }
}
