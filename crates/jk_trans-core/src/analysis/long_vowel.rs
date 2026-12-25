use jk_trans_text::letters;
use crate::semantic_class::{self, SemClass};
use crate::token::pos;
use std::borrow::Cow;

use crate::dictionary::Dictionary;
use crate::ja_form::JaForm;
use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::nfkc::analysis_key_view;
use crate::rewrite::{RewriteLog, Splice};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::elongation::MAX_REJOINED_SITES;
use super::line_analyzer::{LineAnalyzer, Trial};
use super::{hiragana_vowel, honorific_suffix_len, youon_constraints};

const CONTRACTION_VOWEL_ROWS: [&str; 3] = [
    "せてでへべぺめ",
    "さただはばぱま",
    "そとどほぼぽも",
];
const ADJECTIVE_END: &str = "い";
const MIN_SPELLED_ADJECTIVE_CHARS: usize = 3;

struct VowelRestoration {
    start: usize,
    replacement: String,
    adjective: bool,
}

impl VowelRestoration {
    fn lengthened(position: usize, replacement: &str) -> Self {
        Self { start: position, replacement: replacement.to_owned(), adjective: false }
    }
}

fn contracted_adjective_endings(previous: char) -> impl Iterator<Item = String> {
    let column = CONTRACTION_VOWEL_ROWS[0].chars().position(|character| character == previous);
    [1, 2]
        .into_iter()
        .filter_map(move |row| CONTRACTION_VOWEL_ROWS[row].chars().nth(column?))
        .map(|consonant| format!("{consonant}{ADJECTIVE_END}"))
}

#[derive(Clone, Copy)]
struct LongVowelSite {
    position: usize,
    cursor: usize,
    previous: char,
    previous_start: usize,
    next_end: usize,
    word_continues: bool,
    run_is_closed: bool,
}

fn is_plain_hiragana(character: char) -> bool {
    matches!(character, 'ぁ'..='ゖ')
}

fn long_vowel_site(text: &str, position: usize, cursor: usize) -> Option<LongVowelSite> {
    let previous = text[..position].chars().next_back()?;
    let next = text[cursor..].chars().next();
    let run_is_closed = next.is_none_or(|character| !letters::is_alphanumeric(character) && character != 'ー');
    let word_continues = next.is_some_and(is_plain_hiragana);
    let after_name_suffix = honorific_suffix_len(&text[cursor..]).is_some();
    let negative_nai_tail = previous == 'ね'
        && semantic_class::starts_with_class(&text[cursor..], SemClass::ConjectureTailPrefix);
    if !is_plain_hiragana(previous)
        || !(word_continues || run_is_closed)
        || matches!(previous, 'ん' | 'っ')
        || matches!(next, Some('ん' | 'っ'))
        || after_name_suffix
        || negative_nai_tail
    {
        return None;
    }
    Some(LongVowelSite {
        position,
        cursor,
        previous,
        previous_start: position - previous.len_utf8(),
        next_end: cursor + next.filter(|_| word_continues).map_or(0, char::len_utf8),
        word_continues,
        run_is_closed,
    })
}

fn site_blocked_by_analysis(original: &NormalizedDocument, site: &LongVowelSite) -> bool {
    let LongVowelSite { cursor, previous_start, next_end, run_is_closed, .. } = *site;
    if original.tokens.iter().any(|normalized| {
        let range = &normalized.source_range;
        let token = &normalized.token;
        let absorbed_by_tail = run_is_closed && (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB));
        range.start <= previous_start && next_end <= range.end && !absorbed_by_tail
    }) {
        return true;
    }
    let previous_is_function_word = original.tokens.iter().any(|normalized| {
        let range = &normalized.source_range;
        let token = &normalized.token;
        range.start <= previous_start
            && previous_start < range.end
            && (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVE))
    });
    if run_is_closed && !previous_is_function_word {
        return true;
    }
    original.tokens.iter().any(|normalized| {
        let range = &normalized.source_range;
        range.start <= previous_start && cursor <= range.end && normalized.token.is(pos::INTERJECTION)
    })
}

