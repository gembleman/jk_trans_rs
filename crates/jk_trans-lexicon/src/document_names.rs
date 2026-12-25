use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SightingKind {
    Honorific,
    ReferenceName,
    BareReferenceName,
    PersonToken,
    UnreadPersonToken,
    CalledSpelling,
    BareSpelling,
    RepeatedRun,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NameSighting {
    pub surface: String,
    pub reading: String,
    pub kind: SightingKind,
}

const MIN_CALLED_USES: usize = 2;
const MAX_USES_PER_CALL: usize = 10;
const MIN_REPEATED_RUN_USES: usize = 2;

#[derive(Default)]
struct SpellingUses {
    reading: String,
    uses: usize,
    called: usize,
}

impl SpellingUses {
    fn add(&mut self, reading: String, is_called: bool) {
        self.reading = reading;
        self.uses += 1;
        self.called += usize::from(is_called);
    }

    fn is_name_here(&self) -> bool {
        self.called >= MIN_CALLED_USES && self.uses <= self.called * MAX_USES_PER_CALL
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DocumentNames {
    readings: BTreeMap<Box<str>, Box<str>>,
    called_spellings: BTreeMap<Box<str>, Box<str>>,
}

fn names_here(spellings: BTreeMap<String, SpellingUses>) -> impl Iterator<Item = (String, String)> {
    spellings.into_iter().filter(|(_, found)| found.is_name_here()).map(|(surface, found)| (surface, found.reading))
}

fn boxed(entries: impl Iterator<Item = (String, String)>) -> BTreeMap<Box<str>, Box<str>> {
    entries.map(|(surface, reading)| (surface.into_boxed_str(), reading.into_boxed_str())).collect()
}

impl DocumentNames {
    pub fn from_sightings(sightings: impl IntoIterator<Item = NameSighting>) -> Self {
        let mut counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut person_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
        let mut unread_person_surfaces: BTreeSet<String> = BTreeSet::new();
        let mut spellings: BTreeMap<String, SpellingUses> = BTreeMap::new();
        let mut reference_names: BTreeMap<String, SpellingUses> = BTreeMap::new();
        let mut repeated_runs: BTreeMap<(String, String), usize> = BTreeMap::new();
        for sighting in sightings {
            match sighting.kind {
                SightingKind::Honorific => {
                    *counts.entry((sighting.surface, sighting.reading)).or_default() += 1;
                }
                SightingKind::ReferenceName | SightingKind::BareReferenceName => {
                    let is_called = sighting.kind == SightingKind::ReferenceName;
                    reference_names.entry(sighting.surface).or_default().add(sighting.reading, is_called);
                }
                SightingKind::PersonToken => {
                    *person_counts.entry((sighting.surface, sighting.reading)).or_default() += 1;
                }
                SightingKind::RepeatedRun => {
                    *repeated_runs.entry((sighting.surface, sighting.reading)).or_default() += 1;
                }
                SightingKind::UnreadPersonToken => {
                    unread_person_surfaces.insert(sighting.surface);
                }
                SightingKind::CalledSpelling | SightingKind::BareSpelling => {
                    let is_called = sighting.kind == SightingKind::CalledSpelling;
                    spellings.entry(sighting.surface).or_default().add(sighting.reading, is_called);
                }
            }
        }
        let mut best = Self::top_readings(counts);
        let person_best = Self::top_readings(person_counts);
        for surface in unread_person_surfaces {
            if !person_best.contains_key(&surface) {
                best.remove(&surface);
            }
        }
        for (surface, person_reading) in person_best {
            if let Some(entry) = best.get_mut(&surface) {
                *entry = person_reading;
            }
        }
        best.extend(names_here(reference_names));
        repeated_runs.retain(|_, uses| *uses >= MIN_REPEATED_RUN_USES);
        for (surface, reading) in Self::top_readings(repeated_runs) {
            best.entry(surface).or_insert(reading);
        }
        Self {
            readings: boxed(best.into_iter()),
            called_spellings: boxed(names_here(spellings)),
        }
    }

    fn top_readings(counts: BTreeMap<(String, String), usize>) -> BTreeMap<String, String> {
        let mut best: BTreeMap<String, (usize, String)> = BTreeMap::new();
        for ((surface, reading), count) in counts {
            let beaten = best.get(&surface).is_none_or(|(top, _)| count > *top);
            if beaten {
                best.insert(surface, (count, reading));
            }
        }
        best.into_iter().map(|(surface, (_, reading))| (surface, reading)).collect()
    }

    pub fn reading(&self, surface: &str) -> Option<&str> {
        self.readings.get(surface).map(|reading| &**reading)
    }

    pub fn called_spelling(&self, spelling: &str) -> Option<&str> {
        self.called_spellings.get(spelling).map(|reading| &**reading)
    }

    pub fn len(&self) -> usize {
        self.readings.len() + self.called_spellings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.readings.is_empty() && self.called_spellings.is_empty()
    }
}
