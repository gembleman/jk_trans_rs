use std::path::Path;

use crate::fast_hash::HashMap;
use crate::feature_dump::{
    Around, FeatureSink, KeySet, collect_ids, escaped, offset_column, original_char_spans,
    push_report_row,
};
use crate::noun_class::{class_tag, token_noun_classes};
use crate::rewrite::Rewrite;
use crate::token::{PosClass, Token, intern, pos};
use crate::transfer::normalize::NormalizedToken;
use jk_trans_text::feature_index::{FeatureId, FeatureIndex};

const WINDOW_OFFSETS: [isize; 6] = [-3, -2, -1, 1, 2, 3];
const MAX_FOLLOWING: usize = 8;
const FIRST_TWO: usize = 2;
const FIRST_FOUR: usize = 4;
const SEQUENCE_SEPARATOR: char = '+';
const BYTE_ORDER_MARK: char = '\u{feff}';

const WINDOW_LEMMA_KEY: &str = "w";
const WINDOW_POS_KEY: &str = "p";
const BEFORE_SENTENCE: &str = "<S>";
const AFTER_SENTENCE: &str = "</S>";
const NEAREST_NOUN_KEY: &str = "arg";
const NEAREST_NOUN_LEMMA_KEY: &str = "argn";
const NEAREST_PARTICLE_KEY: &str = "argp";
const NEAREST_CLASS_KEY: &str = "argc";
const NEAREST_CLASS_PARTICLE_KEY: &str = "argcp";
const NO_NOUN: &str = "NONE";
const NO_PARTICLE: &str = "-";
const UNKNOWN_CLASS: &str = "?";
const NOUN_BY_PARTICLE_KEY: &str = "n_";
const CLASS_BY_PARTICLE_KEY: &str = "c_";
const FOLLOWING_KEY: &str = "after";
const FIRST_FOLLOWING_KEY: &str = "after1";
const FIRST_TWO_FOLLOWING_KEY: &str = "after2";
const ALL_FOLLOWING_KEY: &str = "afterall";
const NEXT_BOUNDARY_KEY: &str = "punct_next";
const SENTENCE_END: &str = "END";
const NO_BOUNDARY: &str = "none";
const FINAL_CONTENT_KEY: &str = "final";
const LAST_BOUNDARY_KEY: &str = "lastpunct";

const REPORT_TAG: &str = "#vsense";
const NO_PREDICTION: &str = "-";
const EMPTY_TARGETS_REASON: &str = "the target lemma list is empty";
const SECOND_POS_REASON: &str = "one lemma has two parts of speech";
const LEMMA_POS_SEPARATOR: char = '\t';
const DEFAULT_TARGET_POS: &str = "動詞";
const PROBE_SUBTYPE: &str = "-一般";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TargetPos {
    class: PosClass,
    probe: &'static str,
}

impl TargetPos {
    pub fn parse(name: &str) -> Result<Self, String> {
        let class = PosClass::of_prefix(name).ok_or_else(|| format!("unknown part of speech {name}"))?;
        let probe = intern(&format!("{name}{PROBE_SUBTYPE}")).map_err(|error| error.to_string())?;
        Ok(Self { class, probe })
    }

    pub fn of_verb() -> Self {
        Self::parse(DEFAULT_TARGET_POS).expect("the default target part of speech is in the part-of-speech table")
    }

    pub fn accepts(self, token: &Token) -> bool {
        token.is(self.class)
    }

    pub fn probe(self) -> &'static str {
        self.probe
    }
}

pub struct TargetLemmas {
    by_lemma: HashMap<Box<str>, TargetPos>,
    any_pos: PosClass,
}

impl TargetLemmas {
    fn parse_line(line: &str) -> Result<(&str, TargetPos), String> {
        match line.split_once(LEMMA_POS_SEPARATOR) {
            Some((lemma, name)) => Ok((lemma.trim(), TargetPos::parse(name.trim())?)),
            None => Ok((line, TargetPos::of_verb())),
        }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let lines = text.trim_start_matches(BYTE_ORDER_MARK).lines().map(str::trim);
        let entries = lines.filter(|line| !line.is_empty()).map(Self::parse_line);
        let entries = entries.collect::<Result<Vec<_>, _>>()?;
        let targets = Self::of_entries(entries.iter().copied());
        let conflict = entries.iter().find(|&&(lemma, pos)| targets.by_lemma[lemma] != pos);
        if let Some(&(lemma, _)) = conflict {
            return Err(format!("{lemma}: {SECOND_POS_REASON}"));
        }
        if targets.by_lemma.is_empty() { Err(EMPTY_TARGETS_REASON.to_owned()) } else { Ok(targets) }
    }

