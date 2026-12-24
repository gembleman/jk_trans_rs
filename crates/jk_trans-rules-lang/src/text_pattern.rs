use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::OnceLock;

use jk_trans_rules_ir::char_class::CharClass;
use jk_trans_rules_ir::limits::{MAX_RESULT_TARGET_REFS, MAX_TEXT_COND_HEIGHT, MAX_TEXT_COND_LOOKS, MAX_TEXT_ROW_LOOKS};
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::text_ir::{
    AtomIR, AtomKindIR, CharSetIR, CondIR, Direction, ElementIR, LookIR, RepeatIR, ResultPartIR, WindowIR, fixed_chars,
};
use jk_trans_rules_ir::value_text::{ESCAPE, QUOTE, QuoteError, QuoteFault, escape, quoted};

use crate::cond_parse::{ALWAYS_FALSE_MESSAGE, REPEATED_ALTERNATIVE_MESSAGE, REPEATED_CHECK_MESSAGE};
use crate::repeated_values::repeated_message;
use crate::unified::chain_cond_parse::{NESTING_LIMIT, NESTING_MESSAGE};
use crate::unified::hir::SourceText;
use crate::unified::lexer::{STRAY_CLOSER_MESSAGE, split_top};

const RESERVED_CAPTURE: &str = "`$name` is reserved for a later stage";
const WINDOW_SHAPE: &str = "a window is `peek back within A..=B (column)` (A at most B, 0 to 255)";
const COND_LOOKS: &str = "only peek·`%cond` are used inside a condition";
const PEEK_NESTING: &str = "peek·`%cond` cannot be placed inside a peek";
const WINDOW_RANGE: &str = "..=";
const WITHIN_WORD: &str = "within";
const CALL_MARK: char = '@';
const COND_MARK: char = '%';
const ALTERNATIVE: char = '|';
const REPEAT_SHAPE: &str = "a repeat is `+`·`*`·`?`·`{n}`·`{n,m}` (0 to 255, m at least 1, n at most m)";
const SET_SPACE: &str = "write a space inside a character set as `\\u{20}`";
const BEHIND_FIXED: &str = "peek back takes only a fixed-length sequence (no `+`·`*`·`?`·`{n,m}`)";
const BEHIND_WORD: &str = "back";
const AHEAD_WORD: &str = "peek";
const NEGATION: char = '!';
const SET_DIFFERENCE: char = '-';
const EMPTY_GATE_MESSAGE: &str = "gate needs at least one non-empty text literal";
const NAMELESS_CALL: &str = "a table name must follow `@`";
const LITERAL_REPEAT: &str = "a literal cannot take a repeat (put it on a character set `[…]`)";
const CALL_REPEAT: &str = "only `?` can be put on a table call";
const LONG_REPEAT: &str = "write `{1}`·`{1,1}` without a repeat and `{0,1}` as `?`";
const REMOVES_NOTHING: &str = "the set difference removes no character";
const LEAVES_NOTHING: &str = "no character is left in the set difference";

#[derive(Clone)]
pub(crate) struct Fault {
    pub(crate) cond: Option<String>,
    pub(crate) range: Option<Range<usize>>,
    pub(crate) message: String,
    waits: Option<String>,
}

impl Fault {
    fn at(range: Range<usize>, message: impl Into<String>) -> Self {
        Fault { cond: None, range: Some(range), message: message.into(), waits: None }
    }

    fn unplaced(message: impl Into<String>) -> Self {
        Fault { cond: None, range: None, message: message.into(), waits: None }
    }

    fn waiting(cond: &str) -> Self {
        Fault { cond: None, range: None, message: String::new(), waits: Some(cond.to_string()) }
    }

    fn reworded(self, message: &str) -> Self {
        Fault { message: message.to_string(), ..self }
    }

    fn placed(mut self, range: Range<usize>) -> Self {
        if self.cond.is_none() {
            self.range.get_or_insert(range);
        }
        self
    }

    fn inside(mut self, cond: &str) -> Self {
        if self.cond.is_none() {
            self.message = format!("condition `{cond}`: {}", self.message);
            self.cond = Some(cond.to_string());
        }
        self
    }
}

pub(crate) type Parsed<T> = Result<T, Fault>;

