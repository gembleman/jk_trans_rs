use std::borrow::Cow;
use std::sync::OnceLock;

use aho_corasick::{AhoCorasick, MatchKind};

use crate::char_set::CharSet;
use crate::fast_hash::HashSet;
use crate::rewrite::RewriteLog;
use crate::table_schema::{KYUJITAI, KYUJITAI_FOLD, KYUJITAI_KEEP, Row};

const KYUJITAI_KIND: &str = "kyujitai";
const KYUJITAI_MATCHER: &str = "kyujitai_keep·kyujitai_fold";
const KYUJITAI_COLUMN: usize = 0;
const SHINJITAI_COLUMN: usize = 1;
const INPUT_COLUMN: usize = 2;
const INPUT_NATIVE: &str = "native";
const INPUT_FOLD: &str = "fold";
const INPUT_REASON: &str = "must be native or fold";
const EQUAL_LENGTH_REASON: &str = "UTF-8 byte length must equal that of the kyujitai";
const DUPLICATE_KYUJITAI_REASON: &str = "the same kyujitai appears earlier";
const CHAIN_REASON: &str = "the shinjitai is also the kyujitai of another pair (folding must finish in one pass)";
const SURFACE_COLUMN: usize = 0;
const SURFACE_MIN_CHARS: usize = 2;
const KEEP_SURFACE_REASON: &str = "must be 2 or more characters including a kyujitai";
const FOLD_SURFACE_REASON: &str = "must be 2 or more characters including a native kyujitai";
const DUPLICATE_SURFACE_REASON: &str = "cannot be listed in both the keep table and the fold table";

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputFold {
    Fold,
    Native,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FoldScope {
    EveryPair,
    NonNative,
}

struct Pair {
    kyujitai: char,
    shinjitai: char,
    input: InputFold,
}

struct Pairs {
    sorted: Vec<Pair>,
    held: CharSet,
}

struct InputMatcher {
    surfaces: AhoCorasick,
    kept: usize,
}

static PAIRS: OnceLock<Result<Pairs, String>> = OnceLock::new();
static MATCHER: OnceLock<Result<InputMatcher, String>> = OnceLock::new();

fn loaded_pairs() -> &'static Result<Pairs, String> {
    PAIRS.get_or_init(Pairs::load)
}

fn pairs() -> &'static Pairs {
    loaded_pairs().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn loaded_matcher() -> &'static Result<InputMatcher, String> {
    MATCHER.get_or_init(|| InputMatcher::load(loaded_pairs().as_ref().map_err(Clone::clone)?))
}

fn matcher() -> &'static InputMatcher {
    loaded_matcher().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

pub fn check() -> Result<(), String> {
    loaded_pairs().as_ref().map_err(Clone::clone)?;
    loaded_matcher().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn single_char(row: &Row<'_>, column: usize) -> Result<char, String> {
    let mut characters = row.cell(column).chars();
    match (characters.next(), characters.next()) {
        (Some(character), None) => Ok(character),
        _ => Err(row.cell_error(column, "must be a single character")),
    }
}

fn input_fold(row: &Row<'_>) -> Result<InputFold, String> {
    match row.cell(INPUT_COLUMN) {
        INPUT_NATIVE => Ok(InputFold::Native),
        INPUT_FOLD => Ok(InputFold::Fold),
        _ => Err(row.cell_error(INPUT_COLUMN, INPUT_REASON)),
    }
}

impl Pairs {
    fn load() -> Result<Self, String> {
        let rows = KYUJITAI.rows(KYUJITAI.text())?;
        let mut pairs = Vec::with_capacity(rows.len());
        let mut kyujitai_characters: HashSet<char> = HashSet::default();
        for row in &rows {
            let pair = Pair {
                kyujitai: single_char(row, KYUJITAI_COLUMN)?,
                shinjitai: single_char(row, SHINJITAI_COLUMN)?,
                input: input_fold(row)?,
            };
            if pair.kyujitai.len_utf8() != pair.shinjitai.len_utf8() {
                return Err(row.cell_error(SHINJITAI_COLUMN, EQUAL_LENGTH_REASON));
            }
            if !kyujitai_characters.insert(pair.kyujitai) {
                return Err(row.cell_error(KYUJITAI_COLUMN, DUPLICATE_KYUJITAI_REASON));
            }
            pairs.push(pair);
        }
        for (row, pair) in rows.iter().zip(&pairs) {
            if kyujitai_characters.contains(&pair.shinjitai) {
                return Err(row.cell_error(SHINJITAI_COLUMN, CHAIN_REASON));
            }
        }
        pairs.sort_unstable_by_key(|pair| pair.kyujitai);
        let held = pairs.iter().map(|pair| pair.kyujitai).collect();
        Ok(Self { sorted: pairs, held })
    }

    fn find(&self, character: char) -> Option<&Pair> {
        if !self.held.contains(character) {
            return None;
        }
        let index = self.sorted.binary_search_by_key(&character, |pair| pair.kyujitai).ok()?;
        Some(&self.sorted[index])
    }

    fn folded(&self, character: char, scope: FoldScope) -> Option<char> {
        let pair = self.find(character)?;
        (scope == FoldScope::EveryPair || pair.input == InputFold::Fold).then_some(pair.shinjitai)
    }

    fn has_kyujitai(&self, text: &str) -> bool {
        text.chars().any(|character| self.held.contains(character))
    }

    fn has_native(&self, text: &str) -> bool {
        let is_native = |pair: &Pair| pair.input == InputFold::Native;
        text.chars().any(|character| self.find(character).is_some_and(is_native))
    }

    fn push_folded(
        &self,
        result: &mut String,
        segment: &str,
        scope: FoldScope,
        mut log: Option<&mut RewriteLog>,
    ) {
        for character in segment.chars() {
            let Some(modern) = self.folded(character, scope) else {
                result.push(character);
                continue;
            };
            let start = result.len();
            result.push(modern);
            if let Some(log) = log.as_deref_mut() {
                log.record(KYUJITAI_KIND, start, start + character.len_utf8(), modern.len_utf8());
            }
        }
    }
}

struct SurfaceRule {
    reason: &'static str,
    accepts: fn(&Pairs, &str) -> bool,
}

const KEEP_RULE: SurfaceRule =
    SurfaceRule { reason: KEEP_SURFACE_REASON, accepts: Pairs::has_kyujitai };
const FOLD_RULE: SurfaceRule =
    SurfaceRule { reason: FOLD_SURFACE_REASON, accepts: Pairs::has_native };

#[derive(Default)]
struct SurfaceList<'a> {
    seen: HashSet<&'a str>,
    patterns: Vec<&'a str>,
}