    pub fn of_entries(entries: impl IntoIterator<Item = (impl AsRef<str>, TargetPos)>) -> Self {
        let by_lemma: HashMap<Box<str>, TargetPos> =
            entries.into_iter().map(|(lemma, pos)| (Box::from(lemma.as_ref()), pos)).collect();
        let any_pos = by_lemma.values().fold(PosClass::empty(), |any, pos| any | pos.class);
        Self { by_lemma, any_pos }
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
        Self::parse(&text).map_err(|reason| format!("{}: {reason}", path.display()))
    }

    pub fn holds(&self, token: &Token) -> bool {
        token.is(self.any_pos)
            && self.by_lemma.get(token.lemma.as_str()).is_some_and(|pos| pos.accepts(token))
    }
}

#[derive(Clone, Copy, Default)]
struct Span {
    start: usize,
    end: usize,
}

fn is_clause_boundary(token: &Token) -> bool {
    token.is(pos::SUPPLEMENTARY_SYMBOL) || token.is(pos::WHITESPACE)
}

fn clause_spans(boundary: &[bool]) -> Vec<Span> {
    let mut spans = vec![Span::default(); boundary.len()];
    let mut start = 0;
    for end in 0..=boundary.len() {
        if end == boundary.len() || boundary[end] {
            spans[start..end].fill(Span { start, end });
            start = end + 1;
        }
    }
    spans
}

pub(crate) fn noun_class_labels(token: &Token) -> Vec<&'static str> {
    let classes = token_noun_classes(token);
    if classes.is_empty() {
        vec![UNKNOWN_CLASS]
    } else {
        classes.iter().map(|&class| class_tag(class)).collect()
    }
}

pub(crate) struct Sentence<'a> {
    tokens: &'a [&'a Token],
    boundary: Vec<bool>,
    clauses: Vec<Span>,
    last_content: Option<usize>,
}