pub(crate) struct Cursor<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Cursor<'t> {
    pub(crate) fn new(text: &'t str) -> Self {
        Cursor { text, at: 0 }
    }

    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.at += next.len_utf8();
        Some(next)
    }

    fn since(&self, from: usize, message: impl Into<String>) -> Fault {
        Fault::at(from..self.at, message)
    }

    fn here(&self, message: impl Into<String>) -> Fault {
        Fault::at(self.at..self.at + self.peek().map_or(0, char::len_utf8), message)
    }

    fn quote_fault(&self, error: QuoteError) -> Fault {
        let error = error.shifted(self.at);
        let message = match error.fault {
            QuoteFault::Unclosed => "unclosed quote".to_string(),
            fault => fault.message(),
        };
        Fault::at(error.range, message)
    }

    fn eat(&mut self, expected: char) -> bool {
        let found = self.peek() == Some(expected);
        if found {
            self.at += expected.len_utf8();
        }
        found
    }

    pub(crate) fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    pub(crate) fn at_end(&self) -> bool {
        self.at >= self.text.len()
    }

    fn word_ahead(&self, word: &str) -> bool {
        let Some(after) = self.rest().strip_prefix(word) else { return false };
        !after.starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_')
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let found = self.word_ahead(word);
        if found {
            self.at += word.len();
        }
        found
    }

    fn identifier(&mut self) -> &'t str {
        let rest = self.rest();
        let length = rest.find(|next: char| !(next.is_ascii_alphanumeric() || next == '_')).unwrap_or(rest.len());
        self.at += length;
        &rest[..length]
    }

    fn expect(&mut self, expected: char) -> Parsed<()> {
        if self.eat(expected) { Ok(()) } else { Err(self.here(format!("expected `{expected}`: {}", self.rest()))) }
    }

    fn escape(&mut self) -> Parsed<char> {
        let (found, length) = escape(self.rest()).map_err(|error| self.quote_fault(error))?;
        self.at += length;
        Ok(found)
    }

    pub(crate) fn quoted(&mut self) -> Parsed<String> {
        if self.peek() != Some(QUOTE) {
            self.expect(QUOTE)?;
        }
        let read = quoted(self.rest()).map_err(|error| self.quote_fault(error))?;
        self.at += read.len;
        Ok(read.text.into_owned())
    }

    fn char_set(&mut self) -> Parsed<String> {
        let open = self.at;
        self.expect('[')?;
        let opened = open..self.at;
        let mut chars = String::new();
        loop {
            let from = self.at;
            let found = if self.peek() == Some(ESCAPE) {
                self.escape()?
            } else {
                match self.bump() {
                    Some(']') => break,
                    Some(space) if space.is_whitespace() => return Err(self.since(from, SET_SPACE)),
                    Some('[') => return Err(self.since(from, "`[` cannot be used inside a character set (`\\u{5B}`)")),
                    Some(plain) => plain,
                    None => return Err(Fault::at(opened, "missing `]`")),
                }
            };
            if chars.contains(found) {
                return Err(self.since(from, repeated_message(&found.to_string())));
            }
            chars.push(found);
        }
        if chars.is_empty() { Err(self.since(open, "empty character set")) } else { Ok(chars) }
    }

    fn number(&mut self) -> Parsed<u8> {
        let rest = self.rest();
        let length = rest.find(|next: char| !next.is_ascii_digit()).unwrap_or(rest.len());
        if length == 0 {
            return Err(self.here(REPEAT_SHAPE));
        }
        let from = self.at;
        self.at += length;
        rest[..length].parse::<u8>().map_err(|_| self.since(from, REPEAT_SHAPE))
    }

    fn table_call(&mut self, scope: &Scope<'_, '_>) -> Parsed<usize> {
        let mark = self.at;
        self.expect(CALL_MARK)?;
        let from = self.at;
        let name = self.identifier();
        if name.is_empty() {
            return Err(self.since(mark, NAMELESS_CALL));
        }
        scope.table(name).map_err(|message| self.since(from, message))
    }
}

