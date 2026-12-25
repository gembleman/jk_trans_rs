use std::ops::Range;

use jk_trans_rules_ir::char_class::is_kana;
use jk_trans_text::kana_char::is_katakana_char;
use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;

use crate::dictionary::{Dictionary, PinnedPhraseKind, PinnedPhraseTrie};
use crate::ja_form::{CForm, JaForm};
use crate::kana_names::is_name_before_honorific;
use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::{ctype, pos, PosClass, Token};
use crate::transfer::grammar::nominal_chain::is_word_compound_pieces;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::elongation::PROLONGED_SOUND_MARK;
use super::listed_name::{
    cuts_read_words, is_common_word, is_marked_name_before_adverb, is_one_token, is_word_with_honorific,
};
use super::{PHRASE_FEATURE_PERSON, honorific_suffix_len};
use crate::semantic_class::{self, SemClass};

const MIN_NAME_CHARS: usize = 2;
const MIN_WORD_CHARS: usize = 2;
const MAX_LISTED_NAME_CHARS: usize = 5;
const MIN_SPLIT_PIECES: usize = 2;
const FORMAL_TIME_NOUN: &str = "時";
const PERSON_NAME_POS: &str = "名詞-固有名詞-人名";

const NAME_RUN_HARD_STOPPERS: PosClass = pos::PARTICLE
    .union(pos::AUX_VERB)
    .union(pos::SUPPLEMENTARY_SYMBOL)
    .union(pos::SYMBOL)
    .union(pos::CONJUNCTION)
    .union(pos::INTERJECTION);

const NAME_RUN_INDEPENDENT_WORDS: PosClass =
    pos::ADVERB.union(pos::ADNOMINAL).union(pos::VERB).union(pos::ADJECTIVE);

struct NameRunBounds {
    stopping: PosClass,
    stopping_whole_words: PosClass,
}

const NAME_RUN_BOUNDS_BY_PREFERENCE: [NameRunBounds; 2] = [
    NameRunBounds {
        stopping: NAME_RUN_HARD_STOPPERS.union(pos::NOUN_COMMON_ADVERBIAL_CAPABLE),
        stopping_whole_words: NAME_RUN_INDEPENDENT_WORDS,
    },
    NameRunBounds { stopping: NAME_RUN_HARD_STOPPERS, stopping_whole_words: PosClass::empty() },
];

struct HonorificSite {
    kana_run_start: Option<usize>,
    katakana_run_start: Option<usize>,
    honorific: Range<usize>,
}

#[derive(Default)]
struct CharRun {
    start: usize,
    chars: usize,
}

impl CharRun {
    fn advance(&mut self, at: usize, continues: bool) {
        if !continues {
            self.chars = 0;
            return;
        }
        if self.chars == 0 {
            self.start = at;
        }
        self.chars += 1;
    }

    fn name_start(&self) -> Option<usize> {
        (self.chars >= MIN_NAME_CHARS).then_some(self.start)
    }
}

struct HonorificSpan {
    name: Range<usize>,
    honorific: Range<usize>,
    fusion: Fusion,
}

