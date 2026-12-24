use super::boundary::{CompactTokens, EventId, SlotTarget};
use super::normalize::NormalizedDocument;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResidualId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutEntry {
    Residual(ResidualId),
    Event(EventId),
}

#[derive(Clone, Debug)]
pub struct ResidualSchedule {
    cuts: Vec<Vec<CutEntry>>,
    residual_count: usize,
}

impl ResidualSchedule {
    pub fn empty() -> Self {
        Self { cuts: Vec::new(), residual_count: 0 }
    }

    fn slotted_cut_of_each_residual(document: &NormalizedDocument) -> Vec<usize> {
        let tokens = &document.tokens;
        let mut cut = 0;
        let mut cut_of = Vec::with_capacity(document.residuals.len());
        for residual in &document.residuals {
            while cut < tokens.len() && tokens[cut].source_range.start < residual.end {
                cut += 1;
            }
            cut_of.push(cut);
        }
        cut_of
    }

    pub fn compact(document: &NormalizedDocument, compact: &CompactTokens) -> Self {
        let residual_cuts = Self::slotted_cut_of_each_residual(document);
        let mut next_residual = 0;
        let mut cuts = Vec::with_capacity(compact.slot_map.len() + 2);
        cuts.push(Vec::new());
        for position in 0..=compact.slot_map.len() {
            let current = cuts.last_mut().expect("compact cuts start non-empty");
            while residual_cuts.get(next_residual) == Some(&position) {
                current.push(CutEntry::Residual(ResidualId(next_residual)));
                next_residual += 1;
            }
            match compact.slot_map.get(position) {
                Some(SlotTarget::Active(_)) => cuts.push(Vec::new()),
                Some(&SlotTarget::Event(id)) => current.push(CutEntry::Event(id)),
                None => {}
            }
        }
        Self { cuts, residual_count: residual_cuts.len() }
    }

    pub fn residual_count(&self) -> usize {
        self.residual_count
    }

    pub fn entries_at(&self, cut: usize) -> &[CutEntry] {
        self.cuts.get(cut).map_or(&[], Vec::as_slice)
    }

    pub fn last_cut(&self) -> usize {
        self.cuts.len().saturating_sub(1)
    }

    pub fn scheduled_residuals(&self, cut: usize) -> impl Iterator<Item = ResidualId> + '_ {
        let before_a_token = cut + 1 < self.cuts.len();
        self.residuals_in(self.cuts.get(cut).filter(|_| before_a_token))
    }

    fn residuals_in<'a>(&'a self, entries: Option<&'a Vec<CutEntry>>) -> impl Iterator<Item = ResidualId> + 'a {
        entries.into_iter().flatten().filter_map(|entry| match *entry {
            CutEntry::Residual(id) => Some(id),
            CutEntry::Event(_) => None,
        })
    }

    pub fn assert_each_residual_once_in_order(&self, document: &NormalizedDocument) {
        let in_order = self
            .cuts
            .iter()
            .flatten()
            .filter_map(|entry| match *entry {
                CutEntry::Residual(id) => Some(id.0),
                CutEntry::Event(_) => None,
            })
            .eq(0..self.residual_count);
        assert!(
            in_order && self.residual_count == document.residuals.len(),
            "residual schedule breaks document order: {}",
            document.original_source()
        );
    }
}

#[derive(Clone, Debug, Default)]
pub struct ResidualClaims {
    claimed: Vec<bool>,
}

impl ResidualClaims {
    pub fn for_schedule(schedule: &ResidualSchedule) -> Self {
        Self { claimed: vec![false; schedule.residual_count()] }
    }

    pub fn claim(&mut self, id: ResidualId) {
        self.claimed[id.0] = true;
    }

    pub fn release(&mut self, id: ResidualId) {
        self.claimed[id.0] = false;
    }

    pub fn is_claimed(&self, id: ResidualId) -> bool {
        self.claimed[id.0]
    }

    pub fn all_claimed(&self) -> bool {
        self.claimed.iter().all(|&claimed| claimed)
    }
}

#[derive(Clone, Debug, Default)]
pub struct EventClaims {
    claimed: Vec<bool>,
}

impl EventClaims {
    pub fn for_events(count: usize) -> Self {
        Self { claimed: vec![false; count] }
    }

    pub fn is_claimed(&self, id: EventId) -> bool {
        self.claimed[id.0]
    }

    pub fn all_claimed(&self) -> bool {
        self.claimed.iter().all(|&claimed| claimed)
    }

    pub fn claim(&mut self, id: EventId) {
        let first_claim = !std::mem::replace(&mut self.claimed[id.0], true);
        assert!(first_claim, "boundary event {} was claimed twice", id.0);
    }

    pub fn release(&mut self, id: EventId) {
        self.claimed[id.0] = false;
    }
}