fn site_replacements(text: &str, site: &LongVowelSite) -> Vec<VowelRestoration> {
    let LongVowelSite { position, previous, previous_start, word_continues, .. } = *site;
    let mut replacements = Vec::new();
    match hiragana_vowel(previous) {
        Some('お') if word_continues => replacements.push(VowelRestoration::lengthened(position, "う")),
        Some('え') => replacements.push(VowelRestoration::lengthened(position, "い")),
        _ => {}
    }
    let geminated_te = previous == 'て' && text[..previous_start].ends_with('っ');
    if !geminated_te {
        replacements.extend(contracted_adjective_endings(previous).map(|ending| VowelRestoration {
            start: previous_start,
            replacement: ending,
            adjective: true,
        }));
    }
    if word_continues {
        replacements.push(VowelRestoration::lengthened(position, ""));
    }
    replacements
}

fn spelled_vowel(text: &str, position: usize, cursor: usize) -> Option<&'static str> {
    let previous = text[..position].chars().next_back()?;
    let next = text[cursor..].chars().next()?;
    if !is_plain_hiragana(previous) || !is_plain_hiragana(next) {
        return None;
    }
    match hiragana_vowel(previous) {
        Some('え') => Some("え"),
        Some('い') => Some("い"),
        _ => None,
    }
}

fn read_without_spelling(original: &NormalizedDocument, position: usize, cursor: usize) -> bool {
    original.tokens.iter().any(|normalized| {
        let range = &normalized.source_range;
        let token = &normalized.token;
        let adjective = token.is(pos::ADJECTIVE) && range.start < position && cursor <= range.end;
        let drawn_command = token.is(pos::VERB)
            && token.form.is(JaForm::Imperative)
            && range.end == position;
        adjective || drawn_command
    })
}

fn adjective_before_function_word(
    document: &NormalizedDocument,
    candidate: &str,
    position: usize,
    end: usize,
) -> bool {
    document.tokens.windows(2).any(|pair| {
        let [word, next] = pair else { return false };
        let range = word.source_range.clone();
        range.start < position
            && range.end == end
            && word.token.is(pos::ADJECTIVE)
            && candidate[range.clone()].chars().count() >= MIN_SPELLED_ADJECTIVE_CHARS
            && !candidate[range].starts_with('っ')
            && (next.token.is(pos::PARTICLE) || next.token.is(pos::AUX_VERB))
    })
}

fn original_analysis<'a>(
    analyzer: &MecabAnalyzer,
    text: &str,
    cached: &'a mut Option<CostedDocument>,
) -> Result<&'a NormalizedDocument, MecabError> {
    if cached.is_none() {
        *cached = Some(analyzer.analyze_costed_with_constraints(text, &youon_constraints(text))?);
    }
    Ok(&cached.as_ref().expect("cached analysis exists").document)
}

fn word_adopted(
    document: &NormalizedDocument,
    candidate: &str,
    candidate_end: usize,
    site: &LongVowelSite,
    adjective: bool,
) -> bool {
    let LongVowelSite { previous_start, run_is_closed, .. } = *site;
    let covering = |normalized: &NormalizedToken| {
        normalized.source_range.start <= previous_start && candidate_end <= normalized.source_range.end
    };
    document.tokens.iter().any(|normalized| {
        let token = &normalized.token;
        let range = &normalized.source_range;
        covering(normalized)
            && candidate[range.clone()].chars().count() >= 3
            && !token.kana.is_empty()
            && if adjective {
                token.is(pos::ADJECTIVE)
            } else if run_is_closed {
                crate::transfer::lexicon::is_suru_capable_noun(token)
            } else {
                token.is(pos::NOUN_COMMON)
                    || token.is(pos::VERB)
                    || token.is(pos::INTERJECTION)
                    || token.is(pos::ADVERB)
            }
    })
}

