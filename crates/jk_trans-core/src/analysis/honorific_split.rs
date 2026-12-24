use std::ops::Range;

use jk_trans_rules_ir::char_class::is_kana;
use jk_trans_text::kana_char::is_katakana_char;

use crate::dictionary::{Dictionary, PinnedPhraseKind, PinnedPhraseTrie};
use crate::ja_form::CForm;
use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::{ctype, pos, PosClass, Token};
use crate::transfer::grammar::nominal_chain::is_word_compound_pieces;
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};

use super::{PHRASE_FEATURE_PERSON, honorific_suffix_len};

const MIN_NAME_CHARS: usize = 2;
const MIN_WORD_CHARS: usize = 2;
const MIN_SPLIT_PIECES: usize = 2;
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
}

fn honorific_sites(text: &str) -> Vec<HonorificSite> {
    let mut sites = Vec::new();
    let mut kana_run = CharRun::default();
    let mut katakana_run = CharRun::default();
    for (at, character) in text.char_indices() {
        let kana_run_start = kana_run.name_start();
        let katakana_run_start = katakana_run.name_start();
        if (kana_run_start.is_some() || katakana_run_start.is_some())
            && let Some(length) = honorific_suffix_len(&text[at..])
        {
            let honorific = at..at + length;
            sites.push(HonorificSite { kana_run_start, katakana_run_start, honorific });
        }
        kana_run.advance(at, is_kana(character));
        katakana_run.advance(at, is_katakana_char(character));
    }
    sites
}

fn ranges_overlap(first: &Range<usize>, second: &Range<usize>) -> bool {
    first.start < second.end && second.start < first.end
}

fn continues_predicate(token: &Token) -> bool {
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

fn fused_spans(
    dictionary: &Dictionary,
    text: &str,
    document: &NormalizedDocument,
    sites: &[HonorificSite],
) -> Vec<HonorificSpan> {
    sites
        .iter()
        .enumerate()
        .filter_map(|(index, site)| match classify_fusion(document, &site.honorific) {
            Some(fused) => predicate_span(text, document, &sites[..index], site, &fused),
            None => split_run_span(dictionary, document, site),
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
        Fusion::CannotEndSentence => false,
        Fusion::ValidPredicate => !names_a_person(dictionary, name),
        Fusion::SplitKatakanaRun => is_known_entry(dictionary, name),
    }
}

fn split_boundaries(text: &str, span: &HonorificSpan) -> Vec<LatticeConstraint> {
    let token_starts = [span.name.start, span.honorific.start]
        .into_iter()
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
    let pinned_name = (span.fusion == Fusion::SplitKatakanaRun).then_some(name_is_person);
    token_starts.chain(run_inside).chain(pinned_name).collect()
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
    honorific_is_suffix && !name_has_predicate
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
    for span in fused_spans(dictionary, text, &original.document, &sites) {
        let name = &text[span.name.clone()];
        if is_withheld(dictionary, &span, name) {
            continue;
        }
        let boundaries = split_boundaries(text, &span);
        let constraints: Vec<LatticeConstraint> =
            base.iter().chain(&adopted).chain(&boundaries).cloned().collect();
        let Some(trial) = trial_analysis(analyzer, text, &constraints) else {
            continue;
        };
        if is_adopted(&trial.document, &span) {
            adopted.extend(boundaries);
            latest = Some(trial);
        }
    }
    Ok((adopted, Some(latest.unwrap_or(original))))
}
