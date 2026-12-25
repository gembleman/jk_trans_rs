use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::noun_facet::{self, FacetId, TokenRun};
use crate::table_schema::{NOUN_CLASS, NOUN_CLASS_KEY_PREFIX, NOUN_CLASS_TAGS};
use crate::token::{Token, joined_surface, pos};
use std::sync::OnceLock;

const LEMMA_COLUMN: usize = 0;
const POS_COLUMN: usize = 1;
const CLASSES_COLUMN: usize = 2;
const CLASS_SEPARATOR: char = ',';
const COMPOUND_JOINER: &str = "+";
const NUMERAL_KEY: &str = "<数>";
const FACET_BACKED_CLASSES: [NounClass; 5] =
    [NounClass::Person, NounClass::Vehicle, NounClass::Container, NounClass::Time, NounClass::Place];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NounClass {
    Place,
    Vehicle,
    Container,
    Tool,
    Body,
    Material,
    Medium,
    Ability,
    Event,
    Activity,
    Cause,
    Emotion,
    Time,
    Person,
    Group,
    Org,
    Setting,
    Manner,
    Quantity,
    Abstract,
    Formal,
    Adverbial,
    Other,
    Animal,
    Weather,
    Device,
    Food,
    Garment,
    Footwear,
    Award,
    Medal,
    Rank,
}

const CLASSES_IN_TAG_ORDER: [NounClass; 32] = [
    NounClass::Place,
    NounClass::Vehicle,
    NounClass::Container,
    NounClass::Tool,
    NounClass::Body,
    NounClass::Material,
    NounClass::Medium,
    NounClass::Ability,
    NounClass::Event,
    NounClass::Activity,
    NounClass::Cause,
    NounClass::Emotion,
    NounClass::Time,
    NounClass::Person,
    NounClass::Group,
    NounClass::Org,
    NounClass::Setting,
    NounClass::Manner,
    NounClass::Quantity,
    NounClass::Abstract,
    NounClass::Formal,
    NounClass::Adverbial,
    NounClass::Other,
    NounClass::Animal,
    NounClass::Weather,
    NounClass::Device,
    NounClass::Food,
    NounClass::Garment,
    NounClass::Footwear,
    NounClass::Award,
    NounClass::Medal,
    NounClass::Rank,
];

impl NounClass {
    pub fn is_animate(self) -> bool {
        matches!(self, NounClass::Person | NounClass::Animal)
    }

    pub fn moves_by_itself(self) -> bool {
        self.is_animate() || self == NounClass::Vehicle
    }

    pub fn is_countable_object(self) -> bool {
        matches!(
            self,
            NounClass::Tool | NounClass::Container | NounClass::Vehicle | NounClass::Material | NounClass::Body
        )
    }
}

struct PosRow {
    pos: &'static str,
    classes: Vec<NounClass>,
}

pub struct NounClassTable {
    rows: HashMap<&'static str, Vec<PosRow>>,
    longest_key_chars: usize,
}

fn parse_classes(text: &str) -> Result<Vec<NounClass>, String> {
    text.split(CLASS_SEPARATOR)
        .map(|name| class_named(name).ok_or_else(|| format!("unknown class {name}")))
        .collect()
}

pub fn class_named(name: &str) -> Option<NounClass> {
    let index = NOUN_CLASS_TAGS.iter().position(|tag| *tag == name)?;
    Some(CLASSES_IN_TAG_ORDER[index])
}

pub fn class_tag(class: NounClass) -> &'static str {
    let index = CLASSES_IN_TAG_ORDER.iter().position(|ordered| *ordered == class).unwrap_or(0);
    NOUN_CLASS_TAGS[index]
}

pub fn class_key(class: NounClass) -> String {
    let tag = class_tag(class);
    let mut key = String::with_capacity(NOUN_CLASS_KEY_PREFIX.len_utf8() + tag.len());
    key.push(NOUN_CLASS_KEY_PREFIX);
    key.push_str(tag);
    key
}

fn load_table() -> Result<NounClassTable, String> {
    let source_rows = data_table::load_rows(&NOUN_CLASS)?;
    let mut rows: HashMap<&'static str, Vec<PosRow>> =
        HashMap::with_capacity_and_hasher(source_rows.len(), Default::default());
    for row in &source_rows {
        let classes = parse_classes(row.cell(CLASSES_COLUMN))
            .map_err(|reason| row.cell_error(CLASSES_COLUMN, &reason))?;
        let pos = row.cell(POS_COLUMN);
        rows.entry(row.cell(LEMMA_COLUMN)).or_default().push(PosRow { pos, classes });
    }
    let longest_key_chars = rows.keys().map(|key| key.chars().count()).max().unwrap_or(0);
    Ok(NounClassTable { rows, longest_key_chars })
}

pub static TABLE: DataTable<NounClassTable> = DataTable::new(load_table);

pub fn noun_classes(lemma: &str, pos: &str) -> &'static [NounClass] {
    let Some(candidates) = TABLE.get().rows.get(lemma) else {
        return &[];
    };
    let chosen = candidates.iter().find(|row| row.pos == pos).or_else(|| candidates.first());
    chosen.map_or(&[][..], |row| row.classes.as_slice())
}

