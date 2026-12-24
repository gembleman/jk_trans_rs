use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};
use std::sync::OnceLock;

use jk_trans_text::char_set::CharSet;
use jk_trans_rules_ir::text_ir::fixed::{RowIR as StaticRow, TextTableIR};
use jk_trans_rules_ir::text_ir::{
    AtomIR, AtomKindIR, Direction, ElementIR, LookIR, ResultPartIR, TableRoleIR, WindowIR, fixed_chars,
};

use crate::rewrite::{RewriteLog, RowSite, text_rule_kind};
use crate::transfer::text_ir_static::TEXT_TABLES;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/text_tables.rs"));

struct TopTable {
    kind: &'static str,
    gate: &'static [&'static str],
}

struct CompiledTable {
    top: Option<TopTable>,
    rows_by_first: Vec<(char, Vec<&'static StaticRow>)>,
    rows_of_any_first: Vec<&'static StaticRow>,
    starts: Option<CharSet>,
}

static COMPILED: OnceLock<Vec<CompiledTable>> = OnceLock::new();

fn compile(table: &'static TextTableIR) -> CompiledTable {
    let top = match table.role {
        TableRoleIR::Top { log_kind, gate } => {
            let kind = text_rule_kind(log_kind)
                .unwrap_or_else(|| panic!("log kind `{log_kind}` of text table `{}` is not registered", table.id));
            Some(TopTable { kind, gate })
        }
        TableRoleIR::Part => None,
    };
    let firsts: Vec<Option<Vec<char>>> = table.rows.iter().map(StaticRow::first_chars).collect();
    let rows_where = |fits: &dyn Fn(&Option<Vec<char>>) -> bool| -> Vec<&'static StaticRow> {
        table.rows.iter().zip(&firsts).filter(|(_, first)| fits(first)).map(|(row, _)| row).collect()
    };
    let known: BTreeSet<char> = firsts.iter().flatten().flatten().copied().collect();
    let rows_by_first = known
        .iter()
        .map(|character| (*character, rows_where(&|first| first.as_ref().is_none_or(|chars| chars.contains(character)))))
        .collect();
    let rows_of_any_first = rows_where(&|first| first.is_none());
    let starts = rows_of_any_first.is_empty().then(|| known.into_iter().collect());
    CompiledTable { top, rows_by_first, rows_of_any_first, starts }
}

fn compiled() -> &'static [CompiledTable] {
    COMPILED.get_or_init(|| {
        let tables: &'static [TextTableIR] = &TEXT_TABLES;
        tables.iter().map(compile).collect()
    })
}

fn take_atom(atom: &AtomIR, text: &str, at: usize) -> Option<usize> {
    match atom.kind {
        AtomKindIR::Text(literal) => text[at..].starts_with(literal).then(|| at + literal.len()),
        AtomKindIR::Set(set) => {
            let most = atom.repeat.max.map_or(usize::MAX, usize::from);
            let mut end = at;
            let mut count = 0usize;
            for character in text[at..].chars() {
                if count == most || !set.contains(character) {
                    break;
                }
                end += character.len_utf8();
                count += 1;
            }
            (count >= usize::from(atom.repeat.min)).then_some(end)
        }
        AtomKindIR::Call(_) => None,
    }
}

fn char_start_before(text: &str, at: usize, count: usize) -> Option<usize> {
    match count {
        0 => Some(at),
        _ => text[..at].char_indices().rev().nth(count - 1).map(|(index, _)| index),
    }
}

struct Blocked {
    table: usize,
    at: usize,
}

type Step<T> = Result<T, Blocked>;

struct RowHit {
    row: &'static StaticRow,
    end: usize,
    calls: Vec<CallHit>,
}

struct CallHit {
    table: usize,
    hit: RowHit,
}

impl RowHit {
    fn render(&self, out: &mut String) {
        for part in self.row.result {
            match part {
                ResultPartIR::Text(literal) => out.push_str(literal),
                ResultPartIR::Call(table) => {
                    if let Some(call) = self.calls.iter().find(|call| call.table == *table) {
                        call.hit.render(out);
                    }
                }
            }
        }
    }
}

struct Scan<'t> {
    tables: &'static [CompiledTable],
    text: &'t str,
    known: HashMap<(usize, usize), Option<usize>>,
}