struct FusedHead {
    index: usize,
    start: usize,
    fusion: Fusion,
    spans_honorific_alone: bool,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Fusion {
    CannotEndSentence,
    ValidPredicate,
    SplitKatakanaRun,
    ListedName,
    ListedNameAfterWord,
}

impl Fusion {
    fn pins_listed_name(self) -> bool {
        matches!(self, Fusion::ListedName | Fusion::ListedNameAfterWord)
    }
}

fn honorific_sites(text: &str) -> Vec<HonorificSite> {
    let mut sites = Vec::new();
    let mut kana_run = CharRun::default();
    let mut katakana_run = CharRun::default();
    let mut stretched_run = CharRun::default();
    for (at, character) in text.char_indices() {
        let kana_run_start = kana_run.name_start();
        let katakana_run_start = katakana_run.name_start();
        let after_name = kana_run_start.is_some() || katakana_run_start.is_some() || stretched_run.name_start().is_some();
        if after_name
            && let Some(length) = honorific_suffix_len(&text[at..])
        {
            let honorific = at..at + length;
            sites.push(HonorificSite { kana_run_start, katakana_run_start, honorific });
        }
        kana_run.advance(at, is_kana(character));
        katakana_run.advance(at, is_katakana_char(character));
        stretched_run.advance(at, is_kana(character) || character == PROLONGED_SOUND_MARK);
    }
    sites
}

fn ranges_overlap(first: &Range<usize>, second: &Range<usize>) -> bool {
    first.start < second.end && second.start < first.end
}

pub(super) fn continues_predicate(token: &Token) -> bool {
    token.is(pos::AUX_VERB) || token.is(pos::NOMINALIZING_PARTICLE) || token.is(pos::FINAL_PARTICLE)
}

fn is_hatsuon_form(form: CForm) -> bool {
    form == CForm::TERMINAL_HATSUONBIN || form == CForm::ADNOMINAL_HATSUONBIN
}

fn is_adjective_before_filler(head: &Token) -> bool {
    head.is(pos::ADJECTIVE) && (head.form.is_stem_continuative() || head.form == CForm::STEM_SA)
}

fn is_split_hatsuon_negation(head: &Token, tail: &[NormalizedToken]) -> bool {
    let splittable = head.conjugation_type.is(ctype::MODERN_ICHIDAN)
        || head.conjugation_type.is(ctype::KA_IRREGULAR);
    head.is(pos::VERB)
        && head.form.is_stem_irrealis()
        && splittable
        && matches!(tail, [only] if only.token.is(pos::AUX_VERB))
}

fn fusion_of(head: &Token, tail: &[NormalizedToken], following: Option<&Token>) -> Fusion {
    let continues = following.is_some_and(continues_predicate);
    let whole_hatsuon = tail.is_empty() && is_hatsuon_form(head.form);
    let hatsuon_without_tail = (whole_hatsuon || is_split_hatsuon_negation(head, tail)) && !continues;
    if is_adjective_before_filler(head) || hatsuon_without_tail {
        Fusion::CannotEndSentence
    } else {
        Fusion::ValidPredicate
    }
}

fn classify_fusion(document: &NormalizedDocument, honorific: &Range<usize>) -> Option<FusedHead> {
    let tokens = &document.tokens;
    let head_index = tokens.iter().position(|item| {
        item.source_range.start < honorific.start && honorific.start < item.source_range.end
    })?;
    let head = &tokens[head_index];
    let tail_start = head_index + 1;
    let tail_len = tokens[tail_start..]
        .iter()
        .take_while(|item| item.source_range.start < honorific.end)
        .count();
    let tail = &tokens[tail_start..tail_start + tail_len];
    let reach = tail.last().map_or(head.source_range.end, |item| item.source_range.end);
    let following = tokens.get(tail_start + tail_len).map(|item| &item.token);
    (reach == honorific.end && head.token.is_predicate_word()).then(|| FusedHead {
        index: head_index,
        start: head.source_range.start,
        fusion: fusion_of(&head.token, tail, following),
        spans_honorific_alone: tail.is_empty(),
    })
}

fn fusion_for_name(head: &FusedHead, name: &Range<usize>) -> Fusion {
    let head_is_whole_name_and_honorific = head.spans_honorific_alone && name.start == head.start;
    if head_is_whole_name_and_honorific {
        Fusion::ValidPredicate
    } else {
        head.fusion
    }
}

fn is_name_token(
    document: &NormalizedDocument,
    item: &NormalizedToken,
    bounds: &NameRunBounds,
) -> bool {
    let Some(surface) = document.source.get(item.source_range.clone()) else {
        return false;
    };
    let is_whole_word = surface.chars().count() >= MIN_WORD_CHARS;
    surface.chars().all(is_kana)
        && !item.token.is(bounds.stopping)
        && !(is_whole_word && item.token.is(bounds.stopping_whole_words))
}

fn name_run(
    document: &NormalizedDocument,
    text: &str,
    kana_run_start: usize,
    honorific_start: usize,
    head_index: usize,
) -> Option<Range<usize>> {
    let head_start = document.tokens[head_index].source_range.start;
    NAME_RUN_BOUNDS_BY_PREFERENCE.iter().find_map(|bounds| {
        let run_start = document.tokens[..head_index]
            .iter()
            .rev()
            .take_while(|item| is_name_token(document, item, bounds))
            .last()
            .map_or(head_start, |item| item.source_range.start);
        let name = run_start.max(kana_run_start)..honorific_start;
        (text.get(name.clone())?.chars().count() >= MIN_NAME_CHARS).then_some(name)
    })
}

fn predicate_span(
    text: &str,
    document: &NormalizedDocument,
    earlier_sites: &[HonorificSite],
    site: &HonorificSite,
    fused: &FusedHead,
) -> Option<HonorificSpan> {
    let name = name_run(document, text, site.kana_run_start?, site.honorific.start, fused.index)?;
    let swallows_earlier_honorific =
        earlier_sites.iter().any(|earlier| ranges_overlap(&earlier.honorific, &name));
    (!swallows_earlier_honorific).then(|| HonorificSpan {
        fusion: fusion_for_name(fused, &name),
        name,
        honorific: site.honorific.clone(),
    })
}

fn tokens_within<'a>(
    document: &'a NormalizedDocument,
    run: &Range<usize>,
) -> &'a [NormalizedToken] {
    let first = document.tokens.partition_point(|item| item.source_range.start < run.start);
    let tokens = &document.tokens[first..];
    let length = tokens.iter().take_while(|item| item.source_range.end <= run.end).count();
    &tokens[..length]
}

