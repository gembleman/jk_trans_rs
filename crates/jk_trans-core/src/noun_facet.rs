use std::ops::Range;

use crate::data_table::{self, DataTable};
use crate::fast_hash::HashMap;
use crate::table_schema::{line_bound, NOUN_FACET_RANGES, WLSP_NOUN};
use crate::token::{Token, pos};
use jk_trans_text::kana_char::{KanaScript, is_kana_spelling};
use jk_trans_text::kanji_char::is_unified_kanji;

const RANGE_FACET_COLUMN: usize = 0;
const RANGE_PREFIX_COLUMN: usize = 1;
const RANGE_EXCLUDE_COLUMN: usize = 2;
const WORD_LEMMA_COLUMN: usize = 0;
const WORD_READING_COLUMN: usize = 1;
const WORD_CODES_COLUMN: usize = 2;

pub type FacetId = u16;

const SUFFIX_HEADING_PREFIX: &str = "-";
const HEADING_CHAIN_LIMIT: usize = 4;
const SINO_GOSHU: &str = "漢";
const TAIL_SECTION_BYTES: usize = 4;
const MIN_TAIL_COMPOUNDS: usize = 5;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct FacetSet(u64);

static NO_FACETS: FacetSet = FacetSet(0);

impl FacetSet {
    pub fn contains(&self, facet: FacetId) -> bool {
        self.0.checked_shr(u32::from(facet)).is_some_and(|bits| bits & 1 != 0)
    }

    pub fn contains_any(&self, facets: &[FacetId]) -> bool {
        facets.iter().any(|&facet| self.contains(facet))
    }

    fn insert(&mut self, facet: FacetId) {
        self.0 |= 1 << facet;
    }

    fn union_with(&mut self, other: FacetSet) {
        self.0 |= other.0;
    }
}

pub struct FacetRange {
    facet: FacetId,
    prefix: &'static str,
    excluded: Vec<&'static str>,
}

impl FacetRange {
    fn prefixes(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.excluded.iter().copied().chain([self.prefix])
    }

    fn covers(&self, code: &str) -> bool {
        code.starts_with(self.prefix) && !self.excluded.iter().any(|prefix| code.starts_with(prefix))
    }
}

pub struct FacetRanges {
    names: Vec<&'static str>,
    ranges: Vec<FacetRange>,
}

impl FacetRanges {
    fn id_of(&self, name: &str) -> Option<FacetId> {
        self.names.iter().position(|known| *known == name).and_then(|id| FacetId::try_from(id).ok())
    }

    fn facets_of_code(&self, code: &str) -> FacetSet {
        let mut set = FacetSet::default();
        for range in self.ranges.iter().filter(|range| range.covers(code)) {
            set.insert(range.facet);
        }
        set
    }
}

fn load_ranges() -> Result<FacetRanges, String> {
    let mut names: Vec<&'static str> = Vec::new();
    let mut ranges = Vec::new();
    for row in &data_table::load_rows(&NOUN_FACET_RANGES)? {
        let name = row.cell(RANGE_FACET_COLUMN);
        let position = names.iter().position(|known| *known == name).unwrap_or_else(|| {
            names.push(name);
            names.len() - 1
        });
        let facet = FacetId::try_from(position)
            .ok()
            .filter(|&facet| u32::from(facet) < u64::BITS)
            .ok_or_else(|| row.cell_error(RANGE_FACET_COLUMN, "too many semantic facets"))?;
        let excluded = row.cell(RANGE_EXCLUDE_COLUMN).split_whitespace().collect();
        ranges.push(FacetRange { facet, prefix: row.cell(RANGE_PREFIX_COLUMN), excluded });
    }
    Ok(FacetRanges { names, ranges })
}

struct PrefixNode {
    facets: FacetSet,
    children: Vec<(char, usize)>,
}

impl PrefixNode {
    fn child(&self, next: char) -> Option<usize> {
        self.children.iter().find(|child| child.0 == next).map(|child| child.1)
    }
}