pub(crate) fn gate_literals(text: &str) -> Parsed<Vec<String>> {
    let mut cursor = Cursor::new(text);
    let mut items = Vec::new();
    loop {
        cursor.skip_space();
        if cursor.at_end() {
            return if items.is_empty() { Err(Fault::unplaced(EMPTY_GATE_MESSAGE)) } else { Ok(items) };
        }
        if cursor.peek() == Some('$') {
            return Err(cursor.here(RESERVED_CAPTURE));
        }
        let from = cursor.at;
        let item = cursor.quoted()?;
        if item.is_empty() {
            return Err(cursor.since(from, EMPTY_GATE_MESSAGE));
        }
        if items.contains(&item) {
            return Err(cursor.since(from, repeated_message(&item)));
        }
        items.push(item);
    }
}

#[derive(Clone, Copy)]
struct ExpandedCond<'s> {
    cond: &'s CondIR<'s>,
    height: usize,
    looks: usize,
}

pub(crate) struct Scope<'a, 's> {
    store: Store<'s>,
    tables: &'a HashMap<String, usize>,
    conds: &'a HashMap<String, SourceText>,
    expanded: RefCell<HashMap<String, Parsed<ExpandedCond<'s>>>>,
}

impl<'a, 's> Scope<'a, 's> {
    pub(crate) fn new(
        store: Store<'s>,
        tables: &'a HashMap<String, usize>,
        conds: &'a HashMap<String, SourceText>,
    ) -> Self {
        Scope { store, tables, conds, expanded: RefCell::new(HashMap::new()) }
    }

    pub(crate) fn store(&self) -> Store<'s> {
        self.store
    }

    fn table(&self, name: &str) -> Result<usize, String> {
        self.tables.get(name).copied().ok_or_else(|| format!("unknown table `@{name}`"))
    }

    pub(crate) fn check_cond(&self, name: &str) -> Parsed<()> {
        self.cond(name).map(|_| ())
    }

    fn cond(&self, name: &str) -> Parsed<ExpandedCond<'s>> {
        let found = self.known(name, &[]);
        let Err(Fault { waits: Some(first), .. }) = found else { return found };
        let mut open = vec![first];
        while let Some(current) = open.last().cloned() {
            match self.expand(&current, &open) {
                Err(Fault { waits: Some(needed), .. }) => open.push(needed),
                built => {
                    self.expanded.borrow_mut().insert(current, built);
                    open.pop();
                }
            }
        }
        self.known(name, &[])
    }

    fn known(&self, name: &str, open: &[String]) -> Parsed<ExpandedCond<'s>> {
        if !self.conds.contains_key(name) {
            return Err(Fault::unplaced(format!("unknown condition `%{name}`")));
        }
        if let Some(found) = self.expanded.borrow().get(name) {
            return found.clone();
        }
        if open.iter().any(|opened| opened == name) {
            return Err(Fault::unplaced(format!("condition `{name}` comes back to itself")));
        }
        Err(Fault::waiting(name))
    }

    fn expand(&self, name: &str, open: &[String]) -> Parsed<ExpandedCond<'s>> {
        let built = self.alternatives(&self.conds[name].text, open);
        let (alts, shape) = built.map_err(|fault| fault.inside(name))?;
        let height = shape.height + 1;
        if height > MAX_TEXT_COND_HEIGHT {
            return Err(Fault::unplaced(too_deep_message()).inside(name));
        }
        let lists: Vec<&'s [LookIR<'s>]> = alts.iter().map(|alt| self.store.slice(alt)).collect();
        let cond = self.store.one(CondIR { name: self.store.text(name), alts: self.store.slice(&lists) });
        Ok(ExpandedCond { cond, height, looks: shape.looks })
    }

    fn alternatives(&self, body: &str, open: &[String]) -> Parsed<(Vec<Vec<LookIR<'s>>>, Expansion)> {
        let mut alts = Vec::new();
        let mut shape = Expansion::default();
        let mut meanings = HashSet::new();
        let mut alt_at = 0;
        let written_alternatives = split_top(body, &[ALTERNATIVE])
            .map_err(|stray| Fault::at(stray.at..stray.at + 1, STRAY_CLOSER_MESSAGE))?;
        for alt in written_alternatives {
            let end = alt_at + alt.len();
            let cursor = Cursor { text: &body[..end], at: alt_at };
            let site = LookSite::Cond(open);
            let mut parser = PatternParser { cursor, scope: self, shape, site, set_nesting: 0 };
            let written = match alt.trim() {
                "" => alt_at..end,
                _ => alt_at + (alt.len() - alt.trim_start().len())..alt_at + alt.trim_end().len(),
            };
            alt_at = end + ALTERNATIVE.len_utf8();
            let looks: Vec<LookIR<'s>> = parser
                .sequence(false)?
                .into_iter()
                .filter_map(|element| match element {
                    ElementIR::Look(look) => Some(look),
                    ElementIR::Take(_) => None,
                })
                .collect();
            if looks.is_empty() {
                return Err(Fault::at(written, "empty condition alternative"));
            }
            let mut meaning: Vec<(String, bool)> = looks.iter().map(look_meaning).collect();
            meaning.sort_unstable();
            if !meanings.insert(meaning) {
                return Err(Fault::at(written, REPEATED_ALTERNATIVE_MESSAGE));
            }
            shape = parser.shape;
            alts.push(looks);
        }
        Ok((alts, shape))
    }
}

