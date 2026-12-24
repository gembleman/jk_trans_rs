#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Profile {
    pub name: &'static str,
    pub underscore: bool,
    pub bare_flags: bool,
}

const STAGE_ONE: Profile = Profile {
    name: "rewrite",
    underscore: true,
    bare_flags: true,
};

const STAGE_TWO: Profile = Profile {
    name: "table",
    underscore: false,
    bare_flags: false,
};

pub const CHAIN: Profile = Profile {
    name: "chain",
    underscore: false,
    bare_flags: false,
};

pub const REWRITE: Profile = STAGE_ONE;

pub const COMMON: Profile = Profile { name: "common", ..STAGE_ONE };

pub const GUARD: Profile = Profile { name: "guard", ..STAGE_ONE };

pub const TABLE: Profile = STAGE_TWO;

pub const FACT: Profile = Profile { name: "fact", ..STAGE_TWO };

pub const ALL: [&Profile; 6] = [&CHAIN, &REWRITE, &COMMON, &TABLE, &FACT, &GUARD];
