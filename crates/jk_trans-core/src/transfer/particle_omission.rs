use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::hangul;
use crate::linear_model::{BinaryModel, LinearModels};
use crate::table_schema::{
    PARTICLE_OMISSION_RULE, PARTICLE_OMISSION_WEIGHTS, PARTICLE_OMISSION_WORD,
};
use crate::transfer::grammar::nominal_chain::{NominalChainMatch, NominalTail, ParticleKind};
use crate::transfer::omission_sites::OmissionSite;
use crate::transfer::plan::{PlanNode, PlanNodeKind, PlanOrigin};

const ANY_CLASS: &str = "*";
const WORD_SIDE_CELL: usize = 0;
const WORD_CELL: usize = 1;
const WORD_CLASS_CELL: usize = 2;
const RULE_FAMILY_CELL: usize = 0;
const RULE_NOUN_CLASS_CELL: usize = 1;
const RULE_NEXT_CLASS_CELL: usize = 2;
const RULE_DECISION_CELL: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, strum::EnumString, strum::IntoStaticStr)]
pub enum OmittedParticle {
    #[strum(serialize = "의")]
    Genitive,
    #[strum(serialize = "에")]
    Dative,
    #[strum(serialize = "을를")]
    Object,
    #[strum(serialize = "이가")]
    Subject,
    #[strum(serialize = "은는")]
    Topic,
    #[strum(serialize = "도")]
    Additive,
}

impl OmittedParticle {
    fn of(particles: &[ParticleKind]) -> Option<Self> {
        match particles {
            [ParticleKind::Genitive] => Some(Self::Genitive),
            [ParticleKind::Dative { personal: false }] => Some(Self::Dative),
            [ParticleKind::Object] => Some(Self::Object),
            _ => None,
        }
    }

    fn of_clause_role(particles: &[ParticleKind]) -> Option<Self> {
        match particles {
            [ParticleKind::Subject] => Some(Self::Subject),
            [ParticleKind::Topic] => Some(Self::Topic),
            [ParticleKind::Additive] => Some(Self::Additive),
            _ => None,
        }
    }

    pub fn model(self) -> Option<&'static BinaryModel> {
        WEIGHTS.get().binary(self.into()).ok()
    }
}

fn load_weights() -> Result<LinearModels, String> {
    let models = LinearModels::load(&PARTICLE_OMISSION_WEIGHTS)?;
    for name in models.names() {
        name.parse::<OmittedParticle>()
            .map_err(|_| format!("omitted particle model {name}: particle variant is 의·에·을를·이가·은는·도"))?;
        models.binary(name)?;
    }
    Ok(models)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum RuleDecision {
    Drop,
    Keep,
}

#[derive(Clone, Copy, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum WordSide {
    Noun,
    NounSuffix,
    Next,
}

type WordClasses = HashMap<&'static str, &'static str>;

#[derive(Default)]
pub struct OmissionRules {
    noun_classes: WordClasses,
    noun_suffix_classes: WordClasses,
    next_classes: WordClasses,
    decisions: HashMap<(OmittedParticle, &'static str, &'static str), RuleDecision>,
}

impl OmissionRules {
    pub fn noun_class(&self, noun: &str) -> Option<&'static str> {
        let suffix_class = || {
            noun.char_indices().find_map(|(at, _)| self.noun_suffix_classes.get(&noun[at..]))
        };
        self.noun_classes.get(noun).or_else(suffix_class).copied()
    }

    pub fn next_class(&self, next_word: &str) -> Option<&'static str> {
        self.next_classes.get(next_word).copied()
    }

    pub fn decide(
        &self,
        particle: OmittedParticle,
        noun: &str,
        next_word: &str,
    ) -> Option<RuleDecision> {
        let noun_class = self.noun_class(noun);
        let next_class = self.next_class(next_word);
        let any = Some(ANY_CLASS);
        [(noun_class, next_class), (noun_class, any), (any, next_class)]
            .into_iter()
            .find_map(|(noun_class, next_class)| {
                self.decisions.get(&(particle, noun_class?, next_class?)).copied()
            })
    }

    fn declares(classes: &WordClasses, class: &str) -> bool {
        class == ANY_CLASS || classes.values().any(|declared| *declared == class)
    }
}

fn load_rules() -> Result<OmissionRules, String> {
    let mut rules = OmissionRules::default();
    for row in data_table::load_rows(&PARTICLE_OMISSION_WORD)? {
        let side = row.cell(WORD_SIDE_CELL).parse::<WordSide>()
            .map_err(|_| row.cell_error(WORD_SIDE_CELL, "side is noun·noun_suffix·next"))?;
        let classes = match side {
            WordSide::Noun => &mut rules.noun_classes,
            WordSide::NounSuffix => &mut rules.noun_suffix_classes,
            WordSide::Next => &mut rules.next_classes,
        };
        if classes.insert(row.cell(WORD_CELL), row.cell(WORD_CLASS_CELL)).is_some() {
            return Err(row.cell_error(WORD_CELL, "an earlier row has the same word row"));
        }
    }
    for row in data_table::load_rows(&PARTICLE_OMISSION_RULE)? {
        let particle = row.cell(RULE_FAMILY_CELL).parse::<OmittedParticle>()
            .map_err(|_| row.cell_error(RULE_FAMILY_CELL, "particle variant is 의·에·을를·이가·은는·도"))?;
        let noun_class = row.cell(RULE_NOUN_CLASS_CELL);
        if !OmissionRules::declares(&rules.noun_classes, noun_class)
            && !OmissionRules::declares(&rules.noun_suffix_classes, noun_class)
        {
            return Err(row.cell_error(RULE_NOUN_CLASS_CELL, "noun class not in the word table"));
        }
        let next_class = row.cell(RULE_NEXT_CLASS_CELL);
        if !OmissionRules::declares(&rules.next_classes, next_class)
            || (noun_class == ANY_CLASS && next_class == ANY_CLASS)
        {
            return Err(row.cell_error(RULE_NEXT_CLASS_CELL, "next word class not in the word table"));
        }
        let decision = row.cell(RULE_DECISION_CELL).parse::<RuleDecision>()
            .map_err(|_| row.cell_error(RULE_DECISION_CELL, "decision is drop·keep"))?;
        if rules.decisions.insert((particle, noun_class, next_class), decision).is_some() {
            return Err(row.cell_error(RULE_NEXT_CLASS_CELL, "an earlier row has the same rule row"));
        }
    }
    Ok(rules)
}

