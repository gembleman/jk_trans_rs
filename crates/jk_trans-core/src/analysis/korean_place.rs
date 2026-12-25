use jk_trans_text::kanji_char::is_unified_kanji;
use jk_trans_text::hangul::is_hangul_syllable;
use std::ops::Range;

use crate::Token;
use crate::token::{PlaceUnit, concatenated_surfaces, pos};
use crate::data_table::DataTable;
use crate::dictionary::Dictionary;
use crate::transfer::normalize::NormalizedToken;
use crate::transfer::rewrite_table::CommonList;
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    KOREAN_PLACE_ALLEY_REF, KOREAN_PLACE_READING_REF, KoreanPlaceAlleyRow, KoreanPlaceReadingRow,
};
use jk_trans_rules_ir::table_ir::fixed::Realization;

const MIN_UNIT_CHARS: usize = 2;
const MIN_LOOSE_LAST_UNIT_CHARS: usize = 3;
const MAX_UNIT_CHARS: usize = 4;
const LOOKAHEAD_TOKENS: usize = 3;
const PLACE_POS: &str = "名詞-固有名詞-地名-一般";
const DIVISION_NOUN_POS: &str = "名詞-普通名詞-一般";

pub struct PlaceTable {
    anchors: Vec<&'static str>,
    anchor_tails: Vec<char>,
    suffixes: Vec<char>,
    loose_suffixes: Vec<char>,
    capitals: Vec<&'static str>,
    capital_follows: Vec<&'static str>,
    contexts: Vec<&'static str>,
    tail_suffixes: Vec<char>,
    context_split_suffixes: Vec<char>,
    readings: Vec<(char, &'static str)>,
    alleys: Vec<(&'static str, &'static str)>,
}

const ALLEY_POS: &str = "名詞-普通名詞-助数詞可能";

pub fn unit_reading_override(c: char) -> Option<&'static str> {
    TABLE.get().readings.iter().find(|&&(mark, _)| mark == c).map(|&(_, korean)| korean)
}

fn unit_mark(chars: &[char]) -> PlaceUnit {
    if chars.iter().any(|&c| unit_reading_override(c).is_some()) {
        PlaceUnit::ReadingOverride
    } else {
        PlaceUnit::Merged
    }
}

fn single_char(word: &str) -> Result<char, String> {
    let mut chars = word.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Ok(c),
        _ => Err(format!("{word}: must be a single character")),
    }
}

fn single_chars(list: CommonList) -> Result<Vec<char>, String> {
    list.words().iter().map(|word| single_char(word)).collect()
}

fn reading_pairs() -> Result<Vec<(char, &'static str)>, String> {
    let mut readings = Vec::new();
    for row in table_eval::rows(KOREAN_PLACE_READING_REF) {
        if let Realization::Word(korean) = row.out() {
            for key in row.surface_keys(KoreanPlaceReadingRow::MARK) {
                readings.push((single_char(key)?, korean));
            }
        }
    }
    Ok(readings)
}

fn alley_pairs() -> Vec<(&'static str, &'static str)> {
    let mut alleys = Vec::new();
    for row in table_eval::rows(KOREAN_PLACE_ALLEY_REF) {
        for first in row.surface_keys(KoreanPlaceAlleyRow::HEAD) {
            for second in row.surface_keys(KoreanPlaceAlleyRow::FOLLOW) {
                alleys.push((*first, *second));
            }
        }
    }
    alleys
}

fn load_table() -> Result<PlaceTable, String> {
    let suffixes = single_chars(CommonList::KoreanPlaceSuffixes)?;
    let context_suffixes = single_chars(CommonList::KoreanPlaceContextSuffixes)?;
    let anchors = CommonList::KoreanPlaceAnchors.words().to_vec();
    let mut anchor_tails: Vec<char> = anchors.iter().filter_map(|anchor| anchor.chars().next_back()).collect();
    anchor_tails.sort_unstable();
    anchor_tails.dedup();
    let context_split_suffixes = [suffixes.as_slice(), context_suffixes.as_slice()].concat();
    Ok(PlaceTable {
        anchors,
        anchor_tails,
        suffixes,
        loose_suffixes: single_chars(CommonList::KoreanPlaceLooseSuffixes)?,
        capitals: CommonList::KoreanPlaceCapitals.words().to_vec(),
        capital_follows: CommonList::KoreanPlaceCapitalFollows.words().to_vec(),
        contexts: CommonList::KoreanPlaceContexts.words().to_vec(),
        tail_suffixes: single_chars(CommonList::KoreanPlaceTailSuffixes)?,
        context_split_suffixes,
        readings: reading_pairs()?,
        alleys: alley_pairs(),
    })
}

