use std::borrow::Cow;

use crate::data_table::DataTable;
use crate::fast_hash::{HashMap, HashSet};
use crate::lemma::headword_of;
use crate::table_schema::{line_bound, VERB_GOVERNMENT, VERB_GOVERNMENT_JA};

const LEMMA_COLUMN: usize = 0;
const SLOTS_COLUMN: usize = 2;
const SOURCE_COLUMN: usize = 3;
const SENSES_COLUMN: usize = 4;
const NI_COLUMN: usize = 5;
const HEAD_COLUMN: usize = 0;
const HEAD_SENSES_COLUMN: usize = 2;
const HEAD_SOURCE_COLUMN: usize = 4;
const DERIVED_SOURCE_PREFIX: &str = "derived";
const GARBAGE_SOURCE: &str = "garbage";
const DICTIONARY_ENDING: &str = "다";
const WORD_SEPARATOR: char = ' ';
const SENSE_SEPARATOR: char = ';';
const SAHEN_SUFFIX: &str = "する";

bitflags::bitflags! {
    #[derive(Clone, Copy, Default, Eq, PartialEq)]
    pub struct SlotSet: u32 {
        const NOM = 1 << 0;
        const ACC = 1 << 1;
        const LOC = 1 << 2;
        const DAT = 1 << 3;
        const INS = 1 << 4;
        const COM = 1 << 5;
        const SRC = 1 << 6;
        const SRC_PERSON = 1 << 7;
        const SRC_TIME = 1 << 8;
        const CMP = 1 << 9;
        const LIKE = 1 << 10;
        const UNTIL = 1 << 11;
        const START = 1 << 12;
        const AS = 1 << 13;
        const TOPIC = 1 << 14;
        const BY = 1 << 15;
        const BARE = 1 << 16;
        const QUOTE = 1 << 17;
    }
}

const SLOT_NAMES: [(&str, SlotSet); 18] = [
    ("NOM", SlotSet::NOM),
    ("ACC", SlotSet::ACC),
    ("LOC", SlotSet::LOC),
    ("DAT", SlotSet::DAT),
    ("INS", SlotSet::INS),
    ("COM", SlotSet::COM),
    ("SRC", SlotSet::SRC),
    ("SRC_P", SlotSet::SRC_PERSON),
    ("SRC_T", SlotSet::SRC_TIME),
    ("CMP", SlotSet::CMP),
    ("LIKE", SlotSet::LIKE),
    ("UNTIL", SlotSet::UNTIL),
    ("START", SlotSet::START),
    ("AS", SlotSet::AS),
    ("TOPIC", SlotSet::TOPIC),
    ("BY", SlotSet::BY),
    ("BARE", SlotSet::BARE),
    ("C고", SlotSet::QUOTE),
];

const UNMODELED_PREFIXES: [&str; 3] = ["C", "T:", "X:"];

impl SlotSet {
    fn parse(text: &str) -> Result<SlotSet, String> {
        let mut present = SlotSet::empty();
        for alternative in text.split([',', '|']) {
            let name = alternative.trim_matches(['(', ')']);
            if name.is_empty() {
                continue;
            }
            match SLOT_NAMES.iter().find(|(spelling, _)| *spelling == name) {
                Some((_, slot)) => present |= *slot,
                None if UNMODELED_PREFIXES.iter().any(|prefix| name.starts_with(prefix)) => {}
                None => return Err(format!("unknown slot {name}")),
            }
        }
        Ok(present)
    }
}

const PLACE_OR_RECIPIENT_SLOTS: SlotSet = SlotSet::LOC.union(SlotSet::DAT);
const NI_ARGUMENT_SLOTS: SlotSet = PLACE_OR_RECIPIENT_SLOTS.union(SlotSet::COM);
const SOURCE_SLOTS: SlotSet = SlotSet::SRC.union(SlotSet::SRC_PERSON).union(SlotSet::SRC_TIME);

bitflags::bitflags! {
    #[derive(Clone, Copy, Default, Eq, PartialEq)]
    struct HeadwordFacts: u8 {
        const HAS_FRAMES = 1 << 0;
        const JUDGED_NI = 1 << 1;
        const ROW_WITHOUT_NI_ARGUMENT = 1 << 2;
    }
}

#[derive(Clone, Copy, Default)]
struct HeadwordUnion {
    chosen: SlotSet,
    frames: SlotSet,
    facts: HeadwordFacts,
}

