const KOREAN_ADVERB_ENDING: char = '이';
const KOREAN_SIMILE_STEM_END: char = '같';

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeadParticle {
    Bare,
    Subject,
    Object,
    Ni,
    Ege,
    Eseo,
    Ro,
    Wa,
    Gwa,
    Topic,
    Also,
    Only,
    Until,
    Than,
}

impl LeadParticle {
    pub fn is_case(self) -> bool {
        matches!(self, Self::Subject | Self::Object)
    }

    pub fn is_object(self) -> bool {
        self == Self::Object
    }

    pub fn is_adverbial_set(self) -> bool {
        matches!(self, Self::Ni | Self::Ege | Self::Eseo | Self::Ro | Self::Wa)
    }
}

const LEAD_PARTICLE_SPELLINGS: [(&str, LeadParticle); 17] = [
    ("이", LeadParticle::Subject),
    ("가", LeadParticle::Subject),
    ("을", LeadParticle::Object),
    ("를", LeadParticle::Object),
    ("에게", LeadParticle::Ege),
    ("에서", LeadParticle::Eseo),
    ("에", LeadParticle::Ni),
    ("으로", LeadParticle::Ro),
    ("로", LeadParticle::Ro),
    ("와", LeadParticle::Wa),
    ("과", LeadParticle::Gwa),
    ("은", LeadParticle::Topic),
    ("는", LeadParticle::Topic),
    ("도", LeadParticle::Also),
    ("만", LeadParticle::Only),
    ("까지", LeadParticle::Until),
    ("보다", LeadParticle::Than),
];

fn analyze_lead(lead: &str) -> (LeadParticle, usize) {
    LEAD_PARTICLE_SPELLINGS
        .iter()
        .find_map(|&(spelling, particle)| {
            let noun = lead.strip_suffix(spelling)?;
            (!particle.is_case() || !noun.is_empty()).then_some((particle, noun.len()))
        })
        .unwrap_or((LeadParticle::Bare, lead.len()))
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PhraseSplit {
    lead_length: u32,
    predicate_start: u32,
    noun_length: u32,
    particle: LeadParticle,
    aligned: bool,
    particle_less: bool,
}

impl PhraseSplit {
    pub(super) fn of(phrase: &str, has_voice_phrases: bool) -> Option<Self> {
        let lead_length = phrase.find(' ')?;
        let predicate_start = phrase.rfind(' ')? + 1;
        let lead = &phrase[..lead_length];
        let (particle, noun_length) = analyze_lead(lead);
        let two_eojeols = predicate_start == lead_length + 1;
        let aligned = two_eojeols
            && !has_voice_phrases
            && particle.is_case()
            && !looks_like_adverb(&lead[..noun_length], lead);
        let particle_less = two_eojeols && particle == LeadParticle::Bare;
        Some(Self {
            lead_length: lead_length as u32,
            predicate_start: predicate_start as u32,
            noun_length: noun_length as u32,
            particle,
            aligned,
            particle_less,
        })
    }
}

fn looks_like_adverb(stem: &str, lead: &str) -> bool {
    lead.ends_with(KOREAN_ADVERB_ENDING)
        && (stem.ends_with(KOREAN_SIMILE_STEM_END) || is_reduplicated(stem))
}

pub fn is_reduplicated(stem: &str) -> bool {
    let syllables = stem.chars().count();
    let half = stem.char_indices().nth(syllables / 2).map_or(0, |(offset, _)| offset);
    syllables.is_multiple_of(2) && stem[..half] == stem[half..]
}

#[derive(Clone, Copy, Debug)]
pub struct CollocationObject<'a> {
    pub noun: &'a str,
    pub particle: LeadParticle,
}

#[derive(Clone, Copy, Debug)]
pub struct CollocationHead<'a> {
    pub text: &'a str,
    pub lead: &'a str,
    pub noun: &'a str,
    pub particle: LeadParticle,
    pub particle_less: bool,
}

impl<'a> CollocationHead<'a> {
    pub fn object(&self) -> Option<CollocationObject<'a>> {
        self.particle
            .is_case()
            .then_some(CollocationObject { noun: self.noun, particle: self.particle })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CollocationParts<'a> {
    pub head: Option<CollocationHead<'a>>,
    pub predicate: &'a str,
    aligned: bool,
}

impl<'a> CollocationParts<'a> {
    pub(super) fn of(phrase: &'a str, split: Option<PhraseSplit>) -> Self {
        let Some(split) = split else {
            return Self { head: None, predicate: phrase, aligned: false };
        };
        let predicate_start = split.predicate_start as usize;
        let lead = &phrase[..split.lead_length as usize];
        let head = CollocationHead {
            text: &phrase[..predicate_start - 1],
            lead,
            noun: &lead[..split.noun_length as usize],
            particle: split.particle,
            particle_less: split.particle_less,
        };
        Self { head: Some(head), predicate: &phrase[predicate_start..], aligned: split.aligned }
    }

    pub fn aligned_object(&self) -> Option<CollocationObject<'a>> {
        self.head.filter(|_| self.aligned)?.object()
    }
}