pub static TABLE: DataTable<PlaceTable> = DataTable::new(load_table);

enum Edit {
    Replace { tokens: Range<usize>, with: Vec<NormalizedToken> },
    Capital(usize),
}

impl Edit {
    fn start(&self) -> usize {
        match self {
            Self::Replace { tokens, .. } => tokens.start,
            Self::Capital(index) => *index,
        }
    }
}

struct Run<'a> {
    tokens: Range<usize>,
    chars: Vec<char>,
    bounds: Vec<usize>,
    source_start: usize,
    source: &'a [NormalizedToken],
    dictionary: &'a Dictionary,
}

fn is_kanji_token(item: &NormalizedToken) -> bool {
    let surface = item.token.surface.as_ref();
    !surface.is_empty() && surface.chars().all(is_unified_kanji)
}

fn is_adjacent(tokens: &[NormalizedToken], index: usize) -> bool {
    tokens[index - 1].touches(&tokens[index])
}

fn follows_capital(tokens: &[NormalizedToken], first: usize, table: &PlaceTable) -> Option<usize> {
    let capital = first.checked_sub(1).filter(|_| is_adjacent(tokens, first))?;
    table.capitals.contains(&tokens[capital].token.surface.as_ref()).then_some(capital)
}

fn may_hold_place(item: &NormalizedToken, table: &PlaceTable) -> bool {
    item.token.surface.contains(table.context_split_suffixes.as_slice())
        || item.token.is(pos::NOUN_PROPER_PLACE)
}

fn kanji_runs<'a>(
    tokens: &'a [NormalizedToken],
    table: &PlaceTable,
    dictionary: &'a Dictionary,
) -> Vec<Run<'a>> {
    let mut runs = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if !is_kanji_token(&tokens[index]) {
            index += 1;
            continue;
        }
        let start = index;
        index += 1;
        while index < tokens.len() && is_kanji_token(&tokens[index]) && is_adjacent(tokens, index) {
            index += 1;
        }
        let after_prefix = start > 0 && is_adjacent(tokens, start) && tokens[start - 1].token.is(pos::PREFIX);
        let editable = !after_prefix
            && (tokens[start..index].iter().any(|item| may_hold_place(item, table))
                || follows_capital(tokens, start, table).is_some());
        if !editable {
            continue;
        }
        let byte_capacity: usize = tokens[start..index].iter().map(|item| item.token.surface.len()).sum();
        let mut chars = Vec::with_capacity(byte_capacity);
        let mut bounds = Vec::with_capacity(index - start + 1);
        bounds.push(0);
        for item in &tokens[start..index] {
            chars.extend(item.token.surface.chars());
            bounds.push(chars.len());
        }
        let source_start = tokens[start].source_range.start;
        runs.push(Run { tokens: start..index, chars, bounds, source_start, source: tokens, dictionary });
    }
    runs
}