pub static RULES: DataTable<OmissionRules> = DataTable::new(load_rules);

pub fn omit_particles(nodes: &mut [PlanNode]) {
    let mut omitted_in_clause = false;
    for index in 0..nodes.len() {
        if stands_without_role_particle(&nodes[index]) {
            omit_particle(&mut nodes[index]);
        } else if !omitted_in_clause && omittable(nodes, index) {
            omit_particle(&mut nodes[index]);
            omitted_in_clause = true;
        }
        if closes_clause(&nodes[index]) {
            omitted_in_clause = false;
        }
    }
}

fn stands_without_role_particle(node: &PlanNode) -> bool {
    let Some(chain) = nominal_chain(node).filter(|chain| chain.tail == NominalTail::None) else {
        return false;
    };
    let Some(word) = chain.words.last().filter(|word| word.realized_particles.is_none()) else {
        return false;
    };
    let noun = word.korean.rsplit(' ').next().unwrap_or_default();
    OmittedParticle::of_clause_role(&chain.particles)
        .and_then(|particle| RULES.get().decide(particle, noun, ""))
        == Some(RuleDecision::Drop)
}

fn omit_particle(node: &mut PlanNode) {
    if let PlanNodeKind::Nominal(chain) = node.kind_mut()
        && let Some(word) = chain.words.last_mut()
    {
        word.realized_particles = Some(Vec::new());
    }
}

pub fn closes_clause(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Predicate(_) | PlanNodeKind::Punctuation { .. } => true,
        PlanNodeKind::Nominal(chain) => chain.tail != NominalTail::None,
        _ => false,
    }
}

fn omittable(nodes: &[PlanNode], index: usize) -> bool {
    candidate(nodes, index).is_some_and(|found| {
        match RULES.get().decide(found.particle, found.noun, found.next_word) {
            Some(decision) => decision == RuleDecision::Drop,
            None => OmissionSite::read(nodes, index, found)
                .score()
                .is_some_and(|score| score.positive),
        }
    })
}

pub struct OmissionCandidate<'a> {
    pub particle: OmittedParticle,
    pub noun: &'a str,
    pub next_word: &'a str,
}

pub fn candidate<'a>(
    nodes: &'a [PlanNode],
    index: usize,
) -> Option<OmissionCandidate<'a>> {
    let chain = nominal_chain(&nodes[index])?;
    let particle = OmittedParticle::of(&chain.particles)?;
    let word = chain.words.last()?;
    if chain.tail != NominalTail::None || word.realized_particles.is_some() {
        return None;
    }
    let noun = word.korean.rsplit(' ').next()?;
    let next = adjacent_next(nodes, index)?;
    let next_word = match particle {
        OmittedParticle::Genitive => {
            if hangul::contracted_pronoun(noun).is_some()
                || follows_genitive(nodes, index)
                || chain.model_kept_genitive
            {
                return None;
            }
            head_noun_key(next)
        }
        OmittedParticle::Dative | OmittedParticle::Object => governing_predicate_key(next),
        OmittedParticle::Subject | OmittedParticle::Topic | OmittedParticle::Additive => None,
    }?;
    Some(OmissionCandidate { particle, noun, next_word })
}

fn nominal_chain(node: &PlanNode) -> Option<&NominalChainMatch> {
    match node.kind() {
        PlanNodeKind::Nominal(chain) => Some(chain),
        _ => None,
    }
}

fn adjacent_next(nodes: &[PlanNode], index: usize) -> Option<&PlanNode> {
    let next = nodes.get(index + 1)?;
    match (&nodes[index].origin, &next.origin) {
        (PlanOrigin::Tokens(left), PlanOrigin::Tokens(right)) if left.end == right.start => {
            Some(next)
        }
        _ => None,
    }
}

fn follows_genitive(nodes: &[PlanNode], index: usize) -> bool {
    index
        .checked_sub(1)
        .and_then(|previous| nominal_chain(&nodes[previous]))
        .is_some_and(|chain| chain.particles.contains(&ParticleKind::Genitive))
}

fn head_noun_key(next: &PlanNode) -> Option<&str> {
    let chain = nominal_chain(next)?;
    if chain.particles.contains(&ParticleKind::Genitive) {
        return None;
    }
    chain.words.first()?.korean.split(' ').next()
}

fn governing_predicate_key(next: &PlanNode) -> Option<&str> {
    match next.kind() {
        PlanNodeKind::Predicate(chain) => chain.stem.text.split(' ').next(),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::Predicate(stem, _) => chain
                .words
                .first()
                .map_or_else(|| stem.text.split(' ').next(), |word| word.korean.split(' ').next()),
            _ => None,
        },
        _ => None,
    }
}