impl<'a> Sentence<'a> {
    pub(crate) fn new(tokens: &'a [&'a Token]) -> Self {
        let boundary: Vec<bool> = tokens.iter().map(|token| is_clause_boundary(token)).collect();
        let clauses = clause_spans(&boundary);
        let last_content = boundary.iter().rposition(|&is_boundary| !is_boundary);
        Self { tokens, boundary, clauses, last_content }
    }

    fn feature_keys(&self, verb: usize) -> Vec<String> {
        let mut keys = KeySet::default();
        self.insert_features(&mut keys, verb);
        keys.into_keys()
    }

    pub(crate) fn feature_ids(&self, verb: usize, index: &FeatureIndex) -> Vec<FeatureId> {
        collect_ids(index, |ids| self.insert_features(ids, verb))
    }

    pub(crate) fn insert_features(&self, keys: &mut impl FeatureSink, verb: usize) {
        self.insert_window(keys, verb);
        self.insert_arguments(keys, verb);
        self.insert_following(keys, verb);
        self.insert_sentence_end(keys);
    }

    fn insert_window(&self, keys: &mut impl FeatureSink, verb: usize) {
        let around = Around::new(self.tokens, verb);
        for offset in WINDOW_OFFSETS {
            if around.at(offset).is_none() {
                let edge = if offset < 0 { BEFORE_SENTENCE } else { AFTER_SENTENCE };
                keys.insert_offset(WINDOW_LEMMA_KEY, offset, false, &[edge]);
                continue;
            }
            let pos = around.pos_first_level(offset);
            keys.insert_offset(WINDOW_LEMMA_KEY, offset, false, &[around.lemma(offset), pos]);
            keys.insert_offset(WINDOW_POS_KEY, offset, false, &[pos]);
        }
    }

    fn particle_after(&self, noun: usize, verb: usize) -> Option<&'a str> {
        let next = noun + 1;
        let token: &'a Token = self.tokens.get(next).copied().filter(|_| next < verb)?;
        token.is(pos::PARTICLE).then(|| token.lemma.as_str())
    }

    fn insert_arguments(&self, keys: &mut impl FeatureSink, verb: usize) {
        let mut nearest: Option<(usize, Option<&str>)> = None;
        let mut by_particle: Vec<(&str, usize)> = Vec::new();
        let nouns = (self.clauses[verb].start..verb).rev().filter(|&at| self.tokens[at].is_noun_or_pronoun());
        for noun in nouns {
            let particle = self.particle_after(noun, verb);
            nearest.get_or_insert((noun, particle));
            if let Some(particle) = particle
                && by_particle.iter().all(|&(held, _)| held != particle)
            {
                by_particle.push((particle, noun));
            }
        }
        let Some((noun, particle)) = nearest else {
            keys.insert(NEAREST_NOUN_KEY, &[NO_NOUN]);
            return;
        };
        let lemma = self.tokens[noun].lemma.as_str();
        let particle = particle.unwrap_or(NO_PARTICLE);
        keys.insert(NEAREST_NOUN_KEY, &[lemma, particle]);
        keys.insert(NEAREST_NOUN_LEMMA_KEY, &[lemma]);
        keys.insert(NEAREST_PARTICLE_KEY, &[particle]);
        for class in noun_class_labels(self.tokens[noun]) {
            keys.insert(NEAREST_CLASS_KEY, &[class]);
            keys.insert(NEAREST_CLASS_PARTICLE_KEY, &[class, particle]);
        }
        for (particle, noun) in by_particle {
            let token = self.tokens[noun];
            keys.insert_particle(NOUN_BY_PARTICLE_KEY, particle, &[token.lemma.as_str()]);
            for class in noun_class_labels(token) {
                keys.insert_particle(CLASS_BY_PARTICLE_KEY, particle, &[class]);
            }
        }
    }

    fn insert_following(&self, keys: &mut impl FeatureSink, verb: usize) {
        let stop = self.clauses[verb].end.min(verb + 1 + MAX_FOLLOWING);
        let following = &self.tokens[verb + 1..stop];
        let lemmas: Vec<&str> = following.iter().map(|token| token.lemma.as_str()).collect();
        for lemma in &lemmas {
            keys.insert(FOLLOWING_KEY, &[lemma]);
        }
        if let Some(first) = lemmas.first() {
            keys.insert(FIRST_FOLLOWING_KEY, &[first]);
        }
        if lemmas.len() >= FIRST_TWO {
            keys.insert_joined(FIRST_TWO_FOLLOWING_KEY, SEQUENCE_SEPARATOR, &lemmas[..FIRST_TWO]);
        }
        keys.insert_joined(ALL_FOLLOWING_KEY, SEQUENCE_SEPARATOR, &lemmas[..lemmas.len().min(FIRST_FOUR)]);
        let next_boundary = match self.tokens.get(stop) {
            None => SENTENCE_END,
            Some(token) if self.boundary[stop] => token.lemma.as_str(),
            Some(_) => NO_BOUNDARY,
        };
        keys.insert(NEXT_BOUNDARY_KEY, &[next_boundary]);
    }

    fn insert_sentence_end(&self, keys: &mut impl FeatureSink) {
        if let Some(last) = self.last_content {
            let end = Around::new(self.tokens, last);
            keys.insert(FINAL_CONTENT_KEY, &[end.lemma(0), end.pos_first_level(0)]);
        }
        let last_boundary = match self.tokens.last() {
            Some(token) if self.boundary.last() == Some(&true) => token.lemma.as_str(),
            _ => NO_BOUNDARY,
        };
        keys.insert(LAST_BOUNDARY_KEY, &[last_boundary]);
    }
}

pub struct VerbSite {
    pub index: usize,
    pub keys: Vec<String>,
}

pub fn target_sites(tokens: &[&Token], targets: &TargetLemmas) -> Vec<VerbSite> {
    let found: Vec<usize> = (0..tokens.len()).filter(|&index| targets.holds(tokens[index])).collect();
    if found.is_empty() {
        return Vec::new();
    }
    let sentence = Sentence::new(tokens);
    found.into_iter().map(|index| VerbSite { index, keys: sentence.feature_keys(index) }).collect()
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
    targets: &TargetLemmas,
) -> String {
    let tokens: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let sites = target_sites(&tokens, targets);
    if sites.is_empty() {
        return String::new();
    }
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for VerbSite { index, keys } in sites {
        let token = tokens[index];
        let surface: &str = token.surface.as_ref();
        let span = spans[index];
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            index,
            [
                offset_column(span.start),
                offset_column(span.end),
                escaped(surface),
                escaped(token.lemma.as_str()),
                NO_PREDICTION.to_owned(),
                NO_PREDICTION.to_owned(),
                keys.join(" "),
            ],
        );
    }
    report
}