fn is_split_run(
    dictionary: &Dictionary,
    pieces: &[NormalizedToken],
    run: &Range<usize>,
) -> bool {
    let first_starts_run = pieces.first().is_some_and(|item| item.source_range.start == run.start);
    let last_ends_run = pieces.last().is_some_and(|item| item.source_range.end == run.end);
    let has_proper_noun = pieces.iter().any(|item| item.token.is(pos::NOUN_PROPER));
    let reads_as_words = is_word_compound_pieces(dictionary, pieces.iter().map(|item| &item.token));
    first_starts_run
        && last_ends_run
        && pieces.len() >= MIN_SPLIT_PIECES
        && !has_proper_noun
        && !reads_as_words
}

fn split_run_span(
    dictionary: &Dictionary,
    document: &NormalizedDocument,
    site: &HonorificSite,
) -> Option<HonorificSpan> {
    let run = site.katakana_run_start?..site.honorific.start;
    is_split_run(dictionary, tokens_within(document, &run), &run).then(|| HonorificSpan {
        name: run,
        honorific: site.honorific.clone(),
        fusion: Fusion::SplitKatakanaRun,
    })
}

fn continues_word(character: char) -> bool {
    is_kana(character) || character == PROLONGED_SOUND_MARK || is_unified_kanji_or_repeat_mark(character)
}

fn follows_word(text: &str, start: usize) -> bool {
    text[..start].chars().next_back().is_some_and(continues_word)
}

fn listed_name_starts(text: &str, end: usize) -> Vec<usize> {
    let written = text[..end].char_indices().rev();
    let mut starts: Vec<usize> = written
        .take_while(|&(_, character)| is_kana(character) || character == PROLONGED_SOUND_MARK)
        .take(MAX_LISTED_NAME_CHARS)
        .map(|(start, _)| start)
        .filter(|&start| is_name_before_honorific(&text[start..end]))
        .collect();
    starts.reverse();
    starts
}

fn is_read_as_name(document: &NormalizedDocument, span: &HonorificSpan) -> bool {
    let holds = |range: &Range<usize>, class: PosClass| {
        document.tokens.iter().any(|item| item.source_range == *range && item.token.is(class))
    };
    holds(&span.name, pos::NOUN_PROPER_PERSON) && holds(&span.honorific, pos::SUFFIX)
}