fn phrase_adopted(
    dictionary: &Dictionary,
    document: &NormalizedDocument,
    candidate: &str,
    candidate_end: usize,
    previous_start: usize,
) -> bool {
    let tokens = &document.tokens;
    let keys = analysis_key_view(candidate);
    let first = tokens
        .iter()
        .position(|normalized| previous_start < normalized.source_range.end);
    let last = tokens
        .iter()
        .rposition(|normalized| normalized.source_range.start < candidate_end);
    first.zip(last).is_some_and(|(first, last)| {
        (first.saturating_sub(2)..=first).any(|from| {
            (last..tokens.len().min(last + 2)).any(|to| {
                let range = tokens[from].source_range.start..tokens[to].source_range.end;
                to > from && dictionary.phrase(&keys[range]).is_some()
            })
        })
    })
}

const MAX_NAME_REST: usize = 4;
const MIN_NAME_CHARS: usize = 3;

fn drawn_name_end(text: &str, position: usize, cursor: usize) -> Option<usize> {
    let starts_kana = text[..position].chars().next_back().is_some_and(is_plain_hiragana);
    if !starts_kana {
        return None;
    }
    let rest = &text[cursor..];
    let ends = std::iter::once(0).chain(
        rest.char_indices()
            .take(MAX_NAME_REST)
            .take_while(|&(_, character)| is_plain_hiragana(character))
            .map(|(at, character)| at + character.len_utf8()),
    );
    ends.map(|end| cursor + end).find(|&end| honorific_suffix_len(&text[end..]).is_some())
}

fn restored_name(
    analyzer: &MecabAnalyzer,
    text: &str,
    position: usize,
    cursor: usize,
    name_end: usize,
) -> Result<Option<(&'static str, Trial)>, MecabError> {
    let previous = text[..position].chars().next_back();
    let vowel = match previous.and_then(hiragana_vowel) {
        Some('お' | 'う') => "う",
        Some('え') => "い",
        _ => return Ok(None),
    };
    let base_start = position - previous.map_or(0, char::len_utf8);
    let splice = Splice { start: position, end: cursor, with: vowel };
    let trial = LineAnalyzer::new(analyzer).candidate(text, &[splice])?;
    let candidate_end = name_end - cursor + position + vowel.len();
    let named = trial.costed.document.tokens.iter().any(|found| {
        let range = &found.source_range;
        found.token.is(pos::NOUN_PROPER_PERSON)
            && range.start <= base_start
            && range.end == candidate_end
            && trial.text[range.clone()].chars().count() >= MIN_NAME_CHARS
    });
    Ok(named.then_some((vowel, trial)))
}

pub fn restore_long_vowel_words<'a>(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let mut text = text;
    let mut cursor = 0usize;
    let mut cached = known;
    let mut names_tried = 0;
    while let Some(offset) = text[cursor..].find('ー') {
        let position = cursor + offset;
        cursor = position + 'ー'.len_utf8();
        let name_end = drawn_name_end(&text, position, cursor)
            .filter(|_| names_tried < MAX_REJOINED_SITES);
        names_tried += usize::from(name_end.is_some());
        if let Some(name_end) = name_end
            && let Some((vowel, Trial { text: candidate, costed })) =
                restored_name(analyzer, &text, position, cursor, name_end)?
        {
            log.record("long-vowel", position, cursor, vowel.len());
            cursor = position + vowel.len();
            text = Cow::Owned(candidate);
            cached = Some(costed);
            continue;
        }
        if let Some(vowel) = spelled_vowel(&text, position, cursor)
            && !read_without_spelling(
                original_analysis(analyzer, &text, &mut cached)?,
                position,
                cursor,
            )
        {
            let splice = Splice { start: position, end: cursor, with: vowel };
            let Trial { text: candidate, costed } =
                LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
            let end = position + vowel.len();
            if adjective_before_function_word(&costed.document, &candidate, position, end) {
                log.record("long-vowel", position, cursor, vowel.len());
                cursor = end;
                text = Cow::Owned(candidate);
                cached = Some(costed);
                continue;
            }
        }
        let Some(site) = long_vowel_site(&text, position, cursor) else {
            continue;
        };
        let original = original_analysis(analyzer, &text, &mut cached)?;
        if site_blocked_by_analysis(original, &site) {
            continue;
        }
        for VowelRestoration { start, replacement, adjective } in site_replacements(&text, &site) {
            let candidate_end = start + replacement.len() + (site.next_end - cursor);
            let splice = Splice { start, end: cursor, with: &replacement };
            let Trial { text: candidate, costed } =
                LineAnalyzer::new(analyzer).candidate(&text, &[splice])?;
            let document = &costed.document;
            let adopted = word_adopted(document, &candidate, candidate_end, &site, adjective)
                || phrase_adopted(dictionary, document, &candidate, candidate_end, site.previous_start);
            if adopted {
                log.record("long-vowel", start, cursor, replacement.len());
                cursor = start + replacement.len();
                text = Cow::Owned(candidate);
                cached = Some(costed);
                break;
            }
        }
    }
    Ok((text, cached))
}

