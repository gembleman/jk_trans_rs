use crate::data_table::DataTable;
use crate::linear_model::{BinaryModel, LinearModels};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::TAME_INTENT_WEIGHTS;
use crate::teiru_aspect::lexical_key;
use crate::token::{Token, pos};
use crate::transfer::bunsetsu::Bunsetsu;
use crate::transfer::context::facts::FactEnv;
pub use jk_trans_rules_ir::generate_schema::TameReading;

const MODEL_NAME: &str = "tame_intent";
const ABSENT: &str = "<e>";
const DOING_LEMMAS: [&str; 2] = ["為る", "出来る"];
const LINE_LENGTH_BOUNDS: [usize; 4] = [20, 40, 70, 120];

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TAME_INTENT_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<Option<&'static BinaryModel>, String> {
    WEIGHTS.check()?;
    let weights = WEIGHTS.get();
    if weights.names().next().is_none() {
        return Ok(None);
    }
    weights.binary(MODEL_NAME).map(Some)
}

pub static MODEL: DataTable<Option<&'static BinaryModel>> = DataTable::new(load_model);

pub fn score(model: &BinaryModel, features: &[String]) -> TameReading {
    if model.score(features.iter().map(String::as_str)).positive {
        TameReading::Cause
    } else {
        TameReading::Purpose
    }
}

pub fn site_token(env: &FactEnv<'_>, segment: usize, host: &Token) -> Option<usize> {
    env.segments.get(segment..)?.iter().take(2).find_map(|segment| {
        (segment.span.start..segment.span.end).find(|&at| {
            env.tokens[at].is_tame_noun()
                && at.checked_sub(1).is_some_and(|before| env.tokens[before].surface == host.surface)
        })
    })
}

fn word(token: &Token) -> &str {
    let key = lexical_key(token);
    if key.is_empty() { token.surface.as_str() } else { key }
}

fn named_word<'a>(tokens: &'a [Token], at: usize) -> &'a str {
    let token = &tokens[at];
    let noun = at
        .checked_sub(1)
        .map(|before| &tokens[before])
        .filter(|before| before.is(pos::NOUN))
        .filter(|_| DOING_LEMMAS.contains(&token.lemma_untagged()));
    word(noun.unwrap_or(token))
}

struct Verb<'a> {
    at: usize,
    word: &'a str,
    passive: bool,
    causative: bool,
}

fn verb_before<'a>(tokens: &'a [Token], tame: usize, features: &mut Vec<String>) -> Verb<'a> {
    let mut at = tame.saturating_sub(1);
    let mut passive = false;
    let mut causative = false;
    loop {
        let token = &tokens[at];
        let te_linked =
            token.is(pos::VERB_NON_INDEPENDENT) && at >= 2 && tokens[at - 1].is_te_de();
        let step = if token.is(pos::AUX_VERB) && at >= 1 {
            1
        } else if te_linked {
            2
        } else {
            break;
        };
        if token.is_passive_aux() {
            passive = true;
        } else if token.is_causative_aux() {
            causative = true;
        } else {
            features.push(format!("aux={}", word(token)));
        }
        at -= step;
    }
    Verb { at, word: named_word(tokens, at), passive, causative }
}

fn is_bracket_mark(token: &Token) -> bool {
    token.is_opening_bracket_mark()
        || matches!(token.surface.as_ref(), "」" | "』" | ")")
}

fn joined_function(tokens: &[Token], segment: &Bunsetsu) -> String {
    let words = segment.function(tokens).iter();
    words
        .filter(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
        .map(|token| token.surface.as_str())
        .collect()
}

fn dependents_of(
    env: &FactEnv<'_>,
    head: usize,
    skipped: [usize; 2],
    side: char,
    features: &mut Vec<String>,
) {
    for index in env.kakari.dependents(head).filter(|index| !skipped.contains(index)) {
        let segment = &env.segments[index];
        let function = segment.function(env.tokens).iter();
        match function.rev().find(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL)) {
            Some(particle) if particle.is(pos::PARTICLE) => {
                features.push(format!("{side}p={}", particle.surface.as_str()));
            }
            _ => {
                let ending = joined_function(env.tokens, segment);
                features.push(format!("{side}d={:?}:{ending}", segment.kind));
            }
        }
    }
}