impl Scan<'_> {
    fn known_call(&self, table: usize, at: usize) -> Step<Option<usize>> {
        match self.known.get(&(table, at)) {
            Some(end) => Ok(*end),
            None => Err(Blocked { table, at }),
        }
    }

    fn take_atoms(&self, atoms: &[AtomIR], from: usize) -> Step<Option<usize>> {
        let mut at = from;
        for atom in atoms {
            let next = match atom.kind {
                AtomKindIR::Call(table) => self.known_call(table, at)?,
                AtomKindIR::Text(_) | AtomKindIR::Set(_) => take_atom(atom, self.text, at),
            };
            match next {
                Some(end) => at = end,
                None if atom.is_optional() => {}
                None => return Ok(None),
            }
        }
        Ok(Some(at))
    }

    fn look_behind(&self, atoms: &[AtomIR], window: WindowIR, at: usize) -> Step<bool> {
        let Some(width) = fixed_chars(atoms) else { return Ok(false) };
        for gap in window.min..=window.max {
            let gap = usize::from(gap);
            let end = char_start_before(self.text, at, gap);
            let start = char_start_before(self.text, at, gap + width);
            let (Some(end), Some(start)) = (end, start) else { continue };
            if self.take_atoms(atoms, start)? == Some(end) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn peek_holds(&self, direction: Direction, atoms: &[AtomIR], at: usize) -> Step<bool> {
        match direction {
            Direction::Ahead => Ok(self.take_atoms(atoms, at)?.is_some()),
            Direction::Behind(window) => self.look_behind(atoms, window, at),
        }
    }

    fn all_hold(&self, looks: &[LookIR], at: usize) -> Step<bool> {
        for look in looks {
            if !self.look_holds(look, at)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn look_holds(&self, look: &LookIR, at: usize) -> Step<bool> {
        match look {
            LookIR::Peek { negated, direction, atoms } => Ok(self.peek_holds(*direction, atoms, at)? != *negated),
            LookIR::Cond { negated, cond } => {
                for alt in cond.alts {
                    if self.all_hold(alt, at)? {
                        return Ok(!*negated);
                    }
                }
                Ok(*negated)
            }
        }
    }

    fn leading_takes_fit(&self, row: &StaticRow, start: usize) -> bool {
        row.elements
            .iter()
            .filter_map(|element| match element {
                ElementIR::Take(atom) => Some(atom),
                ElementIR::Look(_) => None,
            })
            .take_while(|atom| atom.call_table().is_none())
            .try_fold(start, |at, atom| take_atom(atom, self.text, at))
            .is_some()
    }

    fn match_row(&self, row: &'static StaticRow, start: usize) -> Step<Option<RowHit>> {
        let mut at = start;
        let mut calls = Vec::new();
        for element in row.elements {
            match element {
                ElementIR::Take(atom) => match atom.kind {
                    AtomKindIR::Call(table) => match self.first_hit(table, at)? {
                        Some(hit) => {
                            at = hit.end;
                            calls.push(CallHit { table, hit });
                        }
                        None if atom.is_optional() => {}
                        None => return Ok(None),
                    },
                    AtomKindIR::Text(_) | AtomKindIR::Set(_) => match take_atom(atom, self.text, at) {
                        Some(end) => at = end,
                        None => return Ok(None),
                    },
                },
                ElementIR::Look(look) => {
                    if !self.look_holds(look, at)? {
                        return Ok(None);
                    }
                }
            }
        }
        Ok((at > start).then_some(RowHit { row, end: at, calls }))
    }

    fn first_hit(&self, table: usize, at: usize) -> Step<Option<RowHit>> {
        let Some(first) = self.text[at..].chars().next() else { return Ok(None) };
        for row in self.tables[table].rows_starting_with(first) {
            if self.leading_takes_fit(row, at)
                && let Some(hit) = self.match_row(row, at)?
            {
                return Ok(Some(hit));
            }
        }
        Ok(None)
    }

    fn fill(&mut self, table: usize, at: usize) {
        let mut pending = vec![(table, at)];
        while let Some(&(current, position)) = pending.last() {
            match self.first_hit(current, position) {
                Ok(hit) => {
                    self.known.insert((current, position), hit.map(|found| found.end));
                    pending.pop();
                }
                Err(blocked) => pending.push((blocked.table, blocked.at)),
            }
        }
    }

    fn resolve(&mut self, table: usize, at: usize) -> Option<RowHit> {
        loop {
            match self.first_hit(table, at) {
                Ok(hit) => return hit,
                Err(blocked) => self.fill(blocked.table, blocked.at),
            }
        }
    }
}

impl CompiledTable {
    fn rows_starting_with(&self, first: char) -> &[&'static StaticRow] {
        match self.rows_by_first.binary_search_by_key(&first, |(character, _)| *character) {
            Ok(at) => &self.rows_by_first[at].1,
            Err(_) => &self.rows_of_any_first,
        }
    }

    fn next_start(&self, text: &str, from: usize) -> Option<usize> {
        match &self.starts {
            Some(starts) => {
                text[from..].find(|character: char| starts.contains(character)).map(|offset| from + offset)
            }
            None => (from < text.len()).then_some(from),
        }
    }
}

fn apply_table<'a>(index: usize, text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    let tables = compiled();
    let table = &tables[index];
    let gated = |top: &&TopTable| top.gate.iter().any(|literal| text.contains(literal));
    let Some(top) = table.top.as_ref().filter(gated) else {
        return text;
    };
    let mut scan = Scan { tables, text: &text, known: HashMap::new() };
    let mut output: Option<String> = None;
    let mut copied = 0usize;
    let mut at = 0usize;
    while let Some(start) = table.next_start(&text, at) {
        let first = text[start..].chars().next().unwrap_or_default();
        let Some(hit) = scan.resolve(index, start) else {
            at = start + first.len_utf8();
            continue;
        };
        let built = output.get_or_insert_with(|| String::with_capacity(text.len()));
        built.push_str(&text[copied..start]);
        let from = built.len();
        hit.render(built);
        let site = RowSite { file: hit.row.origin.file, line: hit.row.origin.line };
        log.record_row(site, top.kind, from, from + (hit.end - start), built.len() - from);
        copied = hit.end;
        at = hit.end;
    }
    match output {
        Some(mut built) => {
            built.push_str(&text[copied..]);
            Cow::Owned(built)
        }
        None => text,
    }
}

pub fn apply<'a>(table: TopTextTable, text: Cow<'a, str>, log: &mut RewriteLog) -> Cow<'a, str> {
    apply_table(table.0, text, log)
}