fn too_deep_message() -> String {
    format!("conditions are nested too deeply (max {MAX_TEXT_COND_HEIGHT})")
}

fn look_meaning(look: &LookIR) -> (String, bool) {
    match look {
        LookIR::Peek { negated, direction, atoms } => {
            (format!("{direction:?}{}", atoms.iter().map(atom_meaning).collect::<String>()), *negated)
        }
        LookIR::Cond { negated, cond } => (format!("%{}", cond.name), *negated),
    }
}

fn atom_meaning(atom: &AtomIR) -> String {
    match atom.kind {
        AtomKindIR::Text(text) => {
            text.chars().map(|only| once_meaning(&set_meaning(&CharSetIR::Chars(&only.to_string())))).collect()
        }
        AtomKindIR::Set(set) => match atom.repeat.fixed() {
            Some(count) => once_meaning(&set_meaning(&set)).repeat(count),
            None => format!("({} {:?})", set_meaning(&set), atom.repeat),
        },
        AtomKindIR::Call(table) => format!("({CALL_MARK}{table} {:?})", atom.repeat),
    }
}

fn once_meaning(set: &str) -> String {
    format!("({set})")
}

fn set_meaning(set: &CharSetIR) -> String {
    format!("{:?}", membership_edges(set))
}

static CLASS_EDGES: [OnceLock<Vec<char>>; CharClass::ALL.len()] = [const { OnceLock::new() }; CharClass::ALL.len()];

fn membership_edges(set: &CharSetIR) -> Cow<'static, [char]> {
    match set {
        CharSetIR::Class(class) => Cow::Borrowed(CLASS_EDGES[*class as usize].get_or_init(|| class_edges(*class))),
        CharSetIR::Chars(chars) => Cow::Owned(listed_edges(chars)),
        CharSetIR::Except(kept, removed) => Cow::Owned(difference_edges(&membership_edges(kept), &membership_edges(removed))),
    }
}

fn class_edges(class: CharClass) -> Vec<char> {
    let mut inside = false;
    let crosses = |character: &char| class.contains(*character) != std::mem::replace(&mut inside, class.contains(*character));
    ('\0'..=char::MAX).filter(crosses).collect()
}

fn listed_edges(chars: &str) -> Vec<char> {
    let mut edges = Vec::new();
    for character in chars.chars().collect::<BTreeSet<char>>() {
        if edges.last() == Some(&character) {
            edges.pop();
        } else {
            edges.push(character);
        }
        edges.extend((character..=char::MAX).nth(1));
    }
    edges
}

fn difference_edges(kept: &[char], removed: &[char]) -> Vec<char> {
    let (mut in_kept, mut in_removed, mut inside) = (false, false, false);
    let mut edges: Vec<char> = Vec::new();
    for at in kept.iter().chain(removed).copied().collect::<BTreeSet<char>>() {
        in_kept ^= kept.binary_search(&at).is_ok();
        in_removed ^= removed.binary_search(&at).is_ok();
        if (in_kept && !in_removed) != inside {
            inside = !inside;
            edges.push(at);
        }
    }
    edges
}

fn idle_exclusion(kept: &CharSetIR, removed: &CharSetIR) -> Option<&'static str> {
    let before = membership_edges(kept);
    let after = difference_edges(&before, &membership_edges(removed));
    if after.is_empty() {
        return Some(LEAVES_NOTHING);
    }
    (after == *before).then_some(REMOVES_NOTHING)
}

