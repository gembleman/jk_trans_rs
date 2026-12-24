use crate::act_ast::{
    ActExpr, ActionHead, ActionSyntax, ArgFault, BlankArg, BlankShape, BlankTarget, DollarSite,
    EditBody, EditItem, HeadWord, LexFailure, NamedCandidate, OrderOperands, ParsedAction,
    ReferenceSite, SelfKind, SelfSuffix, SiteCut, SliceFault, SliceSite, SplitPiece, SuffixCut,
    TextIssue, TextSpan, ValueExpr,
};
use crate::act_view::{
    CLOSE_PAREN, DOLLAR, Lexed, OPEN_PAREN, Run, ViewMap, WORD_GAP, lex,
};
use crate::cond_parse::filter_suffix;
use crate::grammar_base::{
    Located, Parsed, RangeRule, SLICE_RULE, bound_fault, bracket_bounds, char_slice, is_name_char,
    rest,
};
use crate::rewrite_syntax::{Col, Filter};
use crate::syntax::is_ident;
use std::ops::Range;
use winnow::combinator::{delimited, opt, preceded};
use winnow::error::{ContextError, ErrMode};
use winnow::prelude::*;
use winnow::stream::{LocatingSlice, Location, Stateful, Stream};
use winnow::token::{take_till, take_while};

const ITEM_SEPARATOR: char = ',';
const SUFFIX_MARK: char = '|';

pub struct TargetRef {
    pub name: Range<usize>,
    pub index: Option<IndexCut>,
}

pub struct IndexCut {
    pub span: Range<usize>,
    pub reading: IndexReading,
}

pub type IndexReading = Result<TargetIndex, IndexFault>;

pub enum TargetIndex {
    One(usize),
    Range(Option<usize>, Option<usize>),
}

pub struct IndexFault;

pub enum TargetItem {
    Ref(TargetRef),
    Malformed(Range<usize>),
}

pub struct TargetList {
    pub items: Vec<TargetItem>,
}

impl TargetItem {
    pub(crate) fn trimmed(&self) -> Range<usize> {
        match self {
            TargetItem::Ref(target) => {
                let TargetRef { name, index } = target;
                name.start..index.as_ref().map_or(name.end, |index| index.span.end + 1)
            }
            TargetItem::Malformed(range) => range.clone(),
        }
    }
}

impl TargetList {
    pub(crate) fn is_ref_list(&self) -> bool {
        self.items.iter().all(|item| matches!(item, TargetItem::Ref(_)))
    }
}

pub(crate) fn target_list(text: &str) -> TargetList {
    let mut items = Vec::new();
    let mut start = 0;
    for raw in text.split(ITEM_SEPARATOR) {
        items.push(target_item(raw, start));
        start += raw.len() + ITEM_SEPARATOR.len_utf8();
    }
    TargetList { items }
}

fn target_item(raw: &str, raw_start: usize) -> TargetItem {
    let item = raw.trim();
    let start = raw_start + raw.len() - raw.trim_start().len();
    match ref_shape(item) {
        Some((name, index)) => {
            let name_end = start + name.len();
            let index = index.map(|inner| IndexCut {
                span: name_end + 1..name_end + 1 + inner.len(),
                reading: index_reading(inner),
            });
            TargetItem::Ref(TargetRef { name: start..name_end, index })
        }
        None => TargetItem::Malformed(start..start + item.len()),
    }
}

fn ref_shape(item: &str) -> Option<(&str, Option<&str>)> {
    match item.strip_suffix(']') {
        Some(head) => {
            let (name, inner) = head.split_once('[')?;
            is_ident(name).then_some((name, Some(inner)))
        }
        None => is_ident(item).then_some((item, None)),
    }
}

pub(crate) const INDEX_SHAPE: &str = "a bracket position has the form `[i]` or `[a:b]`, where i, a and b are unsigned integers (a < b)";
const INDEX_RULE: RangeRule = RangeRule { shape: INDEX_SHAPE, integer: INDEX_SHAPE, minus: false };