struct PrefixFacets(Vec<PrefixNode>);

impl PrefixFacets {
    fn of_ranges(ranges: &FacetRanges) -> Self {
        let node_of = |path| PrefixNode { facets: ranges.facets_of_code(path), children: Vec::new() };
        let mut nodes = vec![node_of("")];
        for prefix in ranges.ranges.iter().flat_map(FacetRange::prefixes) {
            let mut at = 0;
            for (offset, next) in prefix.char_indices() {
                at = nodes[at].child(next).unwrap_or_else(|| {
                    let added = nodes.len();
                    nodes.push(node_of(&prefix[..offset + next.len_utf8()]));
                    nodes[at].children.push((next, added));
                    added
                });
            }
        }
        PrefixFacets(nodes)
    }

    fn facets_of(&self, code: &str) -> FacetSet {
        let mut node = &self.0[0];
        for next in code.chars() {
            let Some(child) = node.child(next) else {
                break;
            };
            node = &self.0[child];
        }
        node.facets
    }
}

pub static RANGES_TABLE: DataTable<FacetRanges> = DataTable::new(load_ranges);

pub fn facet_ids<'a>(names: impl Iterator<Item = &'a str>) -> Vec<FacetId> {
    let ranges = RANGES_TABLE.get();
    names.filter_map(|name| ranges.id_of(name)).collect()
}

pub fn checked_facet_ids<'a>(names: impl Iterator<Item = &'a str>) -> Result<Vec<FacetId>, &'a str> {
    let ranges = RANGES_TABLE.get();
    names.map(|name| ranges.id_of(name).ok_or(name)).collect()
}

struct ReadingFacets {
    reading: &'static str,
    facets: FacetSet,
    codes: &'static str,
}

struct SpelledFacets {
    facets: FacetSet,
    codes: Vec<&'static str>,
}

struct WordSense {
    facets: &'static FacetSet,
    codes: &'static [&'static str],
}

impl WordSense {
    const NONE: WordSense = WordSense { facets: &NO_FACETS, codes: &[] };
}

pub struct WordFacets {
    readings: Vec<ReadingFacets>,
    readings_of_lemma: HashMap<&'static str, Range<u32>>,
    kana_spelled: HashMap<&'static str, SpelledFacets>,
    codes_of_compound_tail: HashMap<char, Vec<&'static str>>,
}

impl WordFacets {
    fn readings_of(&self, lemma: &str) -> Option<&[ReadingFacets]> {
        let range = self.readings_of_lemma.get(lemma)?;
        Some(&self.readings[range.start as usize..range.end as usize])
    }
}

fn load_words() -> Result<WordFacets, String> {
    let prefixes = PrefixFacets::of_ranges(RANGES_TABLE.get());
    let text = WLSP_NOUN.text();
    let row_bound = line_bound(text);
    let mut readings: Vec<ReadingFacets> = Vec::with_capacity(row_bound);
    let mut readings_of_lemma: HashMap<&'static str, Range<u32>> =
        HashMap::with_capacity_and_hasher(row_bound, Default::default());
    let mut kana_spelled: HashMap<&'static str, SpelledFacets> = HashMap::default();
    let mut codes_of_compound_tail: HashMap<char, Vec<&'static str>> = HashMap::default();
    for row in WLSP_NOUN.read_rows(text)? {
        let row = row?;
        let codes = row.cell(WORD_CODES_COLUMN);
        let mut facets = FacetSet::default();
        for code in codes.split_whitespace() {
            facets.union_with(prefixes.facets_of(code));
        }
        let lemma = row.cell(WORD_LEMMA_COLUMN);
        let reading = row.cell(WORD_READING_COLUMN);
        if is_kana_spelling(lemma) {
            let spelled = kana_spelled
                .entry(reading)
                .or_insert_with(|| SpelledFacets { facets: FacetSet::default(), codes: Vec::new() });
            spelled.facets.union_with(facets);
            spelled.codes.push(codes);
        }
        if let Some(tail) = two_kanji_tail(lemma) {
            codes_of_compound_tail.entry(tail).or_default().push(codes);
        }
        let at = u32::try_from(readings.len())
            .map_err(|_| row.cell_error(WORD_LEMMA_COLUMN, "too many word sense rows"))?;
        let lemma_readings = readings_of_lemma.entry(lemma).or_insert(at..at);
        if lemma_readings.end != at {
            return Err(row.cell_error(WORD_LEMMA_COLUMN, "rows of the same lemma are not adjacent"));
        }
        lemma_readings.end = at + 1;
        readings.push(ReadingFacets { reading, facets, codes });
    }
    readings.shrink_to_fit();
    Ok(WordFacets { readings, readings_of_lemma, kana_spelled, codes_of_compound_tail })
}