fn is_negated_verb(document: &NormalizedDocument, honorific: &Range<usize>) -> bool {
    let Some(head) = document.tokens.iter().position(|item| {
        item.source_range.start < honorific.start && honorific.start < item.source_range.end
    }) else {
        return false;
    };
    let [verb, negation, following, ..] = &document.tokens[head..] else { return false };
    negation.source_range.end == honorific.end
        && is_split_hatsuon_negation(&verb.token, std::slice::from_ref(negation))
        && continues_predicate(&following.token)
}

fn splits_longer_word(original: &NormalizedDocument, trial: &NormalizedDocument, honorific: &Range<usize>) -> bool {
    let starts_longer_word = original
        .tokens
        .iter()
        .any(|item| item.source_range.start == honorific.start && item.source_range.end > honorific.end);
    let rest_is_particle = trial
        .tokens
        .iter()
        .any(|item| item.source_range.start == honorific.end && item.token.is(pos::PARTICLE));
    starts_longer_word && !rest_is_particle
}

fn is_grammar_word(token: &Token) -> bool {
    token.is(pos::PARTICLE)
        || token.is(pos::AUX_VERB)
        || token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        || token.is_lemma(pos::NOUN_COMMON_ADVERBIAL_CAPABLE, FORMAL_TIME_NOUN)
}

fn is_grammar_run(document: &NormalizedDocument, name: &Range<usize>) -> bool {
    let words = tokens_within(document, name);
    let Some(last) = words.last().filter(|item| item.source_range.end == name.end) else { return false };
    let Some(next) = document.tokens.iter().find(|item| item.source_range.start == name.end) else { return false };
    let leads_on = if next.token.is(pos::ADVERB) {
        last.token.is(pos::CONJUNCTIVE_PARTICLE) || last.token.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
    } else {
        next.token.is(pos::ADJECTIVAL_NOUN_AUX_STEM) && last.token.is(pos::PARTICLE)
    };
    leads_on
        && words.first().is_some_and(|item| item.source_range.start == name.start)
        && words.iter().all(|item| is_grammar_word(&item.token))
}

fn cuts_word_before_person(document: &NormalizedDocument, name: &Range<usize>) -> bool {
    document.tokens.windows(2).any(|pair| {
        let [word, person] = pair else { return false };
        word.source_range.start < name.start
            && name.start < word.source_range.end
            && person.source_range == (word.source_range.end..name.end)
            && person.token.is(pos::NOUN_PROPER_PERSON)
            && closes_before_name(word)
    })
}