fn index_reading(inner: &str) -> IndexReading {
    match inner.split_once(':') {
        None => index_number(inner).map(TargetIndex::One),
        Some((lower, upper)) => {
            let lower = index_bound(lower)?;
            let upper = index_bound(upper)?;
            match upper {
                Some(upper) if lower.unwrap_or(0) >= upper => Err(IndexFault),
                _ => Ok(TargetIndex::Range(lower, upper)),
            }
        }
    }
}

fn index_bound(text: &str) -> Result<Option<usize>, IndexFault> {
    if text.is_empty() {
        return Ok(None);
    }
    index_number(text).map(Some)
}

fn index_number(text: &str) -> Result<usize, IndexFault> {
    bound_fault::<usize>(text, INDEX_RULE).map_err(|_| IndexFault)
}

pub(crate) const TOKEN_EDIT_KEYS: &[u8] = b"spltfkr";
pub(crate) const UNKNOWN_ACTION: &str = "unknown action";
pub(crate) const UNCLOSED_TOKEN: &str = "token has no closing parenthesis";
const TOKEN_OPEN: &str = "token(";
const MERGE_OPEN: &str = "merge(";
const BLANK_OPEN: &str = "blank(";
const COPY_OPEN: &str = "copy(";
const LEMMA_OPEN: &str = "lemma(";
const RETAG_OPEN: &str = "retag(";
const SPLIT_OPEN: &str = "split(";
const ORDER_OPEN: &str = "order(";
const SPLIT_JOIN: &str = " + ";
const ARG_SEPARATOR: &str = ",";
const WORD_SEPARATOR: &str = " ";
const FRESH_VALUE_KEY: &str = "fresh=";
pub(crate) const BLANK_MOVED: &str = "moved";
const CELL_SEPARATOR: &str = " ; ";
const CONTROL_CHARS: [char; 3] = ['\t', '\n', '\r'];
const SLICE_OPEN: char = '[';
const KEY_FIELD_LEN: usize = 2;

fn cell_input(text: &str) -> Located<'_, ()> {
    Stateful { input: LocatingSlice::new(text), state: () }
}

fn backtrack<T>() -> Parsed<T> {
    Err(ErrMode::Backtrack(ContextError::new()))
}

fn is_head_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn head_name<'a>(i: &mut Located<'a, ()>) -> Parsed<&'a str> {
    take_while(0.., is_head_char).parse_next(i)
}

fn head_word_of(name: &str) -> HeadWord {
    match name {
        "keep" => HeadWord::Keep,
        "blank" => HeadWord::Blank,
        "copy" => HeadWord::Copy,
        "lemma" => HeadWord::Lemma,
        "retag" => HeadWord::Retag,
        "token" => HeadWord::Token,
        "merge" => HeadWord::Merge,
        "split" => HeadWord::Split,
        "order" => HeadWord::Order,
        _ => HeadWord::Other,
    }
}

struct HeadRead<'a> {
    name: &'a str,
    open: bool,
}

fn head_read<'a>(i: &mut Located<'a, ()>) -> Parsed<HeadRead<'a>> {
    let name = head_name(i)?;
    let open = opt(OPEN_PAREN).parse_next(i)?.is_some();
    Ok(HeadRead { name, open })
}

fn head_from(text: &str, readable: &str, start: usize, end: usize) -> ActionHead {
    let mut input = cell_input(readable);
    input.next_slice(start);
    let Ok(read) = head_read(&mut input) else { return unknown_head() };
    let word = head_word_of(read.name);
    let open_end = input.current_token_start();
    let closed = read.open && text[open_end..end].ends_with(CLOSE_PAREN);
    let blank_target = match (word, closed) {
        (HeadWord::Blank, true) => match text[open_end..end - 1].trim() {
            "" => BlankTarget::Absent,
            BLANK_MOVED => BlankTarget::Moved,
            _ => BlankTarget::Named,
        },
        _ => BlankTarget::Absent,
    };
    ActionHead {
        word,
        open: read.open,
        closed,
        blank_prefix: read.name.starts_with("blank"),
        blank_target,
    }
}

