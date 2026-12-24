use super::node_state::FailureType;
use super::sentence_idiom::occupied_span;
use super::PlanNode;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CoverSource {
    OrphanParticle,
    QuoteHead,
    LoneFunction,
    OrphanTail,
    OrphanParticleTable,
    OrphanDake,
    ResidualPredicate,
    Quote,
    QuoteList,
    UnreadAuxiliary,
    LastResortTail,
    KanaGuess,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadingEvent {
    pub source: CoverSource,
    pub start: usize,
    pub surface: String,
    pub retry_weight: usize,
    pub node: Option<usize>,
}

impl CoverSource {
    pub fn stays_unread(self) -> Option<FailureType> {
        match self {
            Self::UnreadAuxiliary | Self::LastResortTail => Some(FailureType::NoLexeme),
            Self::KanaGuess => Some(FailureType::SuspectAnalysis),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ReadingLedger {
    pub events: Vec<ReadingEvent>,
}

impl ReadingLedger {
    pub fn record(&mut self, source: CoverSource, start: usize, surface: &str) {
        let retry_weight = surface.chars().count();
        let surface = surface.to_owned();
        self.events.push(ReadingEvent { source, start, surface, retry_weight, node: None });
    }

    pub fn attach_nodes(&mut self, nodes: &[PlanNode]) {
        for event in &mut self.events {
            let holds_start = |node: &PlanNode| {
                occupied_span(node)
                    .is_some_and(|(start, end)| start <= event.start && event.start < end)
            };
            event.node = nodes.iter().position(holds_start);
        }
    }

    pub fn sources_by_node(&self, node_count: usize) -> Vec<Option<CoverSource>> {
        let mut by_node = vec![None; node_count];
        for event in &self.events {
            if let Some(slot) = event.node.and_then(|node| by_node.get_mut(node))
                && slot.is_none()
            {
                *slot = Some(event.source);
            }
        }
        by_node
    }

    pub fn retry_weight(&self) -> usize {
        self.weight_of(|source| source != CoverSource::KanaGuess)
    }

    pub fn kana_guess_weight(&self) -> usize {
        self.weight_of(|source| source == CoverSource::KanaGuess)
    }

    fn weight_of(&self, counts: impl Fn(CoverSource) -> bool) -> usize {
        let counted = self.events.iter().filter(|event| counts(event.source));
        counted.map(|event| event.retry_weight).sum()
    }
}