#[derive(Default)]
struct SamePosition {
    looks: HashMap<String, bool>,
}

impl SamePosition {
    fn push(&mut self, look: &LookIR) -> Result<(), &'static str> {
        let (meaning, negated) = look_meaning(look);
        match self.looks.insert(meaning, negated) {
            None => Ok(()),
            Some(before) if before == negated => Err(REPEATED_CHECK_MESSAGE),
            Some(_) => Err(ALWAYS_FALSE_MESSAGE),
        }
    }

    fn moved(&mut self) {
        self.looks.clear();
    }
}

#[derive(Clone, Copy, Default)]
struct Expansion {
    height: usize,
    looks: usize,
}

#[derive(Clone, Copy)]
enum LookSite<'o> {
    Cond(&'o [String]),
    Row,
}

impl LookSite<'_> {
    fn limit(self) -> usize {
        match self {
            LookSite::Cond(_) => MAX_TEXT_COND_LOOKS,
            LookSite::Row => MAX_TEXT_ROW_LOOKS,
        }
    }

    fn too_many(self) -> String {
        let owner = match self {
            LookSite::Cond(_) => "",
            LookSite::Row => "row:",
        };
        format!("{owner}too many expanded peeks (max {})", self.limit())
    }
}

pub(crate) fn parse_result<'s>(scope: &Scope<'_, 's>, text: &str) -> Parsed<Vec<ResultPartIR<'s>>> {
    let mut cursor = Cursor::new(text);
    let mut parts = Vec::new();
    loop {
        cursor.skip_space();
        match cursor.peek() {
            None => return Ok(parts),
            Some('$') => return Err(cursor.here(RESERVED_CAPTURE)),
            Some(CALL_MARK) => {
                let mark = cursor.at;
                let target = cursor.table_call(scope)?;
                if references_in(&parts, target) >= MAX_RESULT_TARGET_REFS {
                    let call = &cursor.text[mark..cursor.at];
                    let message = format!(
                        "the result points to table call `{call}` too many times (max {MAX_RESULT_TARGET_REFS})"
                    );
                    return Err(cursor.since(mark, message));
                }
                parts.push(ResultPartIR::Call(target));
            }
            Some(_) => parts.push(ResultPartIR::Text(scope.store.text(&cursor.quoted()?))),
        }
    }
}

fn references_in(parts: &[ResultPartIR], target: usize) -> usize {
    parts.iter().filter(|part| matches!(part, ResultPartIR::Call(called) if *called == target)).count()
}

struct PatternParser<'t, 'p, 'a, 's, 'o> {
    cursor: Cursor<'t>,
    scope: &'p Scope<'a, 's>,
    shape: Expansion,
    site: LookSite<'o>,
    set_nesting: usize,
}

pub(crate) fn parse_pattern<'s>(scope: &Scope<'_, 's>, text: &str) -> Parsed<Vec<ElementIR<'s>>> {
    let mut parser = PatternParser {
        cursor: Cursor::new(text),
        scope,
        shape: Expansion::default(),
        site: LookSite::Row,
        set_nesting: 0,
    };
    let elements = parser.sequence(false)?;
    if elements.is_empty() { Err(Fault::unplaced("empty pattern")) } else { Ok(elements) }
}