fn governor_of(env: &FactEnv<'_>, tame: usize, tame_segment: usize) -> Option<usize> {
    let governor = env.kakari.head(tame_segment)?;
    let start = env.segments.get(governor)?.span.start;
    let between = env.tokens.get(tame + 1..start).unwrap_or_default();
    let crosses = between.iter().any(|token| token.is(pos::PERIOD) || is_bracket_mark(token));
    (!crosses).then_some(governor)
}

fn governor_features(env: &FactEnv<'_>, governor: usize, verb: &str, features: &mut Vec<String>) {
    let segment = &env.segments[governor];
    let content = &segment.content;
    let lemma = if content.is_empty() {
        ABSENT
    } else {
        named_word(env.tokens, content.end - 1)
    };
    features.push(format!("g={lemma}"));
    features.push(format!("gk={:?}", segment.kind));
    features.push(format!("ge={}", joined_function(env.tokens, segment)));
    features.push(format!("vxk={verb}|{:?}", segment.kind));
}

fn speech_features(tokens: &[Token], tame: usize, features: &mut Vec<String>) {
    let start = tokens[..tame].iter().rposition(|token| token.is(pos::PERIOD)).map_or(0, |at| at + 1);
    let end = tokens[tame..]
        .iter()
        .position(|token| token.is(pos::PERIOD))
        .map_or(tokens.len(), |at| tame + at);
    let sentence = &tokens[start..end];
    let finals = sentence
        .iter()
        .rev()
        .skip_while(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
        .take_while(|token| token.is(pos::FINAL_PARTICLE));
    features.extend(finals.map(|token| format!("fin={}", token.surface.as_str())));
    let polite = sentence.iter().any(|token| token.is_masu() || token.has_desu_lemma());
    features.push(format!("polite={polite}"));
    let first = sentence.iter().any(|token| {
        semantic_class::has_sym(token.lemma.untagged_sym(), SemClass::FirstPersonPronounLemma)
    });
    let second = sentence.iter().any(|token| {
        semantic_class::has_sym(token.surface.sym(), SemClass::SecondPersonPronounSurface)
    });
    features.push(format!("p1={first}"));
    features.push(format!("p2={second}"));
    features.push(format!("quote={}", tokens.iter().any(is_bracket_mark)));
    let length: usize = tokens.iter().map(|token| token.surface.chars().count()).sum();
    let class = LINE_LENGTH_BOUNDS.iter().filter(|&&bound| length >= bound).count();
    features.push(format!("len={class}"));
}

pub fn features(env: &FactEnv<'_>, tame: usize) -> Vec<String> {
    let tokens = env.tokens;
    let segment_of = |at: usize| {
        env.segments.iter().position(|segment| (segment.span.start..segment.span.end).contains(&at))
    };
    let mut features = Vec::new();
    let verb = verb_before(tokens, tame, &mut features);
    features.push(format!("v={}", verb.word));
    features.push(format!("passive={}", verb.passive));
    features.push(format!("caus={}", verb.causative));
    features.push(format!("vcaus={}|{}", verb.word, verb.causative));
    let after = tokens.get(tame + 1);
    features.push(format!("comma={}", after.is_some_and(|token| token.is(pos::COMMA))));
    features.push(format!("after={}", after.map_or(ABSENT, word)));
    if let (Some(tame_segment), Some(verb_segment)) = (segment_of(tame), segment_of(verb.at)) {
        let skipped = [tame_segment, verb_segment];
        let own = features.len();
        dependents_of(env, verb_segment, skipped, 'v', &mut features);
        let paired: Vec<String> = features[own..]
            .iter()
            .filter_map(|feature| feature.strip_prefix("vp="))
            .map(|particle| format!("vxp={}|{particle}", verb.word))
            .collect();
        features.extend(paired);
        match governor_of(env, tame, tame_segment) {
            Some(governor) => {
                governor_features(env, governor, verb.word, &mut features);
                dependents_of(env, governor, skipped, 'g', &mut features);
            }
            None => features.push(format!("g={ABSENT}")),
        }
    }
    speech_features(tokens, tame, &mut features);
    features.sort_unstable();
    features.dedup();
    features
}