type SliceReading = Result<(Option<i32>, Option<i32>, Range<usize>), SliceFault>;

struct NameReading {
    name: Range<usize>,
    index: Option<Range<usize>>,
    col: Option<(Col, Range<usize>)>,
    slice: Option<SliceReading>,
    filters: Vec<(Filter, Range<usize>)>,
    unknown_suffix: bool,
    used: usize,
}

fn col_name<'a>(i: &mut Located<'a, ()>) -> Parsed<Col> {
    let text = rest(i);
    let Some((col, remaining)) = Col::strip_name(text) else { return backtrack() };
    i.next_slice(text.len() - remaining.len());
    Ok(col)
}

fn slice_reading<'a>(i: &mut Located<'a, ()>) -> SliceReading {
    let start = i.current_token_start();
    let bracket = bracket_bounds::<i32>(&rest(i)[SLICE_OPEN.len_utf8()..], SLICE_RULE)
        .map_err(|fault| SliceFault {
            message: fault.message.to_string(),
            counted: fault.counted,
        })?;
    char_slice(bracket.from, bracket.to).map_err(SliceFault::plain)?;
    i.next_slice(bracket.width);
    Ok((bracket.from, bracket.to, start..start + bracket.width))
}

fn name_reading<'a>(i: &mut Located<'a, ()>) -> Parsed<NameReading> {
    let (_, name) = take_while(0.., is_name_char).with_span().parse_next(i)?;
    let index = opt(delimited('[', take_till(0.., ']'), ']').with_span()).parse_next(i)?;
    let col = opt(preceded('.', col_name.with_span())).parse_next(i)?;
    let mut reading = NameReading {
        name,
        index: index.map(|(_, span)| span),
        col,
        slice: None,
        filters: Vec::new(),
        unknown_suffix: false,
        used: i.current_token_start(),
    };
    if reading.col.is_none() {
        return Ok(reading);
    }
    if rest(i).starts_with('[') {
        let slice = slice_reading(i);
        let failed = slice.is_err();
        reading.slice = Some(slice);
        if failed {
            return Ok(reading);
        }
    }
    while let Some((filter, width)) = filter_suffix(rest(i)) {
        let start = i.current_token_start();
        i.next_slice(width);
        reading.filters.push((filter, start..start + width));
    }
    reading.unknown_suffix = rest(i).starts_with(SUFFIX_MARK);
    reading.used = i.current_token_start();
    Ok(reading)
}

pub(crate) fn edit_key_len(word: &str) -> Option<usize> {
    let bytes = word.as_bytes();
    if bytes.len() >= KEY_FIELD_LEN && TOKEN_EDIT_KEYS.contains(&bytes[0]) && bytes[1] == b'=' {
        Some(KEY_FIELD_LEN)
    } else if word == "fresh" || word == "inherit" || word == "no_orth" {
        Some(word.len())
    } else if word.starts_with(FRESH_VALUE_KEY) {
        Some(FRESH_VALUE_KEY.len())
    } else {
        None
    }
}

#[derive(Clone, Copy)]
enum Key {
    Field(u8),
    Fresh,
    FreshValue,
    Inherit,
    NoOrth,
}

fn key_in(word: &str) -> Option<(Key, usize)> {
    let len = edit_key_len(word)?;
    let key = match &word[..len] {
        "fresh" => Key::Fresh,
        "inherit" => Key::Inherit,
        "no_orth" => Key::NoOrth,
        FRESH_VALUE_KEY => Key::FreshValue,
        field => Key::Field(field.as_bytes()[0]),
    };
    Some((key, len))
}

fn edit_key(run: Run) -> Option<(Key, usize)> {
    let (key, len) = key_in(run.text)?;
    (run.syntax_prefix_len() >= len).then_some((key, len))
}

