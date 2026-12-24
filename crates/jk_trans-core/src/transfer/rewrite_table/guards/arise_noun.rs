use crate::noun_class::{self, NounClass};
use crate::token::{pos, Token};

const ARISE_SUBJECT_CLASSES: [NounClass; 8] = [
    NounClass::Place,
    NounClass::Vehicle,
    NounClass::Container,
    NounClass::Tool,
    NounClass::Body,
    NounClass::Material,
    NounClass::Cause,
    NounClass::Weather,
];

pub fn arise_subject_noun(token: &Token) -> bool {
    !token.is(pos::SURU_CAPABLE)
        && noun_class::token_noun_classes(token)
            .first()
            .is_some_and(|class| ARISE_SUBJECT_CLASSES.contains(class))
}