impl Run<'_> {
    fn byte_start(&self, offset: usize) -> usize {
        self.source_start + self.chars[..offset].iter().map(|c| c.len_utf8()).sum::<usize>()
    }

    fn anchor_end(&self, table: &PlaceTable) -> Option<usize> {
        let text: String = self.chars.iter().collect();
        table
            .anchors
            .iter()
            .filter_map(|anchor| {
                let start = text[..text.find(anchor)?].chars().count();
                Some((start, start + anchor.chars().count()))
            })
            .min_by_key(|&(start, end)| (start, std::cmp::Reverse(end)))
            .map(|(_, end)| end)
    }

    fn is_division_mark(&self, at: usize, table: &PlaceTable) -> bool {
        self.chars.get(at).is_some_and(|mark| {
            table.suffixes.contains(mark)
                && table.capital_follows.iter().any(|follow| follow.chars().eq([*mark]))
        })
    }

    fn capital_division_len(&self, table: &PlaceTable) -> usize {
        let first = self.tokens.start;
        let opens_longer_noun = self.source[first].token.is(pos::NOUN_COMMON)
            && (self.bounds[1] > 1
                || self.source[first + 1..self.tokens.end].first().is_some_and(|next| next.token.is(pos::SUFFIX)));
        usize::from(self.is_division_mark(0, table) && !opens_longer_noun)
    }

    fn is_city_before_division(&self, unit: &Range<usize>, table: &PlaceTable) -> bool {
        unit.end < self.chars.len() && self.is_division_mark(unit.end - 1, table)
    }

    fn division_token(&self, piece: Range<usize>) -> NormalizedToken {
        let at = self.token_containing(piece.start);
        if self.bounds[at] == piece.start && self.bounds[at + 1] == piece.end {
            return self.source[self.tokens.start + at].clone();
        }
        let surface: String = self.chars[piece.clone()].iter().collect();
        let source_range = self.byte_start(piece.start)..self.byte_start(piece.end);
        NormalizedToken { token: Token::new(&surface, DIVISION_NOUN_POS, &surface), source_range }
    }

    fn follows_street_number_or_hangul(&self) -> bool {
        let end = self.tokens.end;
        let tokens = self.source;
        let number_follows = end < tokens.len()
            && is_adjacent(tokens, end)
            && tokens[end].token.surface.starts_with(|c: char| c.is_ascii_digit());
        number_follows
            || tokens[end..].iter().take(LOOKAHEAD_TOKENS).any(|item| item.token.surface.chars().any(is_hangul_syllable))
    }

    fn split_units(&self, from: usize, suffixes: &[char], tails: &[char]) -> (Vec<Range<usize>>, bool) {
        let mut units: Vec<Range<usize>> = Vec::new();
        let mut start = from;
        for (offset, c) in self.chars.iter().enumerate().skip(from) {
            if offset > start && suffixes.contains(c) {
                units.push(start..offset + 1);
                start = offset + 1;
            } else if offset == start && tails.contains(c) && let Some(last) = units.last_mut() {
                last.end = offset + 1;
                start = offset + 1;
            }
        }
        (units, start == self.chars.len())
    }

    fn token_containing(&self, offset: usize) -> usize {
        self.bounds.partition_point(|&bound| bound <= offset) - 1
    }

    fn token_ending_at_or_after(&self, offset: usize) -> usize {
        self.bounds.partition_point(|&bound| bound < offset)
    }

    fn gap_pieces(&self, gap: Range<usize>) -> Vec<Range<usize>> {
        let mut cuts = vec![gap.start];
        cuts.extend(self.bounds.iter().copied().filter(|&bound| gap.start < bound && bound < gap.end));
        cuts.push(gap.end);
        cuts.windows(2).filter(|pair| pair[0] < pair[1]).map(|pair| pair[0]..pair[1]).collect()
    }

    fn piece_token(&self, piece: Range<usize>, is_unit: bool) -> NormalizedToken {
        let has_override = is_unit && unit_mark(&self.chars[piece.clone()]) == PlaceUnit::ReadingOverride;
        let whole = (0..self.tokens.len()).find(|&at| self.bounds[at] == piece.start && self.bounds[at + 1] == piece.end);
        if let Some(at) = whole.filter(|_| !has_override) {
            return self.source[self.tokens.start + at].clone();
        }
        let surface: String = self.chars[piece.clone()].iter().collect();
        let source_range = self.byte_start(piece.start)..self.byte_start(piece.end);
        let mut token = Token::new(&surface, PLACE_POS, &surface);
        token.mark.place_unit = Some(if has_override { PlaceUnit::ReadingOverride } else { PlaceUnit::Merged });
        NormalizedToken { token, source_range }
    }

    fn is_mergeable_unit(&self, unit: &Range<usize>, first_of_split: bool, table: &PlaceTable) -> bool {
        let surface: String = self.chars[unit.clone()].iter().collect();
        let starts_with_numeral =
            self.source[self.tokens.start + self.token_containing(unit.start)].token.is(pos::NOUN_NUMERAL);
        (MIN_UNIT_CHARS..=MAX_UNIT_CHARS).contains(&unit.len())
            && !starts_with_numeral
            && (first_of_split || !table.suffixes.contains(&self.chars[unit.start]))
            && !self.dictionary.has_compound_key(&surface)
    }

    fn unit_edit(
        &self,
        units: &[Range<usize>],
        division: usize,
        table: &PlaceTable,
    ) -> Option<Edit> {
        let valid: Vec<&Range<usize>> = units
            .iter()
            .enumerate()
            .filter(|&(position, unit)| self.is_mergeable_unit(unit, position == 0, table))
            .map(|(_, unit)| unit)
            .collect();
        let (first, last) = (valid.first()?, valid.last()?);
        let first_token = self.token_containing(first.start);
        let last_token = self.token_ending_at_or_after(last.end);
        let region = self.bounds[first_token]..self.bounds[last_token];
        let mut with = Vec::new();
        let mut cursor = region.start;
        if cursor < division {
            with.push(self.division_token(cursor..division));
            cursor = division;
        }
        for unit in valid {
            with.extend(self.gap_pieces(cursor..unit.start).into_iter().map(|gap| self.piece_token(gap, false)));
            with.push(self.piece_token(unit.clone(), true));
            cursor = unit.end;
        }
        with.extend(self.gap_pieces(cursor..region.end).into_iter().map(|gap| self.piece_token(gap, false)));
        Some(Edit::Replace { tokens: self.tokens.start + first_token..self.tokens.start + last_token, with })
    }

    fn has_known_stem(&self, unit: &Range<usize>) -> bool {
        let stem: String = self.chars[unit.start..unit.end - 1].iter().collect();
        stem.chars().count() >= MIN_UNIT_CHARS && self.dictionary.has_compound_key(&stem)
    }

    fn context_edits(&self, table: &PlaceTable) -> Vec<Edit> {
        let (mut units, complete) =
            self.split_units(0, &table.context_split_suffixes, &table.tail_suffixes);
        units.retain(|unit| {
            !self.has_known_stem(unit) || self.is_city_before_division(unit, table)
        });
        let unit_edit = self.unit_edit(&units, 0, table).filter(|_| complete);
        if unit_edit.is_some() {
            return unit_edit.into_iter().collect();
        }
        self.unlisted_place_edits()
    }

    fn is_unlisted_token(&self, at: usize) -> bool {
        let item = &self.source[at];
        let length = item.token.surface.chars().count();
        (MIN_UNIT_CHARS..=MAX_UNIT_CHARS).contains(&length)
            && !self.dictionary.has_compound_key(&item.token.surface)
            && !self.dictionary.has_compound_key(&item.token.lemma_kana)
    }

    fn merged_token_edit(&self, at: usize) -> Edit {
        let item = &self.source[at];
        let mut token = Token::new(&item.token.surface, PLACE_POS, &item.token.surface);
        token.mark.place_unit = Some(unit_mark(&item.token.surface.chars().collect::<Vec<_>>()));
        let with = vec![NormalizedToken { token, source_range: item.source_range.clone() }];
        Edit::Replace { tokens: at..at + 1, with }
    }

    fn unlisted_run_edit(&self, from: usize) -> Option<Edit> {
        let surface: String = self.chars[from..].iter().collect();
        let length = self.chars.len();
        let unlisted = (MIN_UNIT_CHARS..=MAX_UNIT_CHARS).contains(&(length - from))
            && !self.dictionary.has_compound_key(&surface);
        unlisted.then(|| {
            let first = self.token_containing(from);
            let source_range = self.byte_start(from)..self.byte_start(length);
            let mut token = Token::new(&surface, PLACE_POS, &surface);
            token.mark.place_unit = Some(unit_mark(&self.chars[from..]));
            let head = (self.bounds[first] < from).then(|| self.division_token(self.bounds[first]..from));
            let with = head.into_iter().chain([NormalizedToken { token, source_range }]).collect();
            Edit::Replace { tokens: self.tokens.start + first..self.tokens.end, with }
        })
    }

    fn unlisted_place_edits(&self) -> Vec<Edit> {
        (self.tokens.start..self.tokens.end)
            .filter(|&at| self.source[at].token.is(pos::NOUN_PROPER_PLACE) && self.is_unlisted_token(at))
            .map(|at| self.merged_token_edit(at))
            .collect()
    }

    fn edits(&self, table: &PlaceTable, signals: LineSignals) -> Vec<Edit> {
        let LineSignals { line_anchored, korean_context } = signals;
        let capital = follows_capital(self.source, self.tokens.start, table);
        let division = capital.map_or(0, |_| self.capital_division_len(table));
        let anchor_end = capital
            .map(|_| division)
            .or_else(|| line_anchored.then(|| self.anchor_end(table)).flatten());
        if let Some(from) = anchor_end {
            let (units, _) = self.split_units(from, &table.suffixes, &table.tail_suffixes);
            let mut edits: Vec<Edit> = self.unit_edit(&units, division, table).into_iter().collect();
            let needs_run = capital.is_some() && edits.is_empty();
            let run_edit = if needs_run { self.unlisted_run_edit(from) } else { None };
            let run_found = run_edit.is_some();
            edits.extend(run_edit);
            edits.extend(capital.filter(|_| !units.is_empty() || run_found).map(Edit::Capital));
            return edits;
        }
        if korean_context {
            let found = self.context_edits(table);
            if !found.is_empty() {
                return found;
            }
        }
        let (units, complete) = self.split_units(0, &table.suffixes, &table.tail_suffixes);
        let last_is_loose = units.last().is_some_and(|last| table.loose_suffixes.contains(&self.chars[last.end - 1]));
        let last_is_long = units.last().is_some_and(|last| last.len() >= MIN_LOOSE_LAST_UNIT_CHARS);
        let qualifies = complete
            && last_is_loose
            && (line_anchored || (last_is_long && self.follows_street_number_or_hangul()));
        if qualifies { self.unit_edit(&units, 0, table).into_iter().collect() } else { Vec::new() }
    }
}

