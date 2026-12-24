use crate::noun_class::{self, NounClass};
use crate::token::Token;

const TIME_SPAN_CLASSES: [NounClass; 3] = [NounClass::Time, NounClass::Event, NounClass::Activity];

pub fn time_span_noun(token: &Token) -> bool {
    noun_class::token_noun_classes(token)
        .first()
        .is_some_and(|class| TIME_SPAN_CLASSES.contains(class))
}