fn token_ends_before(document: &NormalizedDocument, limit: usize) -> Vec<usize> {
    document
        .tokens
        .iter()
        .map(|normalized| normalized.source_range.end)
        .filter(|&end| end < limit)
        .collect()
}

fn gaps_after_long_mark(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices('ー')
        .map(|(start, mark)| start + mark.len())
        .filter(|&end| text[end..].starts_with(char::is_whitespace) && !text[end..].trim().is_empty())
        .take(LONG_VOWEL_MAX_RUNS)
}

pub fn long_vowel_tail_boundaries(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    if !text.contains('ー') {
        return Ok((Vec::new(), known));
    }
    let costed = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let document = &costed.document;
    let keys = std::cell::OnceCell::new();
    let mut constraints = Vec::new();
    for (index, normalized) in document.tokens.iter().enumerate() {
        let range = &normalized.source_range;
        let surface = normalized.token.surface.as_ref();
        let particle = surface.trim_end_matches('ー');
        let before_word = text[range.end..].chars().next().is_some_and(letters::is_alphanumeric);
        let honorific_prefix_ne = particle == "ね" && text[..range.start].ends_with(['お', 'ご']);
        let is_dictionary_phrase = || {
            let keys = keys.get_or_init(|| analysis_key_view(text));
            (index.saturating_sub(2)..=index).any(|from| {
                let phrase_start = document.tokens[from].source_range.start;
                dictionary.phrase(&keys[phrase_start..range.end]).is_some()
            })
        };
        if constraints.len() >= LONG_VOWEL_MAX_RUNS
            || before_word
            || honorific_prefix_ne
            || particle == "か"
            || particle.len() == surface.len()
            || !normalized.token.is(pos::FINAL_PARTICLE)
            || !particle.chars().next_back().is_some_and(|character| matches!(character, 'ぁ'..='ゖ'))
            || is_dictionary_phrase()
        {
            continue;
        }
        let position = range.start + particle.len();
        let stripped = format!("{}{}", &text[..position], &text[range.end..]);
        let without_tail = analyzer.analyze_document_with_constraints(&stripped, &youon_constraints(&stripped))?;
        let keeps_boundary = without_tail.tokens.iter().any(|token| token.source_range.end == position);
        if keeps_boundary && token_ends_before(&without_tail, position) != token_ends_before(document, position) {
            constraints.push(LatticeConstraint::Boundary(position, BoundaryKind::Token));
        }
    }
    for gap in gaps_after_long_mark(text) {
        let clause = &text[..gap];
        let alone = analyzer.analyze_document_with_constraints(clause, &youon_constraints(clause))?;
        let ends = token_ends_before(&alone, gap);
        if ends != token_ends_before(document, gap) {
            let boundary = |end| LatticeConstraint::Boundary(end, BoundaryKind::Token);
            constraints.extend(ends.into_iter().map(boundary));
        }
    }
    Ok((constraints, Some(costed)))
}

pub const LONG_VOWEL_MAX_RUNS: usize = 12;
const PLAN_BITS: usize = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LongVowelMode {
    Wave = 1,
    Standard = 2,
    Overlap = 3,
    Delete = 4,
}

impl LongVowelMode {
    fn from_bits(bits: u64) -> Option<Self> {
        match bits {
            1 => Some(Self::Wave),
            2 => Some(Self::Standard),
            3 => Some(Self::Overlap),
            4 => Some(Self::Delete),
            _ => None,
        }
    }
}

pub fn plan_with_mode(plan: u64, run: usize, mode: LongVowelMode) -> u64 {
    let shift = run * PLAN_BITS;
    (plan & !(0b111 << shift)) | ((mode as u64) << shift)
}

