use super::*;
use crate::transfer::table_eval::static_tables::{
    PARTICLE_BASIC_CASE_REF, PARTICLE_GENITIVE_NO_REF, PARTICLE_N_NI_REF,
};

pub fn recognize_basic_case(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_BASIC_CASE_REF, probe).into()
}

pub fn recognize_no(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_GENITIVE_NO_REF, probe).into()
}

pub fn recognize_n_ni(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_N_NI_REF, probe).into()
}