struct RowReading<'r> {
    chosen: SlotSet,
    senses: &'r [SlotSet],
    ni: Option<SlotSet>,
}

impl HeadwordUnion {
    fn absorb(&mut self, row: &RowReading) {
        self.chosen |= row.chosen;
        for sense in row.senses {
            self.frames |= *sense;
        }
        if !row.senses.is_empty() {
            self.facts.insert(HeadwordFacts::HAS_FRAMES);
        }
        if row.ni.is_some_and(|ni| !ni.contains(SlotSet::INS)) {
            self.facts.insert(HeadwordFacts::JUDGED_NI);
        }
        if !row_takes_ni_argument(row) {
            self.facts.insert(HeadwordFacts::ROW_WITHOUT_NI_ARGUMENT);
        }
    }

    fn any_frame_or_chosen_has(&self, slots: SlotSet) -> bool {
        self.chosen.intersects(slots) || self.frames.intersects(slots)
    }
}

fn row_takes_ni_argument(row: &RowReading) -> bool {
    row.ni.is_some_and(|ni| !ni.contains(SlotSet::INS))
        || demands_place_or_recipient_in_every_frame(row)
}

fn demands_place_or_recipient_in_every_frame(row: &RowReading) -> bool {
    row.chosen.intersects(PLACE_OR_RECIPIENT_SLOTS)
        && !row.chosen.contains(SlotSet::INS)
        && !row.senses.is_empty()
        && row.senses.iter().all(|sense| sense.intersects(PLACE_OR_RECIPIENT_SLOTS))
}

type SenseListId = u32;

pub struct GovernmentTable {
    slots: HashMap<&'static str, SlotSet>,
    senses: HashMap<&'static str, SenseListId>,
    sense_lists: Vec<Vec<SlotSet>>,
    ni_slots: HashMap<&'static str, SlotSet>,
    headwords: HashMap<&'static str, HeadwordUnion>,
}

fn parse_senses(text: &str) -> Result<Vec<SlotSet>, String> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    text.split(SENSE_SEPARATOR).map(SlotSet::parse).collect()
}

