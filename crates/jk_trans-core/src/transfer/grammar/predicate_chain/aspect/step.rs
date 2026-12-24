use super::*;

pub struct Closing {
    stem: Option<Stem>,
    inflection: Inflection,
    notes: Vec<Note>,
}

pub enum Step {
    Pass,
    Close(Closing),
    Return(Proposal),
}

impl Step {
    pub fn done_with(stem: Stem, inflection: Inflection, notes: Vec<Note>) -> Self {
        Step::Close(Closing { stem: Some(stem), inflection, notes })
    }

    pub fn resolve(self, carried: Stem) -> Result<Proposal, Stem> {
        match self {
            Step::Pass => Err(carried),
            Step::Close(closing) => Ok(Proposal::Done(
                closing.stem.unwrap_or(carried),
                closing.inflection,
                closing.notes,
            )),
            Step::Return(proposal) => Ok(proposal),
        }
    }
}
