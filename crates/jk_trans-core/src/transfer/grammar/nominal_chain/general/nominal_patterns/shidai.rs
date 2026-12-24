use super::*;
use crate::transfer::context::punct::{
    is_closing_quote_surface, is_comma_surface, is_opening_quote_surface,
};
use crate::transfer::grammar::predicate_chain::stem::predicative_host_stem;
use crate::transfer::grammar::{MoodSite, final_particle_mood, mood_token_before};
use crate::transfer::lexicon::shidai_is_as_soon_as;
use crate::transfer::table_eval::static_tables::{NOMINAL_STRUCTURE_REF, NominalStructureRowIn};

const PERSONAL_RULE: &str = "chain.shidai_personal";
const COORDINATION_RULE: &str = "chain.shidai_coordination";
const AS_SOON_AS_RULE: &str = "chain.shidai_as_soon_as";
const TOPIC_TAIL: [ParticleKind; 1] = [ParticleKind::Topic];
const CLAUSE_SCAN_LIMIT: usize = 48;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ShidaiShape {
    Bare,
    De,
    DeWa,
    Da,
    Desu,
}

impl ShidaiShape {
    pub(super) fn of_run(run: &[Token]) -> Option<Self> {
        let (shidai, function) = run.split_first()?;
        shidai.is_lemma(pos::NOUN, "次第").then(|| Self::of(function)).flatten()
    }

    fn of(function: &[Token]) -> Option<Self> {
        match function {
            [] => Some(Self::Bare),
            [de, wa] if de.is_de_copula_or_case() && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
                Some(Self::DeWa)
            }
            [de] if de.is_de_copula_or_case() => Some(Self::De),
            [da] if da.is_copula(CopulaForm::Plain) => Some(Self::Da),
            [desu] if desu.is_copula(CopulaForm::Polite) => Some(Self::Desu),
            _ => None,
        }
    }

    fn consumed_particles(self) -> &'static [ParticleKind] {
        match self {
            Self::DeWa => &TOPIC_TAIL,
            Self::Bare | Self::De | Self::Da | Self::Desu => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum ShidaiReading {
    AsSoonAs,
    AccordingTo,
    AccordingToTopic,
    Coordination,
    CopulaContinues,
    NominalNoun,
    PersonalDependence,
}

pub(super) fn observe(input: &NominalHeadInput<'_>, pattern: &NominalPattern<'_>) {
    if !pattern_trace::enabled() || !matches!(pattern.link, NominalLink::Joined) {
        return;
    }
    let head_at = HeadAt::new(input.tokens, pattern.host_head, pattern.host_end);
    let no_fact = |_: CparticleCond| false;
    let no_class = |_: &str| false;
    let lookup = NominalStructureRowIn {
        link: pattern.link.into(),
        run: TokensIn::of(&input.tokens[pattern.run.clone()]),
        host: FactsIn { lemma: None, head: Some(&head_at), fact: &no_fact, class: &no_class },
    };
    let ShapeLookup::Selected(Chosen { row, .. }) =
        table_eval::select(NOMINAL_STRUCTURE_REF, &lookup)
    else {
        return;
    };
    pattern_trace::record(|record| {
        record
            .phase(Phase::Interpret)
            .event("structure")
            .text("row", row.id())
            .interval("host", input.bunsetsu.content.start, pattern.host_end)
            .interval("head", pattern.run.start, pattern.run.start + 1)
            .interval("function", pattern.run.start + 1, pattern.run.end)
            .result(Outcome::Confirmed);
    });
}

pub(super) fn chain(
    input: &NominalHeadInput<'_>,
    read: &mut ContentRead,
    pattern: &NominalPattern<'_>,
    selected: &SelectedPattern,
    shape: ShidaiShape,
) -> Option<NominalChainMatch> {
    let reading = reading_of(input, pattern, shape);
    record_reading(pattern, reading);
    match reading {
        ShidaiReading::AccordingTo | ShidaiReading::AccordingToTopic => {
            let mut chain = joined_chain(read, selected.text)?;
            chain.particles.extend_from_slice(shape.consumed_particles());
            Some(chain)
        }
        ShidaiReading::PersonalDependence => {
            let ending = tail_mood(input.tokens, pattern.run.end, input.bunsetsu.function.end)?;
            personal_chain(read, selected.text, shape, ending)
        }
        ShidaiReading::AsSoonAs => as_soon_as_chain(input, read, selected.text),
        ShidaiReading::Coordination => coordination_chain(read),
        ShidaiReading::CopulaContinues | ShidaiReading::NominalNoun => None,
    }
}

pub(super) fn copula_head_end(
    tokens: &[Token],
    functional_at: usize,
    function_end: usize,
) -> usize {
    let head_at = functional_at + 1;
    let head = tokens.get(head_at).filter(|_| head_at < function_end);
    match head.and_then(|token| ShidaiShape::of(std::slice::from_ref(token))) {
        Some(ShidaiShape::Da | ShidaiShape::Desu) => head_at + 1,
        _ => function_end,
    }
}

fn tail_mood(tokens: &[Token], run_end: usize, function_end: usize) -> Option<FrameEnding> {
    let tail = &tokens[run_end..function_end];
    let site = MoodSite::Copula { bare: false, interrogative_head: false };
    let (ending, consumed) = final_particle_mood(mood_token_before(tokens, run_end), tail, site)?;
    (consumed == tail.len()).then_some(ending)
}

fn reading_of(
    input: &NominalHeadInput<'_>,
    pattern: &NominalPattern<'_>,
    shape: ShidaiShape,
) -> ShidaiReading {
    let tokens = input.tokens;
    match shape {
        ShidaiShape::Bare if completes_before_next_clause(input, pattern) => ShidaiReading::AsSoonAs,
        ShidaiShape::Bare => ShidaiReading::NominalNoun,
        ShidaiShape::De | ShidaiShape::DeWa if copula_continues(tokens, pattern) => {
            ShidaiReading::CopulaContinues
        }
        ShidaiShape::De if coordinates(tokens, pattern) => ShidaiReading::Coordination,
        ShidaiShape::De => ShidaiReading::AccordingTo,
        ShidaiShape::DeWa => ShidaiReading::AccordingToTopic,
        ShidaiShape::Da | ShidaiShape::Desu => ShidaiReading::PersonalDependence,
    }
}

fn completes_before_next_clause(input: &NominalHeadInput<'_>, pattern: &NominalPattern<'_>) -> bool {
    let genitive_before = input
        .bunsetsu
        .content
        .start
        .checked_sub(1)
        .and_then(|at| input.tokens.get(at))
        .is_some_and(|before| before.is_surface(pos::CASE_PARTICLE, "の"));
    !genitive_before && shidai_is_as_soon_as(input.tokens.get(pattern.run.end))
}

fn copula_continues(tokens: &[Token], pattern: &NominalPattern<'_>) -> bool {
    tokens.get(pattern.run.end).is_some_and(|next| {
        next.is_nai() || next.has_nai_or_exist_lemma() || next.is_polite_existence_stem()
    })
}

fn coordinates(tokens: &[Token], pattern: &NominalPattern<'_>) -> bool {
    let own_topic = tokens[..pattern.run.start]
        .iter()
        .rev()
        .take(CLAUSE_SCAN_LIMIT)
        .take_while(|token| !closes_clause(token) && !is_comma_surface(token.surface.as_ref()))
        .any(|token| {
            token.is_lemma(pos::BINDING_PARTICLE, "は") || token.is_surface(pos::CASE_PARTICLE, "が")
        });
    own_topic && !governed_by_predicate(&tokens[pattern.run.end..])
}

fn governed_by_predicate(after: &[Token]) -> bool {
    let clause_len = after.iter().take(CLAUSE_SCAN_LIMIT).take_while(|token| !closes_clause(token)).count();
    let clause = &after[..clause_len];
    (0..clause.len()).any(|at| is_clause_predicate(clause, at))
}

fn is_clause_predicate(clause: &[Token], at: usize) -> bool {
    let token = &clause[at];
    let copular_tail = at.checked_sub(1).is_some_and(|before| {
        clause[before].is_de_copula_or_case() || clause[before].is_lemma(pos::BINDING_PARTICLE, "は")
    }) && token.has_nai_or_exist_lemma();
    token.ends_predicate_clause() && !token.is_da_or_desu_aux() && !copular_tail
}

fn closes_clause(token: &Token) -> bool {
    token.is_sentence_break_mark()
        || is_opening_quote_surface(token.surface.as_ref())
        || is_closing_quote_surface(token.surface.as_ref())
}

fn personal_chain(
    read: &mut ContentRead,
    stem_text: &'static str,
    shape: ShidaiShape,
    ending: FrameEnding,
) -> Option<NominalChainMatch> {
    let inflection =
        Inflection::plain(ending, PERSONAL_RULE).with_polite(shape == ShidaiShape::Desu);
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: host_words(read)?,
        particles: vec![ParticleKind::Dative { personal: true }],
        tail: NominalTail::Predicate(Stem::new(stem_text, PredKind::Existence), inflection),
        rule_id: PERSONAL_RULE,
    })
}

