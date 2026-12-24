use crate::effects::Effect;

#[inline(always)]
pub(in crate::effects) fn run_begins() {}

#[inline(always)]
pub(in crate::effects) fn drops(_effect: &Effect) -> bool {
    false
}

#[inline(always)]
pub(in crate::effects) fn after_emit() {}

pub fn report() {}