fn plan_mode(plan: u64, run: usize) -> Option<LongVowelMode> {
    LongVowelMode::from_bits((plan >> (run * PLAN_BITS)) & 0b111)
}

struct LongVowelRun {
    start: usize,
    end: usize,
    previous: char,
}

fn long_vowel_runs(text: &str) -> Vec<LongVowelRun> {
    let mut runs: Vec<LongVowelRun> = Vec::new();
    let mut previous: Option<char> = None;
    for (index, character) in text.char_indices() {
        if character == 'ー' {
            match runs.last_mut() {
                Some(run) if run.end == index => run.end = index + character.len_utf8(),
                _ => {
                    if let Some(previous) = previous {
                        runs.push(LongVowelRun { start: index, end: index + character.len_utf8(), previous });
                    }
                }
            }
        }
        previous = Some(character);
    }
    runs.retain(|run| !followed_by_name_suffix(&text[run.end..]));
    runs.truncate(LONG_VOWEL_MAX_RUNS);
    runs
}

fn followed_by_name_suffix(rest: &str) -> bool {
    let particle_like = semantic_class::starts_with_class(rest, SemClass::ParticleLikeNameSuffix);
    !particle_like
        && (honorific_suffix_len(rest).is_some()
            || semantic_class::starts_with_class(rest, SemClass::NameSuffixVariantPrefix))
}

fn is_quotative_run(before_run: &str, previous: char, after_run: &str) -> bool {
    after_run.starts_with("って")
        || match previous {
            'つ' => true,
            'ゅ' => semantic_class::ends_with_class(before_run, SemClass::ChuContractionSuffix),
            _ => false,
        }
}

fn plain_hiragana_vowel(character: char) -> Option<char> {
    hiragana_vowel(character).filter(|_| matches!(character, 'ぁ'..='ゖ'))
}

pub struct LongVowelChoices {
    pub quotative: bool,
    pub modes: Vec<LongVowelMode>,
}

pub fn long_vowel_run_modes(text: &str) -> Vec<LongVowelChoices> {
    long_vowel_runs(text)
        .iter()
        .map(|run| {
            let modes = if plain_hiragana_vowel(run.previous).is_some() {
                vec![LongVowelMode::Standard, LongVowelMode::Overlap, LongVowelMode::Delete, LongVowelMode::Wave]
            } else if matches!(run.previous, 'ぁ'..='ゖ') {
                vec![LongVowelMode::Delete, LongVowelMode::Wave]
            } else {
                vec![LongVowelMode::Delete]
            };
            let quotative = is_quotative_run(&text[..run.start], run.previous, &text[run.end..]);
            LongVowelChoices { quotative, modes }
        })
        .collect()
}

fn plan_replacement(mode: LongVowelMode, run: &LongVowelRun) -> String {
    match (mode, plain_hiragana_vowel(run.previous)) {
        (LongVowelMode::Wave, _) => "〜".repeat((run.end - run.start) / 'ー'.len_utf8()),
        (LongVowelMode::Standard, Some('お')) => "う".to_owned(),
        (LongVowelMode::Standard, Some('え')) => "い".to_owned(),
        (LongVowelMode::Overlap, Some(vowel)) => vowel.to_string(),
        _ => String::new(),
    }
}

pub fn apply_long_vowel_plan<'a>(text: Cow<'a, str>, plan: u64, log: &mut RewriteLog) -> Cow<'a, str> {
    let runs = long_vowel_runs(&text);
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for (index, run) in runs.iter().enumerate() {
        let Some(mode) = plan_mode(plan, index) else { continue };
        result.push_str(&text[last..run.start]);
        let replacement = plan_replacement(mode, run);
        let start = result.len();
        let kind = if mode == LongVowelMode::Wave { "long-vowel-wave" } else { "long-vowel" };
        log.record(kind, start, start + (run.end - run.start), replacement.len());
        result.push_str(&replacement);
        last = run.end;
    }
    if last == 0 {
        return text;
    }
    result.push_str(&text[last..]);
    Cow::Owned(result)
}