fn after_words(run: Run, open_len: usize, words: usize) -> usize {
    let mut body = run.sub(open_len..run.text.len() - 1);
    for _ in 0..words {
        body = match body.split_once(WORD_GAP) {
            Some((_, rest)) => rest,
            None => body.tail(body.text.len()),
        };
    }
    body.base
}

fn blank_inner_words(inner: &str) -> ([Option<(usize, &str)>; 3], usize) {
    let mut found = [None; 3];
    let mut count = 0;
    for word in inner.split_whitespace() {
        if count < found.len() {
            found[count] = Some((word.as_ptr() as usize - inner.as_ptr() as usize, word));
        }
        count += 1;
    }
    (found, count)
}

fn blank_words_fit(inner: &str) -> bool {
    let (found, count) = blank_inner_words(inner);
    match count {
        0 | 1 => true,
        2 => found[1].is_some_and(|(_, word)| word == BLANK_MOVED),
        _ => false,
    }
}

fn blank_source_in(inner: &str) -> Option<(usize, usize)> {
    let (found, count) = blank_inner_words(inner);
    let (at, word) = found[0]?;
    let is_source = count != 1 || word != BLANK_MOVED;
    is_source.then_some((at, at + word.len()))
}

fn unknown_head() -> ActionHead {
    ActionHead {
        word: HeadWord::Other,
        open: false,
        closed: false,
        blank_prefix: false,
        blank_target: BlankTarget::Absent,
    }
}

struct RawCell<'t> {
    text: &'t str,
    base: usize,
    end: usize,
}

struct Cell<'t> {
    raw: RawCell<'t>,
    view: ViewMap,
}

struct Parts {
    head: ActionHead,
    action: Result<ActExpr, &'static str>,
    dollars: Vec<DollarSite>,
    references: Vec<ReferenceSite>,
}

fn dollar_site(at: usize, head: Run) -> DollarSite {
    let after = at + DOLLAR.len_utf8();
    let mut input = cell_input(head.text);
    let reading = name_reading(&mut input).unwrap_or_else(|_| NameReading {
        name: 0..0,
        index: None,
        col: None,
        slice: None,
        filters: Vec::new(),
        unknown_suffix: false,
        used: 0,
    });
    let absolute = |range: Range<usize>| TextSpan::of(after + range.start, after + range.end);
    let named = reading.col.map(|(col, span)| NamedCandidate {
        col: (col, absolute(span)),
        slice: reading.slice.map_or(Ok(None), |slice| {
            slice.map(|(from, to, _)| Some(SliceSite { from, to }))
        }),
        filters: reading
            .filters
            .into_iter()
            .map(|(filter, span)| (filter, absolute(span)))
            .collect(),
        unknown_suffix: reading.unknown_suffix,
        used: reading.used as u32,
    });
    let self_marker = match head.text.as_bytes().first() {
        Some(b's') => Some(SelfKind::Surface),
        Some(b'k') => Some(SelfKind::Kana),
        _ => None,
    };
    let self_suffix = self_marker.and_then(|_| {
        let after_marker = head.text.get(1..)?;
        match filter_suffix(after_marker) {
            Some((filter, width)) => {
                Some(SelfSuffix::Filter(SuffixCut { filter, word: absolute(2..1 + width) }))
            }
            None => after_marker.starts_with(SUFFIX_MARK).then_some(SelfSuffix::Unknown),
        }
    });
    DollarSite {
        at: at as u32,
        name: absolute(reading.name),
        index: reading.index.map(absolute),
        named,
        self_marker,
        self_suffix,
    }
}

fn site_in(run: Run, at: usize) -> DollarSite {
    dollar_site(run.base + at, run.tail(at + DOLLAR.len_utf8()).syntax_head())
}

fn comma_args(inner: Option<Run>) -> Vec<Run> {
    inner.map_or_else(Vec::new, |inner| inner.split(ARG_SEPARATOR))
}

