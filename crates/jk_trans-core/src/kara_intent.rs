use std::sync::OnceLock;

use crate::data_table::DataTable;
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::KARA_INTENT_WEIGHTS;
use crate::token::{Token, ctype, pos};

const MODEL_NAME: &str = "kara_intent";
const OUTSIDE_LINE: &str = "<e>";
const NEAR_OFFSETS: [isize; 8] = [-5, -4, -3, -2, -1, 1, 2, 3];
const FOLLOWING_TOKENS: usize = 11;
const EARLIER_SENTENCE_TOKENS: usize = 12;
const TOKENS_PER_LENGTH_BUCKET: usize = 3;
const LONGEST_LENGTH_BUCKET: usize = 9;

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&KARA_INTENT_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

#[derive(Clone, Copy)]
pub struct KaraModel {
    model: &'static BinaryModel,
    veto: f64,
}

fn load_model() -> Result<KaraModel, String> {
    let model = binary_model(&WEIGHTS, MODEL_NAME)?;
    let veto = model.veto().ok_or_else(|| format!("{MODEL_NAME}: no @veto row"))?;
    Ok(KaraModel { model, veto })
}

pub static MODEL: DataTable<KaraModel> = DataTable::new(load_model);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KaraReading {
    Announces,
    Explains,
    Open,
}

#[derive(Clone, Copy, Debug)]
pub struct KaraScore {
    pub logit: f64,
    pub reading: KaraReading,
}

pub fn score(features: &[String]) -> KaraScore {
    let KaraModel { model, veto } = *MODEL.get();
    let scored = model.score(features.iter().map(String::as_str));
    let reading = if scored.positive {
        KaraReading::Announces
    } else if scored.logit < veto {
        KaraReading::Explains
    } else {
        KaraReading::Open
    };
    KaraScore { logit: scored.logit, reading }
}

pub fn is_site(line: &[Token], kara: usize) -> bool {
    let Some(previous) = kara.checked_sub(1).and_then(|at| line.get(at)) else {
        return false;
    };
    line.get(kara).is_some_and(is_kara_particle)
        && (previous.is(pos::VERB) || previous.is(pos::AUX_VERB))
        && (previous.conjugation_type.is(ctype::VERB_LIKE)
            || previous.conjugation_type.is(ctype::AUX_MASU))
        && previous.form.is_dictionary_form()
}

fn site_reading(line: &[Token], kara: usize) -> KaraReading {
    if is_site(line, kara) { score(&features(line, kara)).reading } else { KaraReading::Open }
}

#[derive(Default)]
pub struct KaraMemo {
    readings: OnceLock<Vec<OnceLock<KaraReading>>>,
}

#[derive(Clone, Copy)]
pub struct KaraCues<'a> {
    pub line: &'a [Token],
    pub memo: &'a KaraMemo,
}

impl KaraCues<'_> {
    pub fn reading(&self, particle: &Token, at: usize) -> KaraReading {
        if self.line.get(at).is_none_or(|token| token.surface != particle.surface) {
            return KaraReading::Open;
        }
        let readings =
            self.memo.readings.get_or_init(|| self.line.iter().map(|_| OnceLock::new()).collect());
        *readings[at].get_or_init(|| site_reading(self.line, at))
    }
}

fn is_kara_particle(token: &Token) -> bool {
    token.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(token.lemma.untagged_sym(), SemClass::ParticleKara)
}

fn is_content_head(token: &Token) -> bool {
    token.is(pos::NOUN) || (token.is(pos::VERB) && !token.is(pos::VERB_NON_INDEPENDENT))
}

fn word(token: &Token) -> &str {
    let key = token.lemma_base_untagged();
    if key.is_empty() { token.surface.as_str() } else { key }
}

fn word_at(line: &[Token], at: Option<usize>) -> &str {
    at.and_then(|at| line.get(at)).map_or(OUTSIDE_LINE, word)
}

fn tagged<'a>(tag: &'static str, tokens: &'a [Token]) -> impl Iterator<Item = String> + 'a {
    tokens.iter().map(move |token| format!("{tag}={}", word(token)))
}

pub fn features(line: &[Token], kara: usize) -> Vec<String> {
    let near = |offset: isize| word_at(line, kara.checked_add_signed(offset));
    let mut features: Vec<String> =
        NEAR_OFFSETS.iter().map(|&offset| format!("l{offset}={}", near(offset))).collect();
    features.push(format!("b={}_{}", near(-2), near(-1)));
    features.push(format!("t={}_{}_{}", near(-3), near(-2), near(-1)));
    features.push(format!("a={}_{}", near(1), near(2)));

    let head = line[..kara].iter().rposition(is_content_head).unwrap_or(0);
    let before_head = |back: usize| word_at(line, head.checked_sub(back));
    features.push(format!("v={}", before_head(0)));
    features.push(format!("pre={}", before_head(1)));
    features.push(format!("pre2={}_{}", before_head(2), before_head(1)));

    let last_surface = line.last().map_or(OUTSIDE_LINE, |token| token.surface.as_str());
    features.push(format!("last={last_surface}"));
    features.push(format!("end={}", word_at(line, line.len().checked_sub(2))));

    let sentence =
        line[..kara].iter().rposition(|token| token.is(pos::PERIOD)).map_or(0, |at| at + 1);
    let earlier = sentence.saturating_sub(EARLIER_SENTENCE_TOKENS);
    let following = line.len().min(kara + 1 + FOLLOWING_TOKENS);
    features.extend(tagged("in", &line[sentence..kara]));
    features.extend(tagged("af", &line[kara + 1..following]));
    features.extend(tagged("bf", &line[earlier..sentence]));

    let first_person = line[sentence..kara].iter().any(|token| {
        semantic_class::has_sym(token.lemma.untagged_sym(), SemClass::FirstPersonPronounLemma)
    });
    features.push(format!("first={first_person}"));
    let closes_line = line[kara + 1..]
        .iter()
        .all(|token| token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::FINAL_PARTICLE));
    features.push(format!("final={closes_line}"));
    let length = LONGEST_LENGTH_BUCKET.min((kara - sentence) / TOKENS_PER_LENGTH_BUCKET);
    features.push(format!("len={length}"));

    features.sort_unstable();
    features.dedup();
    features
}