fn as_soon_as_chain(
    input: &NominalHeadInput<'_>,
    read: &mut ContentRead,
    suffix: &'static str,
) -> Option<NominalChainMatch> {
    let host = &input.content_tokens[..input.content_tokens.len() - 1];
    let noun = join_nominal_words(host_slice(read)?)?;
    let stem = predicative_host_stem(input.dictionary, host, &noun)?;
    (stem.korean_kind() == PredKind::Action).then(|| NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain(
            format!("{}{suffix}", realize_adnominal(&stem, Tense::NonPast)),
            AS_SOON_AS_RULE,
        )],
        particles: Vec::new(),
        tail: NominalTail::None,
        rule_id: AS_SOON_AS_RULE,
    })
}

fn coordination_chain(read: &mut ContentRead) -> Option<NominalChainMatch> {
    read.terminal_single?;
    if read.words.iter().any(|word| word.unknown) {
        return None;
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: std::mem::take(&mut read.words),
        particles: Vec::new(),
        tail: NominalTail::Copula(Inflection::plain(ir::relation(Rel::And), COORDINATION_RULE)),
        rule_id: COORDINATION_RULE,
    })
}

fn record_reading(pattern: &NominalPattern<'_>, reading: ShidaiReading) {
    pattern_trace::record(|record| {
        let name: &'static str = reading.into();
        record
            .phase(Phase::Interpret)
            .event("shidai_reading")
            .text("reading", name)
            .interval("run", pattern.run.start, pattern.run.end)
            .result(Outcome::Selected);
    });
}