fn value_of(run: Run) -> ValueExpr {
    let sites = run
        .dollars()
        .into_iter()
        .map(|at| {
            let site = site_in(run, at);
            let named_end = site
                .named
                .as_ref()
                .map(|named| (at + DOLLAR.len_utf8()) as u32 + named.used);
            SiteCut { site, at: at as u32, named_end }
        })
        .collect();
    ValueExpr { span: run.span(), sites, form: run.form_cut() }
}

fn values_of(inner: Option<Run>) -> Vec<ValueExpr> {
    comma_args(inner).into_iter().map(value_of).collect()
}

fn blank_arg(arg: Run) -> BlankArg {
    let shape = if arg.is(BLANK_MOVED) {
        BlankShape::Moved
    } else {
        match arg.split_once(WORD_GAP) {
            Some((place, rest)) if rest.is(BLANK_MOVED) => {
                BlankShape::Named { place: place.span(), moved: true }
            }
            Some(_) => BlankShape::Malformed,
            None => BlankShape::Named { place: arg.span(), moved: false },
        }
    };
    BlankArg { span: arg.span(), shape }
}

fn edit_item(word: Run) -> Option<EditItem> {
    let (key, _) = edit_key(word)?;
    let span = word.span();
    Some(match key {
        Key::Field(letter) => {
            EditItem::Field { key: letter, span, value: value_of(word.tail(KEY_FIELD_LEN)) }
        }
        Key::FreshValue => {
            EditItem::Fresh { span, value: Some(word.tail(FRESH_VALUE_KEY.len()).span()) }
        }
        Key::Fresh => EditItem::Fresh { span, value: None },
        Key::Inherit => EditItem::Inherit(span),
        Key::NoOrth => EditItem::NoOrth(span),
    })
}

fn edit_body(body: Run) -> EditBody {
    let items = body
        .split(WORD_SEPARATOR)
        .into_iter()
        .enumerate()
        .map(|(position, word)| {
            edit_item(word).ok_or(if position == 0 {
                ArgFault::NotKeyFirst(body.span())
            } else {
                ArgFault::LooseWord(word.span())
            })
        })
        .collect();
    EditBody { span: body.span(), items }
}

fn split_piece(piece: Run) -> SplitPiece {
    match piece.call(TOKEN_OPEN) {
        Some(body) => SplitPiece::Token(edit_body(body)),
        None => SplitPiece::NotToken(piece.span()),
    }
}

fn action_of(run: Run, head: &ActionHead) -> Result<ActExpr, &'static str> {
    match head.word {
        HeadWord::Keep if run.is("keep") => Ok(ActExpr::Keep),
        HeadWord::Blank if !head.open && run.is("blank") => Ok(ActExpr::Blank(Vec::new())),
        HeadWord::Blank if head.open => Ok(ActExpr::Blank(
            comma_args(run.call(BLANK_OPEN)).into_iter().map(blank_arg).collect(),
        )),
        HeadWord::Lemma if head.open => Ok(ActExpr::Lemma { args: values_of(run.call(LEMMA_OPEN)) }),
        HeadWord::Retag if head.open => Ok(ActExpr::Retag { args: values_of(run.call(RETAG_OPEN)) }),
        HeadWord::Copy => {
            let inner = run.call(COPY_OPEN).ok_or(UNKNOWN_ACTION)?;
            Ok(match inner.split_once(WORD_GAP) {
                Some((place, rest)) => {
                    ActExpr::Copy { source: place.span(), edit: Some(edit_body(rest)) }
                }
                None => ActExpr::Copy { source: inner.span(), edit: None },
            })
        }
        HeadWord::Token if head.open => {
            let inner = run.call(TOKEN_OPEN).ok_or(UNCLOSED_TOKEN)?;
            Ok(ActExpr::Token(edit_body(inner)))
        }
        HeadWord::Merge => {
            let inner = run.call(MERGE_OPEN).ok_or(UNKNOWN_ACTION)?;
            let based = inner.split_once(WORD_GAP).filter(|(first, _)| edit_key(*first).is_none());
            Ok(match based {
                Some((base, rest)) => {
                    ActExpr::Merge { base: Some(base.span()), edit: edit_body(rest) }
                }
                None => ActExpr::Merge { base: None, edit: edit_body(inner) },
            })
        }
        HeadWord::Split => {
            let inner = run.call(SPLIT_OPEN).ok_or(UNKNOWN_ACTION)?;
            Ok(ActExpr::Split {
                pieces: inner.split(SPLIT_JOIN).into_iter().map(split_piece).collect(),
            })
        }
        _ => Err(UNKNOWN_ACTION),
    }
}