fn parse_ni(text: &str) -> Result<Option<SlotSet>, String> {
    if text.is_empty() {
        return Ok(None);
    }
    SlotSet::parse(text).map(Some)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum RowSource {
    Reliable,
    Union,
    Garbage,
}

fn parse_row_source(source: &str) -> Result<RowSource, String> {
    match source {
        "single" | "judged" | "override" | "derived" | "default" | "aux" | "phrase" => {
            Ok(RowSource::Reliable)
        }
        "union" => Ok(RowSource::Union),
        "garbage" => Ok(RowSource::Garbage),
        other => Err(format!("unknown source {other}")),
    }
}

fn parsed_once<V: Copy>(
    memo: &mut HashMap<&'static str, V>,
    text: &'static str,
    parse: impl FnOnce(&'static str) -> Result<V, String>,
) -> Result<V, String> {
    if let Some(&value) = memo.get(text) {
        return Ok(value);
    }
    let value = parse(text)?;
    memo.insert(text, value);
    Ok(value)
}

fn load_table() -> Result<GovernmentTable, String> {
    let text = VERB_GOVERNMENT_JA.text();
    let row_bound = line_bound(text);
    let mut table = GovernmentTable {
        slots: HashMap::with_capacity_and_hasher(row_bound, Default::default()),
        senses: HashMap::with_capacity_and_hasher(row_bound, Default::default()),
        sense_lists: Vec::new(),
        ni_slots: HashMap::default(),
        headwords: HashMap::with_capacity_and_hasher(row_bound, Default::default()),
    };
    let mut slots_of_text: HashMap<&'static str, SlotSet> = HashMap::default();
    let mut list_of_text: HashMap<&'static str, SenseListId> = HashMap::default();
    for row in VERB_GOVERNMENT_JA.read_rows(text)? {
        let row = row?;
        let lemma = row.cell(LEMMA_COLUMN);
        let slots = parsed_once(&mut slots_of_text, row.cell(SLOTS_COLUMN), SlotSet::parse)
            .map_err(|reason| row.cell_error(SLOTS_COLUMN, &reason))?;
        let source = parse_row_source(row.cell(SOURCE_COLUMN))
            .map_err(|reason| row.cell_error(SOURCE_COLUMN, &reason))?;
        let list = parsed_once(&mut list_of_text, row.cell(SENSES_COLUMN), |cell| {
            table.sense_lists.push(parse_senses(cell)?);
            Ok((table.sense_lists.len() - 1) as SenseListId)
        })
        .map_err(|reason| row.cell_error(SENSES_COLUMN, &reason))?;
        let ni = parse_ni(row.cell(NI_COLUMN))
            .map_err(|reason| row.cell_error(NI_COLUMN, &reason))?;
        let senses = &table.sense_lists[list as usize];
        if source != RowSource::Garbage {
            let reading = RowReading { chosen: slots, senses, ni };
            table.headwords.entry(headword_of(lemma)).or_default().absorb(&reading);
        }
        if source == RowSource::Reliable {
            table.slots.insert(lemma, slots);
        }
        if !senses.is_empty() {
            table.senses.insert(lemma, list);
        }
        if let Some(ni) = ni {
            table.ni_slots.insert(lemma, ni);
        }
    }
    Ok(table)
}

pub static TABLE: DataTable<GovernmentTable> = DataTable::new(load_table);

const NI_VERB_COLUMN: usize = 0;
const NI_VOICE_COLUMN: usize = 1;
const NI_ACTIVE_VOICE: &str = "active";
const NI_PASSIVE_VOICE: &str = "passive";

type VerbVoice = (&'static str, bool);

pub static NI_ARGUMENT_VERBS: DataTable<HashSet<VerbVoice>> = DataTable::new(load_ni_argument_verbs);

fn load_ni_argument_verbs() -> Result<HashSet<VerbVoice>, String> {
    crate::table_schema::NI_ARGUMENT_VERBS
        .read_rows(crate::table_schema::NI_ARGUMENT_VERBS.text())?
        .map(|row| {
            let row = row?;
            let passive = match row.cell(NI_VOICE_COLUMN) {
                NI_ACTIVE_VOICE => false,
                NI_PASSIVE_VOICE => true,
                _ => return Err(row.cell_error(NI_VOICE_COLUMN, "not a voice")),
            };
            Ok((row.cell(NI_VERB_COLUMN), passive))
        })
        .collect()
}

pub fn often_takes_ni_argument(lemma: &str, passive: bool) -> bool {
    let verbs: &HashSet<(&str, bool)> = NI_ARGUMENT_VERBS.get();
    verbs.contains(&(lemma, passive))
}

fn lookup_or_headword<'t, 'k, V>(
    map: &'t HashMap<&'static str, V>,
    key: &'k str,
    headword: impl FnOnce() -> &'k str,
) -> Option<&'t V> {
    map.get(key).or_else(|| map.get(headword()))
}

fn stored_key_in<V>(map: &HashMap<&'static str, V>, key: &str) -> Option<&'static str> {
    map.get_key_value(key).map(|(stored, _)| *stored)
}

impl GovernmentTable {
    fn stored_key(&self, key: &str) -> Option<&'static str> {
        stored_key_in(&self.slots, key)
            .or_else(|| stored_key_in(&self.senses, key))
            .or_else(|| stored_key_in(&self.ni_slots, key))
            .or_else(|| stored_key_in(&self.headwords, key))
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GovernmentKey(Option<&'static str>);

pub fn government_key_text(lemma: &str, sahen_noun: bool) -> Cow<'_, str> {
    if sahen_noun {
        Cow::Owned(format!("{lemma}{SAHEN_SUFFIX}"))
    } else {
        Cow::Borrowed(lemma)
    }
}

impl GovernmentKey {
    pub fn resolve(key: &str) -> Self {
        if key.is_empty() {
            return Self::default();
        }
        let table = TABLE.get();
        Self(table.stored_key(key).or_else(|| table.stored_key(headword_of(key))))
    }

    pub fn of_lemma(lemma: &str, sahen_noun: bool) -> Self {
        Self::resolve(&government_key_text(lemma, sahen_noun))
    }

    pub fn text(self) -> Option<&'static str> {
        self.0
    }
}

pub fn slots_of_key(key: GovernmentKey) -> Option<SlotSet> {
    let key = key.0?;
    lookup_or_headword(&TABLE.get().slots, key, || headword_of(key)).copied()
}

pub fn governs_instrumental(sense_key: GovernmentKey) -> bool {
    slots_of_key(sense_key).is_some_and(|slots| {
        slots.contains(SlotSet::INS) && !slots.intersects(PLACE_OR_RECIPIENT_SLOTS)
    })
}

fn senses_of_key(key: GovernmentKey) -> Option<&'static [SlotSet]> {
    let key = key.0?;
    let table = TABLE.get();
    let list = lookup_or_headword(&table.senses, key, || headword_of(key))?;
    Some(&table.sense_lists[*list as usize])
}

fn is_comparative_with_place(slots: &SlotSet) -> bool {
    slots.contains(SlotSet::CMP) && slots.intersects(PLACE_OR_RECIPIENT_SLOTS)
}

fn is_comparative_without_place(slots: &SlotSet) -> bool {
    slots.contains(SlotSet::CMP) && !slots.intersects(PLACE_OR_RECIPIENT_SLOTS)
}

fn has_comparative_place_sense(key: GovernmentKey) -> bool {
    senses_of_key(key).is_some_and(|senses| senses.iter().any(is_comparative_with_place))
}

pub fn governs_comparative(sense_key: GovernmentKey) -> bool {
    slots_of_key(sense_key).as_ref().is_some_and(is_comparative_without_place)
        && !has_comparative_place_sense(sense_key)
}

fn ni_slots_of_key(key: GovernmentKey) -> Option<SlotSet> {
    let key = key.0?;
    lookup_or_headword(&TABLE.get().ni_slots, key, || headword_of(key)).copied()
}

pub fn governs_ni_acc(sense_key: GovernmentKey) -> bool {
    ni_slots_of_key(sense_key).is_some_and(|slots| slots.contains(SlotSet::ACC))
}

pub fn governs_ni_ins(sense_key: GovernmentKey) -> bool {
    ni_slots_of_key(sense_key).is_some_and(|slots| slots.contains(SlotSet::INS))
}

pub fn governs_ni_dative(sense_key: GovernmentKey) -> bool {
    ni_slots_of_key(sense_key).is_some_and(|slots| slots.contains(SlotSet::DAT))
}

pub fn governs_quote(sense_key: GovernmentKey) -> bool {
    slots_of_key(sense_key).is_some_and(|slots| slots.contains(SlotSet::QUOTE))
}

pub fn governs_comitative(sense_key: GovernmentKey) -> bool {
    slots_of_key(sense_key).is_some_and(|slots| slots.contains(SlotSet::COM))
}

pub fn governs_source(sense_key: GovernmentKey) -> bool {
    slots_of_key(sense_key).is_some_and(|slots| slots.intersects(SOURCE_SLOTS))
}

pub fn chosen_slots_may_govern_ni(key: GovernmentKey) -> bool {
    slots_of_key(key).is_some_and(|slots| slots.intersects(NI_ARGUMENT_SLOTS))
}

fn headword_union(key: GovernmentKey) -> Option<&'static HeadwordUnion> {
    TABLE.get().headwords.get(headword_of(key.0?))
}

pub fn knows_headword(key: GovernmentKey) -> bool {
    headword_union(key).is_some()
}

pub fn any_row_may_govern_ni(key: GovernmentKey) -> bool {
    headword_union(key).is_none_or(|union| {
        union.any_frame_or_chosen_has(PLACE_OR_RECIPIENT_SLOTS)
            || union.facts.contains(HeadwordFacts::JUDGED_NI)
    })
}

pub fn every_row_takes_ni_argument(key: GovernmentKey) -> bool {
    headword_union(key)
        .is_some_and(|union| !union.facts.contains(HeadwordFacts::ROW_WITHOUT_NI_ARGUMENT))
}

pub fn any_row_judges_ni(key: GovernmentKey) -> bool {
    headword_union(key).is_some_and(|union| union.facts.contains(HeadwordFacts::JUDGED_NI))
}

pub fn any_row_governs_source(key: GovernmentKey) -> bool {
    headword_union(key).is_some_and(|union| union.chosen.contains(SlotSet::SRC))
}

pub fn governs_without_source(key: GovernmentKey) -> bool {
    match key.0.and_then(|text| TABLE.get().slots.get(text)) {
        Some(own_row) => !own_row.intersects(SOURCE_SLOTS),
        None => headword_union(key)
            .is_some_and(|union| !union.chosen.intersects(SOURCE_SLOTS)),
    }
}

pub fn no_row_takes_object(key: GovernmentKey) -> bool {
    headword_union(key).is_some_and(|union| !union.chosen.contains(SlotSet::ACC))
}

pub fn any_row_governs_quote(key: GovernmentKey) -> bool {
    headword_union(key).is_some_and(|union| union.any_frame_or_chosen_has(SlotSet::QUOTE))
}

pub fn chosen_sense_takes_only_an_object(key: GovernmentKey) -> bool {
    headword_union(key).is_some_and(|union| {
        union.chosen.contains(SlotSet::ACC)
            && !union.chosen.intersects(NI_ARGUMENT_SLOTS)
            && !union.facts.contains(HeadwordFacts::JUDGED_NI)
    })
}

pub fn any_frame_has(key: GovernmentKey, slot: SlotSet) -> Option<bool> {
    headword_union(key)
        .filter(|union| union.facts.contains(HeadwordFacts::HAS_FRAMES))
        .map(|union| union.frames.contains(slot))
}

fn every_sense_takes_object(senses: &[SlotSet]) -> bool {
    !senses.is_empty() && senses.iter().all(|sense| sense.contains(SlotSet::ACC))
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum ObjectDemand {
    InNoSense,
    InNoSenseBesideSource,
    NotInEverySense,
    InEverySense,
    InEverySenseBesideNiArgument,
}

fn object_demand(senses: &[SlotSet], derived: bool) -> ObjectDemand {
    let in_some_sense = |slots| senses.iter().any(|sense| sense.intersects(slots));
    if !derived && !senses.is_empty() && !in_some_sense(SlotSet::ACC) {
        if in_some_sense(SOURCE_SLOTS) {
            ObjectDemand::InNoSenseBesideSource
        } else {
            ObjectDemand::InNoSense
        }
    } else if !every_sense_takes_object(senses) {
        ObjectDemand::NotInEverySense
    } else if senses.iter().any(|sense| sense.intersects(NI_ARGUMENT_SLOTS)) {
        ObjectDemand::InEverySenseBesideNiArgument
    } else {
        ObjectDemand::InEverySense
    }
}

fn load_object_demand_by_stem() -> Result<HashMap<&'static str, ObjectDemand>, String> {
    let mut stems = HashMap::default();
    for row in VERB_GOVERNMENT.read_rows(VERB_GOVERNMENT.text())? {
        let row = row?;
        if row.cell(HEAD_SOURCE_COLUMN) == GARBAGE_SOURCE {
            continue;
        }
        let stem = row
            .cell(HEAD_COLUMN)
            .strip_suffix(DICTIONARY_ENDING)
            .ok_or_else(|| row.cell_error(HEAD_COLUMN, "the dictionary form does not end with `다`"))?;
        let senses = parse_senses(row.cell(HEAD_SENSES_COLUMN))
            .map_err(|reason| row.cell_error(HEAD_SENSES_COLUMN, &reason))?;
        let derived = row.cell(HEAD_SOURCE_COLUMN).starts_with(DERIVED_SOURCE_PREFIX);
        stems.insert(stem, object_demand(&senses, derived));
    }
    Ok(stems)
}

pub static OBJECT_DEMAND_BY_STEM: DataTable<HashMap<&'static str, ObjectDemand>> =
    DataTable::new(load_object_demand_by_stem);

pub fn korean_stem_never_takes_object(stem: &str) -> bool {
    OBJECT_DEMAND_BY_STEM.get().get(stem).is_some_and(|demand| *demand == ObjectDemand::InNoSense)
}

pub fn korean_verb_has_no_object_slot(dictionary_form: &str) -> bool {
    dictionary_form.strip_suffix(DICTIONARY_ENDING).is_some_and(korean_stem_has_no_object_slot)
}

pub fn korean_stem_has_no_object_slot(stem: &str) -> bool {
    OBJECT_DEMAND_BY_STEM.get().get(stem).is_some_and(|demand| {
        matches!(demand, ObjectDemand::InNoSense | ObjectDemand::InNoSenseBesideSource)
    })
}

pub fn korean_stem_takes_only_object_senses(stem: &str) -> bool {
    let known = OBJECT_DEMAND_BY_STEM.get();
    let head_word = stem.rsplit(WORD_SEPARATOR).next().unwrap_or(stem);
    known
        .get(stem)
        .or_else(|| known.get(head_word))
        .is_some_and(|demand| {
            matches!(demand, ObjectDemand::InEverySense | ObjectDemand::InEverySenseBesideNiArgument)
        })
}

pub fn korean_verb_needs_only_a_bare_object(dictionary_form: &str) -> bool {
    !dictionary_form.contains(WORD_SEPARATOR)
        && dictionary_form
            .strip_suffix(DICTIONARY_ENDING)
            .and_then(|stem| OBJECT_DEMAND_BY_STEM.get().get(stem))
            .is_some_and(|demand| *demand == ObjectDemand::InEverySense)
}
