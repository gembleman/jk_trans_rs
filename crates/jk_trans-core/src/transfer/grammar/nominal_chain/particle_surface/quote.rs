use super::*;
use crate::transfer::table_eval::static_tables::{
    PARTICLE_QUOTE_KA_YARA_REF, PARTICLE_QUOTE_NARI_REF, PARTICLE_QUOTE_REF, PARTICLE_QUOTE_TARA_REF,
    PARTICLE_QUOTE_TTE_REF,
};

pub fn recognize_nari(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_QUOTE_NARI_REF, probe).into()
}

pub fn recognize_tara(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_QUOTE_TARA_REF, probe).into()
}

pub fn recognize_tte(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_QUOTE_TTE_REF, probe).into()
}

pub fn recognize_ka_yara(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_QUOTE_KA_YARA_REF, probe).into()
}

pub fn recognize_tari(probe: &ParticleProbe) -> Recognition {
    lookup_sense(PARTICLE_QUOTE_REF, probe).into()
}