fn fresh_masks(action: &Result<ActExpr, &'static str>) -> Vec<TextSpan> {
    let bodies: Vec<&EditBody> = match action {
        Ok(ActExpr::Token(body) | ActExpr::Merge { edit: body, .. }) => vec![body],
        Ok(ActExpr::Copy { edit, .. }) => edit.iter().collect(),
        Ok(ActExpr::Split { pieces }) => pieces
            .iter()
            .filter_map(|piece| match piece {
                SplitPiece::Token(body) => Some(body),
                SplitPiece::NotToken(_) => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    bodies
        .into_iter()
        .filter_map(|body| body.items.as_ref().ok())
        .flatten()
        .filter_map(EditItem::fresh_value)
        .collect()
}

impl<'t> RawCell<'t> {
    fn whole(&self) -> &'t str {
        &self.text[self.base..self.end]
    }

    fn span(&self) -> TextSpan {
        TextSpan::of(self.base, self.end)
    }

    fn head(&self) -> ActionHead {
        head_from(self.text, self.text, self.base, self.end)
    }

    fn lex_failure(
        &self,
        escape: Option<LexFailure>,
        unclosed: Option<usize>,
        empty_pair: Option<usize>,
    ) -> Option<LexFailure> {
        let words_misfit = self
            .whole()
            .strip_prefix(BLANK_OPEN)
            .and_then(|rest| rest.strip_suffix(CLOSE_PAREN))
            .is_some_and(|inner| !blank_words_fit(inner));
        if words_misfit {
            return Some(LexFailure::BlankWords(self.span()));
        }
        escape
            .or_else(|| unclosed.map(|at| LexFailure::UnclosedQuote { at: at as u32 }))
            .or_else(|| empty_pair.map(|at| LexFailure::EmptyQuotes { at: at as u32 }))
    }

    fn raw_span(&self, part: &str) -> TextSpan {
        let start = part.as_ptr() as usize - self.text.as_ptr() as usize;
        TextSpan::of(start, start + part.len())
    }

    fn call_body(&self, open_len: usize) -> &'t str {
        self.text[self.base + open_len..self.end - 1].trim()
    }

    fn order(&self) -> Result<ActExpr, &'static str> {
        let whole = self.whole();
        let closed = whole.starts_with(ORDER_OPEN)
            && whole.ends_with(CLOSE_PAREN)
            && whole.len() > ORDER_OPEN.len();
        if !closed {
            return Err(UNKNOWN_ACTION);
        }
        let span = TextSpan::of(self.base + ORDER_OPEN.len(), self.end - 1);
        let list = target_list(&self.text[span.range()]);
        Ok(ActExpr::Order { operands: OrderOperands { span, list } })
    }

    fn references(
        &self,
        head: &ActionHead,
        run: Run,
        dollars: &[DollarSite],
    ) -> Vec<ReferenceSite> {
        let dollar_sites = |from: usize| {
            dollars.iter().enumerate().filter_map(move |(index, site)| {
                (site.at as usize >= from).then_some(ReferenceSite::Dollar(index as u32))
            })
        };
        let called = head.open && head.closed;
        let mut sites = Vec::new();
        match head.word {
            HeadWord::Copy if called => {
                let inner = self.call_body(COPY_OPEN.len());
                let (name, overrides) = inner
                    .split_once(char::is_whitespace)
                    .map_or((inner, ""), |(name, rest)| (name, rest.trim()));
                sites.push(ReferenceSite::CopySource(self.raw_span(name)));
                if !overrides.is_empty() {
                    sites.extend(dollar_sites(after_words(run, COPY_OPEN.len(), 1)));
                }
            }
            HeadWord::Merge if called => {
                let mut rest = self.call_body(MERGE_OPEN.len());
                let mut names = 0;
                while let Some((name, tail)) = rest
                    .split_once(char::is_whitespace)
                    .filter(|(first, _)| edit_key_len(first).is_none())
                {
                    sites.push(ReferenceSite::MergeBase(self.raw_span(name)));
                    names += 1;
                    rest = tail.trim();
                }
                sites.extend(dollar_sites(after_words(run, MERGE_OPEN.len(), names)));
            }
            HeadWord::Blank if called => {
                let open_end = self.base + BLANK_OPEN.len();
                let inner = &self.text[open_end..self.end - 1];
                if let Some((from, to)) = blank_source_in(inner) {
                    sites.push(ReferenceSite::BlankSource(TextSpan::of(
                        open_end + from,
                        open_end + to,
                    )));
                }
            }
            _ => sites.extend(dollar_sites(0)),
        }
        sites
    }
}

