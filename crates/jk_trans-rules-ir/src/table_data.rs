use crate::generate_schema::{FixedMode, Particle};

named_enum! {
    FollowRun {
        Any, Bare, AbsorbDative
    }
}

named_enum! {
    TailNeed {
        Copula, Open, Closing
    }
}

named_enum! {
    NounLink {
        Tensed, Prospective, Past, Gi
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub enum FollowFrame<'a> {
    Focus(Particle),
    Fixed { text: &'a str, mode: FixedMode },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct NounHead<'a> {
    pub follow: FollowRun,
    pub tail: TailNeed,
    pub lead: Option<&'a str>,
    pub link: NounLink,
    pub word: &'a str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, crate::wire::Wire)]
pub struct LoanGloss<'a> {
    pub value: &'a str,
    pub coda: &'a str,
    pub letters: &'a str,
}