fn capital_token(item: &NormalizedToken) -> NormalizedToken {
    NormalizedToken { token: Token { pos: pos!(PLACE_POS), ..item.token.clone() }, source_range: item.source_range.clone() }
}

fn alley_joins(
    table: &PlaceTable,
    before: &NormalizedToken,
    head: &NormalizedToken,
    item: &NormalizedToken,
) -> bool {
    let surface = item.token.surface.as_ref();
    before.token.surface.ends_with(|c: char| c.is_ascii_digit())
        && head.touches(item)
        && table.alleys.iter().any(|&(first, second)| head.token.surface.as_ref() == first && surface == second)
}

fn join_alleys(tokens: Vec<NormalizedToken>, table: &PlaceTable) -> Vec<NormalizedToken> {
    if !tokens.windows(3).any(|triple| alley_joins(table, &triple[0], &triple[1], &triple[2])) {
        return tokens;
    }
    let mut result: Vec<NormalizedToken> = Vec::with_capacity(tokens.len());
    for item in tokens {
        let joined = result
            .last()
            .filter(|head| result.len() >= 2 && alley_joins(table, &result[result.len() - 2], head, &item));
        let Some(head) = joined else {
            result.push(item);
            continue;
        };
        let surface = format!("{}{}", head.token.surface, item.token.surface);
        let source_range = head.source_range.start..item.source_range.end;
        let token = Token::new(&surface, ALLEY_POS, &surface);
        result.pop();
        result.push(NormalizedToken { token, source_range });
    }
    result
}