impl<'t> Cell<'t> {
    fn text_issue(&self) -> Option<TextIssue> {
        let text = self.view.text();
        if let Some(at) = text.find(CELL_SEPARATOR) {
            let span = TextSpan::of(at, at + CELL_SEPARATOR.len());
            return Some(TextIssue::Separator(self.view.raw_range(span)));
        }
        let at = text.find(CONTROL_CHARS)?;
        Some(TextIssue::Control(self.view.raw_range(TextSpan::of(at, at + 1))))
    }

    fn parts(&self, raw_head: &ActionHead) -> Parts {
        let run = Run::whole(&self.view);
        let dispatch = head_from(run.text, run.syntax_head().text, 0, run.text.len());
        if raw_head.is_order_form() {
            return Parts {
                head: dispatch,
                action: self.raw.order(),
                dollars: Vec::new(),
                references: Vec::new(),
            };
        }
        let action = action_of(run, &dispatch);
        let mut mask_scratch = Vec::new();
        let masked = run.masked(&fresh_masks(&action), &mut mask_scratch);
        let dollars: Vec<DollarSite> =
            masked.dollars().into_iter().map(|at| site_in(masked, at)).collect();
        let references = self.raw.references(raw_head, masked, &dollars);
        Parts { head: dispatch, action, dollars, references }
    }

    fn syntax(self, raw_head: &ActionHead) -> ActionSyntax {
        let parts = self.parts(raw_head);
        ActionSyntax {
            head: parts.head,
            view: self.view,
            action: parts.action,
            dollars: parts.dollars,
            references: parts.references,
        }
    }
}

pub(crate) fn parse_action(text: &str) -> ParsedAction {
    let trimmed = text.trim();
    let base = text.len() - text.trim_start().len();
    let Lexed { view, unclosed, empty_pair, bad_escape } = lex(trimmed, base);
    let escape = bad_escape.map(|error| LexFailure::BadEscape {
        at: error.range.start as u32,
        len: error.range.len() as u32,
        fault: error.fault,
    });
    let cell = Cell { raw: RawCell { text, base, end: base + trimmed.len() }, view };
    let head = cell.raw.head();
    let failure = if head.is_order_form() {
        escape.or_else(|| empty_pair.map(|at| LexFailure::EmptyQuotes { at: at as u32 }))
    } else {
        cell.raw.lex_failure(escape, unclosed, empty_pair)
    };
    match failure {
        Some(failure) => ParsedAction { head, text_issue: None, body: Err(failure) },
        None => {
            let text_issue = if head.is_order_form() { None } else { cell.text_issue() };
            ParsedAction { head, text_issue, body: Ok(cell.syntax(&head)) }
        }
    }
}