pub static TABLE: DataTable<WordFacets> = DataTable::new(load_words);

fn two_kanji_tail(word: &str) -> Option<char> {
    let mut characters = word.chars();
    match (characters.next(), characters.next(), characters.next()) {
        (Some(first), Some(last), None) => {
            (is_unified_kanji(first) && is_unified_kanji(last)).then_some(last)
        }
        _ => None,
    }
}

fn single_sino_kanji(token: &Token) -> Option<char> {
    let mut characters = token.surface.chars();
    match (characters.next(), characters.next()) {
        (Some(only), None) => {
            (token.goshu == SINO_GOSHU && is_unified_kanji(only)).then_some(only)
        }
        _ => None,
    }
}

fn code_sections(cells: &[&'static str]) -> impl Iterator<Item = &'static str> {
    cells
        .iter()
        .flat_map(|cell| (*cell).split_whitespace())
        .map(|code| code.get(..TAIL_SECTION_BYTES).unwrap_or(code))
}

pub fn drops_tail_class_in_compound(run: &(impl TokenRun + ?Sized), index: usize) -> bool {
    let Some(previous_at) = index.checked_sub(1) else { return false };
    let head = run.token_at(index);
    let previous = run.token_at(previous_at);
    let Some(tail) = single_sino_kanji(head) else { return false };
    if !head.is(pos::NOUN_COMMON)
        || !joins_heading_chain(previous)
        || single_sino_kanji(previous).is_none()
    {
        return false;
    }
    let own = head_word_sense(head, Some(previous)).codes;
    if own.is_empty() {
        return false;
    }
    let keeps_section = |cells: &[&'static str]| {
        code_sections(cells).any(|section| code_sections(own).any(|mine| mine == section))
    };
    let whole = heading_chain_sense(run, index).codes;
    if !whole.is_empty() {
        return !keeps_section(whole);
    }
    let listed = TABLE.get().codes_of_compound_tail.get(&tail).map_or(&[][..], Vec::as_slice);
    let keeping = listed.iter().filter(|cell| keeps_section(std::slice::from_ref(*cell))).count();
    listed.len() >= MIN_TAIL_COMPOUNDS && keeping * 2 <= listed.len()
}

#[derive(Clone, Copy)]
enum ReadingMatch {
    Lenient,
    Exact,
    Chain,
}

fn word_sense(lemma_base: &str, reading: &str, matching: ReadingMatch) -> WordSense {
    let words = TABLE.get();
    let Some(candidates) = words.readings_of(lemma_base) else {
        return match (matching, words.kana_spelled.get(reading)) {
            (ReadingMatch::Lenient, Some(spelled)) => {
                WordSense { facets: &spelled.facets, codes: spelled.codes.as_slice() }
            }
            _ => WordSense::NONE,
        };
    };
    let exact = candidates.iter().find(|row| row.reading == reading);
    match (exact, matching, candidates) {
        (Some(row), _, _) | (None, ReadingMatch::Lenient | ReadingMatch::Chain, [row]) => {
            WordSense {
                facets: &row.facets,
                codes: std::slice::from_ref(&row.codes),
            }
        }
        _ => WordSense::NONE,
    }
}

fn suffix_sense(token: &Token) -> WordSense {
    let heading = format!("{SUFFIX_HEADING_PREFIX}{}", token.lemma_base());
    word_sense(&heading, &token.lemma_kana, ReadingMatch::Exact)
}

fn suffix_or_noun_sense(token: &Token) -> WordSense {
    let suffix = suffix_sense(token);
    if !suffix.codes.is_empty() {
        return suffix;
    }
    word_sense(token.lemma_base(), &token.lemma_kana, ReadingMatch::Exact)
}

pub fn may_be_bound_after_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_COUNTER_CAPABLE)
}