impl<'s> PatternParser<'_, '_, '_, 's, '_> {
    fn sequence(&mut self, inside_peek: bool) -> Parsed<Vec<ElementIR<'s>>> {
        let mut elements = Vec::new();
        let mut same_position = SamePosition::default();
        loop {
            self.cursor.skip_space();
            match self.cursor.peek() {
                None => return Ok(elements),
                Some(')') if inside_peek => return Ok(elements),
                Some(')') => return Err(self.cursor.here("unmatched `)`")),
                Some(_) => {
                    let from = self.cursor.at;
                    let element = self.element(inside_peek)?;
                    match &element {
                        ElementIR::Take(_) if !inside_peek && matches!(self.site, LookSite::Cond(_)) => {
                            return Err(self.cursor.since(from, COND_LOOKS));
                        }
                        ElementIR::Take(_) => same_position.moved(),
                        ElementIR::Look(look) => {
                            same_position.push(look).map_err(|message| self.cursor.since(from, message))?
                        }
                    }
                    elements.push(element);
                }
            }
        }
    }

    fn element(&mut self, inside_peek: bool) -> Parsed<ElementIR<'s>> {
        let from = self.cursor.at;
        let negated = self.cursor.eat(NEGATION);
        let ahead = self.cursor.eat_word(AHEAD_WORD);
        let cond = !ahead && self.cursor.eat(COND_MARK);
        if inside_peek && (ahead || cond) {
            return Err(self.cursor.since(from, PEEK_NESTING));
        }
        if ahead {
            return self.peek(negated, from).map(ElementIR::Look);
        }
        if cond {
            return self.cond_ref(negated, from).map(ElementIR::Look);
        }
        if negated {
            return Err(self.cursor.since(from, "`!` is used only before `peek`·`%cond`"));
        }
        self.repeated_atom().map(ElementIR::Take)
    }

    fn cond_ref(&mut self, negated: bool, from: usize) -> Parsed<LookIR<'s>> {
        let name_from = self.cursor.at;
        let name = self.cursor.identifier();
        if name.is_empty() {
            return Err(self.cursor.since(from, "a condition name must follow `%`"));
        }
        let found = match self.site {
            LookSite::Cond(open) => self.scope.known(name, open),
            LookSite::Row => self.scope.cond(name),
        };
        let expanded = found.map_err(|fault| fault.placed(name_from..self.cursor.at))?;
        self.add_looks(1 + expanded.looks, from)?;
        self.shape.height = self.shape.height.max(expanded.height);
        Ok(LookIR::Cond { negated, cond: expanded.cond })
    }

    fn add_looks(&mut self, count: usize, from: usize) -> Parsed<()> {
        let total = self.shape.looks.saturating_add(count);
        if total > self.site.limit() {
            return Err(self.cursor.since(from, self.site.too_many()));
        }
        self.shape.looks = total;
        Ok(())
    }

    fn peek(&mut self, negated: bool, from: usize) -> Parsed<LookIR<'s>> {
        self.add_looks(1, from)?;
        self.cursor.skip_space();
        let behind = self.cursor.eat_word(BEHIND_WORD);
        let direction = if behind { Direction::Behind(self.window()?) } else { Direction::Ahead };
        self.cursor.skip_space();
        let open = self.cursor.at;
        self.cursor.expect('(')?;
        let opened = open..self.cursor.at;
        let inner = self.sequence(true)?;
        if !self.cursor.eat(')') {
            return Err(Fault::at(opened, "missing `)` of peek"));
        }
        let mut atoms = Vec::new();
        for element in inner {
            match element {
                ElementIR::Take(atom) => atoms.push(atom),
                ElementIR::Look(_) => return Err(self.cursor.since(from, PEEK_NESTING)),
            }
        }
        if atoms.is_empty() {
            return Err(self.cursor.since(from, "empty peek"));
        }
        if behind && fixed_chars(&atoms).is_none() {
            return Err(self.cursor.since(from, BEHIND_FIXED));
        }
        Ok(LookIR::Peek { negated, direction, atoms: self.scope.store.slice(&atoms) })
    }

    fn window(&mut self) -> Parsed<WindowIR> {
        self.cursor.skip_space();
        if !self.cursor.eat_word(WITHIN_WORD) {
            return Ok(WindowIR::EXACT);
        }
        self.cursor.skip_space();
        let from = self.cursor.at;
        let min = self.cursor.number().map_err(|fault| fault.reworded(WINDOW_SHAPE))?;
        for expected in WINDOW_RANGE.chars() {
            self.cursor.expect(expected).map_err(|_| self.cursor.here(WINDOW_SHAPE))?;
        }
        let max = self.cursor.number().map_err(|fault| fault.reworded(WINDOW_SHAPE))?;
        if min > max {
            return Err(self.cursor.since(from, WINDOW_SHAPE));
        }
        Ok(WindowIR { min, max })
    }

    fn repeated_atom(&mut self) -> Parsed<AtomIR<'s>> {
        let kind = self.atom_kind()?;
        let from = self.cursor.at;
        let mark = self.cursor.peek();
        let Some(repeat) = self.repeat()? else { return Ok(AtomIR { kind, repeat: RepeatIR::ONCE }) };
        let refusal = match kind {
            AtomKindIR::Text(_) => Some(LITERAL_REPEAT),
            AtomKindIR::Call(_) => (mark != Some('?')).then_some(CALL_REPEAT),
            AtomKindIR::Set(_) => {
                let has_short_form = repeat == RepeatIR::ONCE || repeat == RepeatIR::OPTIONAL;
                (mark == Some('{') && has_short_form).then_some(LONG_REPEAT)
            }
        };
        match refusal {
            Some(message) => Err(self.cursor.since(from, message)),
            None => Ok(AtomIR { kind, repeat }),
        }
    }

    fn atom_kind(&mut self) -> Parsed<AtomKindIR<'s>> {
        match self.cursor.peek() {
            Some('"') => {
                let from = self.cursor.at;
                let text = self.cursor.quoted()?;
                if text.is_empty() {
                    return Err(self.cursor.since(from, "empty consuming literal"));
                }
                Ok(AtomKindIR::Text(self.scope.store.text(&text)))
            }
            Some('$') => Err(self.cursor.here(RESERVED_CAPTURE)),
            Some(CALL_MARK) => self.cursor.table_call(self.scope).map(AtomKindIR::Call),
            _ => self.set_term().map(|(set, _)| AtomKindIR::Set(set)),
        }
    }

    fn set_expression(&mut self) -> Parsed<(CharSetIR<'s>, usize)> {
        let (mut kept, mut height) = self.set_term()?;
        loop {
            self.cursor.skip_space();
            let from = self.cursor.at;
            if !self.cursor.eat(SET_DIFFERENCE) {
                return Ok((kept, height));
            }
            let (removed, removed_height) = self.set_term()?;
            height = height.max(removed_height) + 1;
            if height > NESTING_LIMIT {
                return Err(Fault::at(from..from + SET_DIFFERENCE.len_utf8(), NESTING_MESSAGE));
            }
            if let Some(message) = idle_exclusion(&kept, &removed) {
                return Err(self.cursor.since(from, message));
            }
            kept = CharSetIR::Except(self.scope.store.one(kept), self.scope.store.one(removed));
        }
    }

    fn set_term(&mut self) -> Parsed<(CharSetIR<'s>, usize)> {
        self.cursor.skip_space();
        match self.cursor.peek() {
            Some('[') => Ok((CharSetIR::Chars(self.scope.store.text(&self.cursor.char_set()?)), 1)),
            Some('(') => {
                if self.set_nesting >= NESTING_LIMIT {
                    return Err(self.cursor.here(NESTING_MESSAGE));
                }
                self.cursor.bump();
                self.set_nesting += 1;
                let set = self.set_expression();
                self.set_nesting -= 1;
                let set = set?;
                self.cursor.skip_space();
                self.cursor.expect(')')?;
                Ok(set)
            }
            Some(first) if first.is_ascii_alphabetic() => {
                let from = self.cursor.at;
                let name = self.cursor.identifier();
                CharClass::from_name(name).map(|class| (CharSetIR::Class(class), 1)).ok_or_else(|| {
                    let message = format!("unknown character class `{name}`: {}", CharClass::names().join("·"));
                    self.cursor.since(from, message)
                })
            }
            Some(other) => Err(self.cursor.here(format!("not a pattern atom: `{other}`"))),
            None => Err(self.cursor.here("expected an atom")),
        }
    }

    fn repeat(&mut self) -> Parsed<Option<RepeatIR>> {
        let repeat = match self.cursor.peek() {
            Some('+') => RepeatIR { min: 1, max: None },
            Some('*') => RepeatIR { min: 0, max: None },
            Some('?') => RepeatIR::OPTIONAL,
            Some('{') => return self.bounded_repeat().map(Some),
            _ => return Ok(None),
        };
        self.cursor.bump();
        Ok(Some(repeat))
    }

    fn bounded_repeat(&mut self) -> Parsed<RepeatIR> {
        let from = self.cursor.at;
        self.cursor.expect('{')?;
        let min = self.cursor.number()?;
        let max = if self.cursor.eat(',') { self.cursor.number()? } else { min };
        self.cursor.expect('}')?;
        if max == 0 || min > max {
            return Err(self.cursor.since(from, REPEAT_SHAPE));
        }
        Ok(RepeatIR { min, max: Some(max) })
    }
}