pub fn token_noun_classes(token: &Token) -> &'static [NounClass] {
    noun_classes(token.lemma.as_str(), token.pos.as_str())
}

fn compound_key_lemma(token: &Token) -> &str {
    if token.is(pos::NOUN_NUMERAL) { NUMERAL_KEY } else { token.lemma.as_str() }
}

pub fn compound_noun_classes(first: &Token, last: &Token) -> &'static [NounClass] {
    let lemma = [compound_key_lemma(first), COMPOUND_JOINER, last.lemma.as_str()].concat();
    if !TABLE.get().rows.contains_key(lemma.as_str()) {
        return &[];
    }
    let pos = [first.pos.as_str(), COMPOUND_JOINER, last.pos.as_str()].concat();
    noun_classes(&lemma, &pos)
}

fn joins_compound_key(first: &Token, last: &Token) -> bool {
    last.is(pos::SUFFIX)
        || (last.is(pos::NOUN) && (first.is(pos::NOUN) || first.is(pos::PREFIX)))
}

pub fn token_noun_classes_after(
    previous: Option<&Token>,
    token: &Token,
) -> &'static [NounClass] {
    previous
        .filter(|first| joins_compound_key(first, token))
        .map(|first| compound_noun_classes(first, token))
        .filter(|classes| !classes.is_empty())
        .unwrap_or_else(|| token_noun_classes(token))
}

pub fn spanning_noun_classes(before: &[Token]) -> &'static [NounClass] {
    let Some(head) = before.last() else { return &[] };
    let reach = TABLE.get().longest_key_chars;
    let mut first = before.len();
    let mut chars = 0;
    while first > 0 {
        chars += before[first - 1].surface.chars().count();
        if chars > reach {
            break;
        }
        first -= 1;
    }
    let joined = joined_surface(&before[first..]);
    let mut offset = 0;
    (first..before.len() - 1)
        .map(|start| {
            let classes = noun_classes(&joined[offset..], head.pos.as_str());
            offset += before[start].surface.len();
            classes
        })
        .find(|classes| !classes.is_empty())
        .unwrap_or_default()
}

pub enum NounClassReading {
    Table(&'static [NounClass]),
    Facets(Vec<NounClass>),
}

impl NounClassReading {
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Table(classes) => classes.is_empty(),
            Self::Facets(classes) => classes.is_empty(),
        }
    }

    pub fn holds_where(&self, test: impl Fn(NounClass) -> bool) -> bool {
        match self {
            Self::Table(classes) => classes.first().is_some_and(|&class| test(class)),
            Self::Facets(classes) => classes.iter().any(|&class| test(class)),
        }
    }

    pub fn holds(&self, class: NounClass) -> bool {
        self.holds_where(|held| held == class)
    }

    pub fn holds_any(&self, wanted: &[NounClass]) -> bool {
        self.holds_where(|held| wanted.contains(&held))
    }

    pub fn holds_any_ahead_of(&self, wanted: &[NounClass], rival: NounClass) -> bool {
        match self {
            Self::Table(_) => self.holds_any(wanted),
            Self::Facets(_) => self.holds_any(wanted) && !self.contains_any(&[rival]),
        }
    }

    pub fn contains_any(&self, unwanted: &[NounClass]) -> bool {
        let classes: &[NounClass] = match self {
            Self::Table(classes) => classes,
            Self::Facets(classes) => classes,
        };
        classes.iter().any(|class| unwanted.contains(class))
    }
}

struct FacetBackedClasses {
    facets: Vec<FacetId>,
    classes: Vec<NounClass>,
}

fn facet_backed_classes() -> &'static FacetBackedClasses {
    static BACKED: OnceLock<FacetBackedClasses> = OnceLock::new();
    BACKED.get_or_init(|| {
        let mut backed = FacetBackedClasses { facets: Vec::new(), classes: Vec::new() };
        for class in FACET_BACKED_CLASSES {
            if let Some(&facet) = noun_facet::facet_ids(std::iter::once(class_tag(class))).first() {
                backed.facets.push(facet);
                backed.classes.push(class);
            }
        }
        backed
    })
}

pub fn facet_noun_classes(run: &(impl TokenRun + ?Sized), index: usize) -> Vec<NounClass> {
    let backed = facet_backed_classes();
    let present = noun_facet::token_sole_noun_facets(run, index, &backed.facets);
    backed
        .facets
        .iter()
        .zip(&backed.classes)
        .filter(|(facet, _)| present.contains(facet))
        .map(|(_, &class)| class)
        .collect()
}

pub fn heading_noun_classes(run: &(impl TokenRun + ?Sized), index: usize) -> &'static [NounClass] {
    let backed = facet_backed_classes();
    noun_facet::heading_chain_sole_facet(run, index, &backed.facets)
        .map_or(&[], |at| std::slice::from_ref(&backed.classes[at]))
}

pub fn has_facet_sense(run: &(impl TokenRun + ?Sized), index: usize, class: NounClass) -> bool {
    let backed = facet_backed_classes();
    let Some(at) = backed.classes.iter().position(|&backed_class| backed_class == class) else {
        return false;
    };
    noun_facet::token_has_noun_facet(run, index, &backed.facets[at..=at])
}