impl<'a> SurfaceList<'a> {
    fn push_rows(
        &mut self,
        rows: &[Row<'a>],
        rule: &SurfaceRule,
        pairs: &Pairs,
    ) -> Result<(), String> {
        for row in rows {
            let surface = row.cell(SURFACE_COLUMN);
            if surface.chars().count() < SURFACE_MIN_CHARS || !(rule.accepts)(pairs, surface) {
                return Err(row.cell_error(SURFACE_COLUMN, rule.reason));
            }
            if !self.seen.insert(surface) {
                return Err(row.cell_error(SURFACE_COLUMN, DUPLICATE_SURFACE_REASON));
            }
            self.patterns.push(surface);
        }
        Ok(())
    }
}

impl InputMatcher {
    fn load(pairs: &Pairs) -> Result<Self, String> {
        let keep_rows = KYUJITAI_KEEP.rows(KYUJITAI_KEEP.text())?;
        let fold_rows = KYUJITAI_FOLD.rows(KYUJITAI_FOLD.text())?;
        let mut list = SurfaceList::default();
        list.push_rows(&keep_rows, &KEEP_RULE, pairs)?;
        list.push_rows(&fold_rows, &FOLD_RULE, pairs)?;
        let surfaces = AhoCorasick::builder()
            .match_kind(MatchKind::LeftmostLongest)
            .build(list.patterns)
            .map_err(|error| format!("{KYUJITAI_MATCHER}: could not build the automaton: {error}"))?;
        Ok(Self { surfaces, kept: keep_rows.len() })
    }

    fn keeps(&self, pattern: usize) -> bool {
        pattern < self.kept
    }
}

pub fn modernize<'a>(text: Cow<'a, str>, mut log: Option<&mut RewriteLog>) -> Cow<'a, str> {
    let pairs = pairs();
    if !pairs.has_kyujitai(&text) {
        return text;
    }
    let matcher = matcher();
    let mut result = String::with_capacity(text.len());
    let mut copied = 0;
    for found in matcher.surfaces.find_iter(&*text) {
        let between = &text[copied..found.start()];
        pairs.push_folded(&mut result, between, FoldScope::NonNative, log.as_deref_mut());
        let surface = &text[found.range()];
        if matcher.keeps(found.pattern().as_usize()) {
            result.push_str(surface);
        } else {
            pairs.push_folded(&mut result, surface, FoldScope::EveryPair, log.as_deref_mut());
        }
        copied = found.end();
    }
    pairs.push_folded(&mut result, &text[copied..], FoldScope::NonNative, log);
    if result == *text { text } else { Cow::Owned(result) }
}

pub fn fold_key(text: Cow<'_, str>) -> Cow<'_, str> {
    let pairs = pairs();
    if !pairs.has_kyujitai(&text) {
        return text;
    }
    let mut result = String::with_capacity(text.len());
    pairs.push_folded(&mut result, &text, FoldScope::EveryPair, None);
    Cow::Owned(result)
}