fn is_bound_after_noun(token: &Token, previous: Option<&Token>) -> bool {
    may_be_bound_after_noun(token)
        && previous.is_some_and(|before| before.is(pos::NOUN) && !before.is(pos::NOUN_NUMERAL))
}

pub trait TokenRun {
    fn token_at(&self, index: usize) -> &Token;
}

impl TokenRun for Token {
    fn token_at(&self, _index: usize) -> &Token {
        self
    }
}

impl TokenRun for [Token] {
    fn token_at(&self, index: usize) -> &Token {
        &self[index]
    }
}

fn joins_heading_chain(token: &Token) -> bool {
    (token.is(pos::NOUN) && !token.is(pos::NOUN_PROPER) && !token.is(pos::NOUN_NUMERAL))
        || token.is(pos::PREFIX)
        || token.is(pos::SUFFIX_NOMINAL)
}

fn chain_start(run: &(impl TokenRun + ?Sized), index: usize) -> usize {
    let mut start = index;
    while index - start + 1 < HEADING_CHAIN_LIMIT
        && start > 0
        && joins_heading_chain(run.token_at(start - 1))
    {
        start -= 1;
    }
    start
}

fn chain_start_after_go_prefix(run: &(impl TokenRun + ?Sized), index: usize) -> usize {
    let start = chain_start(run, index);
    if start < index && run.token_at(start).is_go_prefix() { start + 1 } else { start }
}

fn heading_chain_sense(run: &(impl TokenRun + ?Sized), index: usize) -> WordSense {
    let head = run.token_at(index);
    if !joins_heading_chain(head) {
        return WordSense::NONE;
    }
    let earliest = chain_start(run, index);
    for start in earliest..index {
        let mut heading = String::new();
        let mut reading = String::new();
        for at in start..=index {
            let token = run.token_at(at);
            heading.push_str(token.lemma_base());
            reading.push_str(&token.lemma_kana);
        }
        let sense = word_sense(&heading, &reading, ReadingMatch::Chain);
        if !sense.codes.is_empty() {
            return sense;
        }
    }
    WordSense::NONE
}

fn token_word_senses(run: &(impl TokenRun + ?Sized), index: usize) -> [WordSense; 2] {
    let token = run.token_at(index);
    let previous = index.checked_sub(1).map(|before| run.token_at(before));
    [heading_chain_sense(run, index), head_word_sense(token, previous)]
}

fn head_word_sense(token: &Token, previous: Option<&Token>) -> WordSense {
    if token.is(pos::NOUN) || token.is(pos::PRONOUN) {
        let bound = if is_bound_after_noun(token, previous) { suffix_sense(token) } else { WordSense::NONE };
        if !bound.codes.is_empty() {
            return bound;
        }
        word_sense(token.lemma_base(), &token.lemma_kana, ReadingMatch::Lenient)
    } else if token.is(pos::SUFFIX_NOMINAL) {
        suffix_or_noun_sense(token)
    } else {
        WordSense::NONE
    }
}

pub fn token_has_noun_facet(run: &(impl TokenRun + ?Sized), index: usize, facets: &[FacetId]) -> bool {
    token_word_senses(run, index).iter().any(|sense| sense.facets.contains_any(facets))
}