#[derive(Clone, Copy)]
struct LineSignals {
    line_anchored: bool,
    korean_context: bool,
}

impl LineSignals {
    fn read(tokens: &[NormalizedToken], table: &PlaceTable) -> Self {
        let line = concatenated_surfaces(tokens.iter().map(|item| &item.token));
        let has_tail =
            tokens.iter().any(|item| item.token.surface.contains(table.anchor_tails.as_slice()));
        let line_anchored = has_tail && table.anchors.iter().any(|anchor| line.contains(anchor));
        let korean_context =
            line_anchored || table.contexts.iter().any(|context| line.contains(context));
        Self { line_anchored, korean_context }
    }
}

fn is_capital_by_follower(tokens: &[NormalizedToken], index: usize, table: &PlaceTable) -> bool {
    tokens.get(index + 1).is_some_and(|next| {
        tokens[index].touches(next)
            && table.capital_follows.iter().any(|follow| next.token.surface.starts_with(follow))
    })
}

fn retag_capitals(
    tokens: &mut [NormalizedToken],
    table: &PlaceTable,
    signals: &mut Option<LineSignals>,
) {
    for index in 0..tokens.len() {
        let is_capital = table.capitals.contains(&tokens[index].token.surface.as_ref());
        if is_capital
            && (is_capital_by_follower(tokens, index, table)
                || signals.get_or_insert_with(|| LineSignals::read(tokens, table)).korean_context)
        {
            tokens[index] = capital_token(&tokens[index]);
        }
    }
}

pub fn merge_korean_places(tokens: Vec<NormalizedToken>, dictionary: &Dictionary) -> Vec<NormalizedToken> {
    let table = TABLE.get();
    let tokens = join_alleys(tokens, table);
    let mut signals = None;
    let mut edits: Vec<Edit> = Vec::new();
    for run in kanji_runs(&tokens, table, dictionary) {
        let signals = *signals.get_or_insert_with(|| LineSignals::read(&tokens, table));
        edits.extend(run.edits(table, signals));
    }
    if edits.is_empty() {
        let mut tokens = tokens;
        retag_capitals(&mut tokens, table, &mut signals);
        return tokens;
    }
    edits.sort_by_key(Edit::start);
    let mut result = Vec::with_capacity(tokens.len());
    let mut cursor = 0;
    for edit in edits {
        result.extend_from_slice(&tokens[cursor..edit.start()]);
        match edit {
            Edit::Replace { tokens: replaced, with } => {
                result.extend(with);
                cursor = replaced.end;
            }
            Edit::Capital(index) => {
                result.push(capital_token(&tokens[index]));
                cursor = index + 1;
            }
        }
    }
    result.extend_from_slice(&tokens[cursor..]);
    retag_capitals(&mut result, table, &mut signals);
    result
}
