use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::SAHEN_ACTIVE_FORMS;

const NOUN_COLUMN: usize = 0;
const GLOSS_COLUMN: usize = 1;
const FRAME_COLUMN: usize = 2;
const PREDICATE_COLUMN: usize = 3;
const PREDICATE_ENDING: char = '다';
const ANY_FRAME: &str = "any";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubjectMark {
    Ga,
    Topic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SubjectClass {
    Person,
    Thing,
    Unclassed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveFrame {
    Bare,
    BareAdnominal,
    Subject(SubjectMark, SubjectClass),
}

impl ActiveFrame {
    fn parse(text: &str) -> Option<Self> {
        let subject = |mark, class| Some(Self::Subject(mark, class));
        match text {
            "none" => Some(Self::Bare),
            "adn" => Some(Self::BareAdnominal),
            "gaP" => subject(SubjectMark::Ga, SubjectClass::Person),
            "gaT" => subject(SubjectMark::Ga, SubjectClass::Thing),
            "gaU" => subject(SubjectMark::Ga, SubjectClass::Unclassed),
            "topP" => subject(SubjectMark::Topic, SubjectClass::Person),
            "topT" => subject(SubjectMark::Topic, SubjectClass::Thing),
            "topU" => subject(SubjectMark::Topic, SubjectClass::Unclassed),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct ActiveNoun {
    gloss: &'static str,
    framed: Vec<(ActiveFrame, &'static str)>,
    anywhere: Option<&'static str>,
}

impl ActiveNoun {
    pub fn has_framed_predicates(&self) -> bool {
        !self.framed.is_empty()
    }

    pub fn framed_predicate(&self, frame: ActiveFrame) -> Option<&'static str> {
        self.framed.iter().find(|(known, _)| *known == frame).map(|&(_, predicate)| predicate)
    }

    pub fn predicate_anywhere(&self) -> Option<&'static str> {
        self.anywhere
    }
}

type ActiveNouns = HashMap<&'static str, ActiveNoun>;

fn load_table() -> Result<ActiveNouns, String> {
    let rows = data_table::load_rows(&SAHEN_ACTIVE_FORMS)?;
    let mut nouns = ActiveNouns::with_capacity_and_hasher(rows.len(), Default::default());
    for row in &rows {
        let gloss = row.cell(GLOSS_COLUMN);
        let predicate = row.cell(PREDICATE_COLUMN);
        if !predicate.ends_with(PREDICATE_ENDING) {
            return Err(row.cell_error(PREDICATE_COLUMN, "dictionary form of a predicate"));
        }
        let noun = nouns
            .entry(row.cell(NOUN_COLUMN))
            .or_insert_with(|| ActiveNoun { gloss, framed: Vec::new(), anywhere: None });
        if noun.gloss != gloss {
            return Err(row.cell_error(GLOSS_COLUMN, "same reference translation as an earlier row of the same noun"));
        }
        let frame_text = row.cell(FRAME_COLUMN);
        let repeated = if frame_text == ANY_FRAME {
            noun.anywhere.replace(predicate).is_some()
        } else {
            let frame = ActiveFrame::parse(frame_text).ok_or_else(|| {
                row.cell_error(FRAME_COLUMN, "any·none·adn·gaP·gaT·gaU·topP·topT·topU")
            })?;
            let repeated = noun.framed_predicate(frame).is_some();
            noun.framed.push((frame, predicate));
            repeated
        };
        if repeated {
            return Err(row.cell_error(FRAME_COLUMN, "an earlier row has the same slot of the same noun"));
        }
    }
    Ok(nouns)
}

pub(crate) static TABLE: DataTable<ActiveNouns> = DataTable::new(load_table);

pub fn active_noun(noun: &str, gloss: &str) -> Option<&'static ActiveNoun> {
    TABLE.get().get(noun).filter(|found| found.gloss == gloss)
}