pub fn token_has_joined_noun_facet(run: &(impl TokenRun + ?Sized), index: usize, facets: &[FacetId]) -> bool {
    heading_chain_sense(run, index).facets.contains_any(facets)
}

fn is_kana_variant_of(written: &str, heading: &str) -> bool {
    let written_letters_in_heading = written.chars().all(|character| match KanaScript::of(character) {
        Some(KanaScript::Hiragana) => true,
        Some(KanaScript::Katakana) => false,
        None => heading.contains(character),
    });
    let heading_okurigana_kept = heading
        .chars()
        .filter(|&character| KanaScript::of(character) == Some(KanaScript::Hiragana))
        .all(|character| written.contains(character));
    written_letters_in_heading && heading_okurigana_kept
}

fn written_whole_chain_sense(run: &(impl TokenRun + ?Sized), index: usize) -> WordSense {
    let head = run.token_at(index);
    if !joins_heading_chain(head) {
        return WordSense::NONE;
    }
    let mut heading = String::new();
    let mut reading = String::new();
    let mut written = String::new();
    for at in chain_start_after_go_prefix(run, index)..=index {
        let token = run.token_at(at);
        heading.push_str(token.lemma_base());
        reading.push_str(&token.lemma_kana);
        written.push_str(token.surface.as_str());
    }
    if written != heading && !is_kana_variant_of(&written, &heading) {
        return WordSense::NONE;
    }
    word_sense(&heading, &reading, ReadingMatch::Chain)
}

pub fn whole_chain_has_facet_outside(
    run: &(impl TokenRun + ?Sized),
    index: usize,
    facets: &[FacetId],
    outside: &[FacetId],
) -> bool {
    let ranges = RANGES_TABLE.get();
    let codes = written_whole_chain_sense(run, index).codes.iter().flat_map(|cells| (*cells).split_whitespace());
    codes.map(|code| ranges.facets_of_code(code)).any(|covering| {
        covering.contains_any(facets) && !covering.contains_any(outside)
    })
}

pub fn heading_chain_headings(run: &(impl TokenRun + ?Sized), index: usize) -> Vec<String> {
    if !joins_heading_chain(run.token_at(index)) {
        return Vec::new();
    }
    (chain_start_after_go_prefix(run, index)..=index)
        .map(|start| (start..=index).map(|at| run.token_at(at).lemma_base()).collect())
        .collect()
}

pub fn token_sole_noun_facets(
    run: &(impl TokenRun + ?Sized),
    index: usize,
    among: &[FacetId],
) -> Vec<FacetId> {
    let ranges = RANGES_TABLE.get();
    let code_facets: Vec<FacetSet> = token_wlsp_codes(run, index).map(|code| ranges.facets_of_code(code)).collect();
    if code_facets.is_empty() {
        return Vec::new();
    }
    among.iter().copied().filter(|&facet| code_facets.iter().all(|set| set.contains(facet))).collect()
}

pub fn heading_chain_sole_facet(
    run: &(impl TokenRun + ?Sized),
    index: usize,
    among: &[FacetId],
) -> Option<usize> {
    let ranges = RANGES_TABLE.get();
    let code_facets: Vec<FacetSet> = heading_chain_sense(run, index)
        .codes
        .iter()
        .flat_map(|cells| (*cells).split_whitespace())
        .map(|code| ranges.facets_of_code(code))
        .collect();
    if code_facets.is_empty() {
        return None;
    }
    among.iter().position(|&facet| code_facets.iter().all(|set| set.contains(facet)))
}

pub fn token_wlsp_codes(
    run: &(impl TokenRun + ?Sized),
    index: usize,
) -> impl Iterator<Item = &'static str> {
    token_word_senses(run, index)
        .into_iter()
        .flat_map(|sense| sense.codes.iter())
        .flat_map(|cells| (*cells).split_whitespace())
}