fn listed_name_spans(text: &str, document: &NormalizedDocument, honorific: &Range<usize>) -> Vec<HonorificSpan> {
    if !semantic_class::starts_with_class(&text[honorific.start..], SemClass::ListedNameHonorific)
        || is_negated_verb(document, honorific)
    {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for start in listed_name_starts(text, honorific.start) {
        let name = start..honorific.start;
        if is_common_word(text, document, &name, honorific) {
            continue;
        }
        let is_word = is_word_with_honorific(document, &name, honorific);
        let fusion = if is_word || !follows_word(text, start) { Fusion::ListedName } else { Fusion::ListedNameAfterWord };
        if fusion == Fusion::ListedNameAfterWord
            && (is_grammar_run(document, &name) || cuts_word_before_person(document, &name))
        {
            continue;
        }
        spans.push(HonorificSpan { name, honorific: honorific.clone(), fusion });
        if is_word {
            break;
        }
    }
    spans
}

fn name_spans(
    dictionary: &Dictionary,
    text: &str,
    document: &NormalizedDocument,
    sites: &[HonorificSite],
) -> Vec<HonorificSpan> {
    sites
        .iter()
        .enumerate()
        .flat_map(|(index, site)| {
            let mut spans = listed_name_spans(text, document, &site.honorific);
            if let Some(read) = spans.iter().position(|span| is_read_as_name(document, span)) {
                spans.truncate(read);
                spans.retain(|span| !follows_word(text, span.name.start));
                return spans;
            }
            spans.extend(match classify_fusion(document, &site.honorific) {
                Some(fused) => predicate_span(text, document, &sites[..index], site, &fused),
                None => split_run_span(dictionary, document, site),
            });
            spans
        })
        .collect()
}

fn is_pinned_person(pins: &PinnedPhraseTrie, run: &str) -> bool {
    let exact = pins
        .longest_prefix_len(run)
        .is_some_and(|(length, kind)| length == run.len() && kind == PinnedPhraseKind::Person);
    let key = crate::nfkc::analysis_key_view(run);
    let mut kana_name = false;
    pins.for_each_kana_name_end(&key, |name_length, _, _| kana_name |= name_length == key.len());
    exact || kana_name
}

fn names_a_person(dictionary: &Dictionary, run: &str) -> bool {
    is_pinned_person(dictionary.pinned_phrases(), run)
        || dictionary.has_person_name_entry(run, PERSON_NAME_POS)
}

fn is_known_entry(dictionary: &Dictionary, run: &str) -> bool {
    names_a_person(dictionary, run) || dictionary.has_compound_key(run)
}

fn is_withheld(dictionary: &Dictionary, span: &HonorificSpan, name: &str) -> bool {
    match span.fusion {
        Fusion::CannotEndSentence | Fusion::ListedName | Fusion::ListedNameAfterWord => false,
        Fusion::ValidPredicate => !names_a_person(dictionary, name),
        Fusion::SplitKatakanaRun => is_known_entry(dictionary, name),
    }
}

fn split_boundaries(text: &str, span: &HonorificSpan) -> Vec<LatticeConstraint> {
    let honorific_end = (span.fusion.pins_listed_name() && span.honorific.end < text.len())
        .then_some(span.honorific.end);
    let token_starts = [span.name.start, span.honorific.start]
        .into_iter()
        .chain(honorific_end)
        .filter(|&position| position > 0)
        .map(|position| LatticeConstraint::Boundary(position, BoundaryKind::Token));
    let run_inside = text[span.name.clone()]
        .char_indices()
        .skip(1)
        .map(|(offset, _)| span.name.start + offset)
        .map(|position| LatticeConstraint::Boundary(position, BoundaryKind::Inside));
    let name_is_person = LatticeConstraint::Feature {
        start: span.name.start,
        end: span.name.end,
        feature: PHRASE_FEATURE_PERSON,
    };
    let pinned_name = (span.fusion == Fusion::SplitKatakanaRun || span.fusion.pins_listed_name()).then_some(name_is_person);
    token_starts.chain(run_inside).chain(pinned_name).collect()
}

const HELD_WORDS_BEFORE_NAME: usize = 2;

fn held_words_before(original: &NormalizedDocument, name_start: usize, settled_end: usize) -> Vec<Range<usize>> {
    let Some(last) = original.tokens.iter().position(|item| item.source_range.end == name_start) else {
        return Vec::new();
    };
    original.tokens[..=last]
        .iter()
        .rev()
        .take(HELD_WORDS_BEFORE_NAME)
        .map(|item| item.source_range.clone())
        .take_while(|range| range.start >= settled_end)
        .collect()
}

fn word_boundaries(text: &str, words: &[Range<usize>]) -> Vec<LatticeConstraint> {
    words
        .iter()
        .flat_map(|range| {
            text[range.clone()].char_indices().map(move |(offset, _)| {
                let kind = if offset == 0 { BoundaryKind::Token } else { BoundaryKind::Inside };
                (range.start + offset, kind)
            })
        })
        .filter(|&(position, _)| position > 0)
        .map(|(position, kind)| LatticeConstraint::Boundary(position, kind))
        .collect()
}

fn keeps_words(original: &NormalizedDocument, trial: &NormalizedDocument, words: &[Range<usize>]) -> bool {
    let class_of = |document: &NormalizedDocument, range: &Range<usize>| {
        document.tokens.iter().find(|item| item.source_range == *range).map(|item| item.token.pos)
    };
    words.iter().all(|range| class_of(original, range) == class_of(trial, range))
}

fn is_adopted(trial: &NormalizedDocument, span: &HonorificSpan) -> bool {
    let honorific_is_suffix = trial
        .tokens
        .iter()
        .any(|item| item.source_range == span.honorific && item.token.is(pos::SUFFIX));
    let name_has_predicate = trial.tokens.iter().any(|item| {
        item.source_range.start >= span.name.start
            && item.source_range.end <= span.honorific.start
            && item.token.is_predicate_word()
    });
    let follows_closed_word = span.fusion != Fusion::ListedNameAfterWord
        || trial.tokens.iter().any(|item| item.source_range.end == span.name.start && closes_before_name(item));
    honorific_is_suffix && !name_has_predicate && follows_closed_word
}

fn closes_before_name(item: &NormalizedToken) -> bool {
    let token = &item.token;
    let stands_alone = token.is(pos::INTERJECTION) || token.is(pos::CONJUNCTION);
    let is_full_word = token.surface.chars().nth(MIN_WORD_CHARS - 1).is_some();
    let ends_predicate = token.is(pos::AUX_VERB)
        && [JaForm::Adnominal, JaForm::Terminal, JaForm::Volitional].into_iter().any(|form| token.form.is(form));
    token.is(pos::PARTICLE) || (stands_alone && is_full_word) || ends_predicate
}

fn trial_analysis(
    analyzer: &MecabAnalyzer,
    text: &str,
    constraints: &[LatticeConstraint],
) -> Option<CostedDocument> {
    analyzer.analyze_costed_with_constraints(text, constraints).ok()
}

pub(super) fn honorific_split_boundaries(
    analyzer: &MecabAnalyzer,
    dictionary: &Dictionary,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    let sites = honorific_sites(text);
    if sites.is_empty() {
        return Ok((Vec::new(), known));
    }
    let original = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let mut adopted: Vec<LatticeConstraint> = Vec::new();
    let mut latest: Option<CostedDocument> = None;
    let mut settled: Option<Range<usize>> = None;
    for span in name_spans(dictionary, text, &original.document, &sites) {
        let name = &text[span.name.clone()];
        if settled.as_ref().is_some_and(|honorific| ranges_overlap(honorific, &span.honorific) || ranges_overlap(honorific, &span.name)) {
            continue;
        }
        if is_withheld(dictionary, &span, name) {
            continue;
        }
        let split = split_boundaries(text, &span);
        let attempt = |boundaries: Vec<LatticeConstraint>| {
            let constraints: Vec<LatticeConstraint> =
                base.iter().chain(&adopted).chain(&boundaries).cloned().collect();
            trial_analysis(analyzer, text, &constraints).map(|trial| (trial, boundaries))
        };
        let settled_end = settled.as_ref().map_or(0, |honorific| honorific.end);
        let held = if span.fusion.pins_listed_name() {
            held_words_before(&original.document, span.name.start, settled_end)
        } else {
            Vec::new()
        };
        let with_held = (!held.is_empty())
            .then(|| attempt(split.iter().cloned().chain(word_boundaries(text, &held)).collect()))
            .flatten()
            .filter(|(trial, _)| keeps_words(&original.document, &trial.document, &held));
        let Some((trial, boundaries)) = with_held.or_else(|| attempt(split)) else {
            continue;
        };
        let cuts_word = span.fusion.pins_listed_name()
            && (!is_one_token(&trial.document, &span.name)
                || splits_longer_word(&original.document, &trial.document, &span.honorific)
                || is_marked_name_before_adverb(text, &original.document, &span.name, &span.honorific)
                || (follows_word(text, span.name.start)
                    && cuts_read_words(&original.document, &trial.document, &span.name, &span.honorific)));
        if !cuts_word && is_adopted(&trial.document, &span) {
            settled = Some(span.honorific.clone());
            adopted.extend(boundaries);
            latest = Some(trial);
        }
    }
    Ok((adopted, Some(latest.unwrap_or(original))))
}
