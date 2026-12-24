use super::site::{LineStarts, Site};
use super::*;
use crate::unified::hir::TextOrigin;
use jk_trans_rules_ir::value_text::{ESCAPE, content_chars};
use std::rc::Rc;

const HOLE_OPEN: char = '{';
const HOLE_CLOSE: char = '}';
const JOSA_SEPARATOR: char = '/';
const JOSA_EMPTY: &str = "-";
const JOSA_RO: &str = "으로/로";
const CALL_WORD: &str = "call";
const IF_WORD: &str = "if";
const ARM_GUARD_WORDS: [&str; 2] = ["when", "where"];

fn located_line<'a>(
    store: Store<'a>,
    file: &'a str,
    no: usize,
    (text, origin): (&str, &TextOrigin),
    starts: &Rc<LineStarts>,
) -> Parsed<Line<'a>> {
    let site = Site::new(origin.clone(), starts);
    match tokenize(text) {
        Ok(tokens) => Ok(Line::new(file, no, text, tokens, store, Some(site))),
        Err(LexError { start, len, message }) => {
            let (line, column) = site.position(start);
            Err(SyntaxError::new(file, line, (column - 1, len), message))
        }
    }
}

fn hole_line<'a>(line: &Line<'a>, token: &Token, (at, text): (usize, &str)) -> Parsed<Line<'a>> {
    let base = token.start + 1 + at;
    match tokenize(text) {
        Ok(tokens) => {
            let site = line.site.as_ref().map(|site| site.sub(base..base + text.len()));
            let mut hole = Line::new(line.file, line.no, text, tokens, line.store, site);
            hole.nesting = line.nesting;
            Ok(hole)
        }
        Err(LexError { start, len, message }) => Err(line.located(base + start, len, message)),
    }
}

fn josa_colon(content: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (index, c) in content.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => return Some(index),
            _ => {}
        }
    }
    None
}

fn josa_sides(line: &Line, token: &Token, spec: &str) -> Parsed<(String, String)> {
    let Some((with_coda, without_coda)) = spec.trim().split_once(JOSA_SEPARATOR) else {
        let message = format!("template particle `{spec}` has the form `with coda/without coda`");
        return Err(line.error_at(token, message));
    };
    let side = |written: &str| -> Parsed<String> {
        let written = written.trim();
        if written.is_empty() || written.contains(QUOTE) {
            let message = format!("one side of template particle `{spec}` is empty or contains a quote");
            return Err(line.error_at(token, message));
        }
        if written == JOSA_EMPTY {
            return Ok(String::new());
        }
        content_chars(written)
            .map(|unit| unit.map(|(_, found)| found))
            .collect::<Result<_, _>>()
            .map_err(|error| line.error_at(token, error.fault.message()))
    };
    Ok((side(with_coda)?, side(without_coda)?))
}

fn josa_expr<'a>(store: Store<'a>, base: &'a TextExpr<'a>, (with_coda, without_coda): (&str, &str)) -> TextExpr<'a> {
    if format!("{with_coda}{JOSA_SEPARATOR}{without_coda}") == JOSA_RO {
        return TextExpr::JosaRo(base);
    }
    TextExpr::Josa { base, with_coda: store.text(with_coda), without_coda: store.text(without_coda) }
}

fn is_implied_call(hole: &Line) -> bool {
    let ends_optional_call = matches!(
        hole.tokens.as_slice(),
        [.., Token { tok: Tok::Punct(")"), .. }, Token { tok: Tok::Punct("?"), .. }]
    );
    ends_optional_call && !hole.is_word(CALL_WORD)
}

fn read_hole_chain<'a>(hole: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<Vec<TextExpr<'a>>> {
    if is_implied_call(hole) {
        return Ok(vec![TextExpr::Call(parse_call(hole, scope)?)]);
    }
    let mut parts = vec![parse_operand(hole, scope)?];
    while hole.eat_punct("++") {
        parts.push(parse_operand(hole, scope)?);
    }
    Ok(parts)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoleRole {
    Plain,
    JosaBase,
}

fn hole_parts<'a>(
    line: &Line<'a>,
    scope: &Scope<'_, 'a>,
    token: &Token,
    (at, text, role): (usize, &str, HoleRole),
) -> Parsed<Vec<TextExpr<'a>>> {
    let mut hole = hole_line(line, token, (at, text))?;
    let parts = match role {
        HoleRole::Plain => read_hole_chain(&mut hole, scope)?,
        HoleRole::JosaBase => hole.nested(|hole| read_hole_chain(hole, scope))?,
    };
    hole.finish()?;
    Ok(parts)
}

struct TemplateState<'p, 'a> {
    parts: &'p mut Vec<TextExpr<'a>>,
    last_hole: Vec<TextExpr<'a>>,
}

fn parse_hole<'a>(
    line: &Line<'a>,
    scope: &Scope<'_, 'a>,
    token: &Token,
    (at, content): (usize, &str),
    state: &mut TemplateState<'_, 'a>,
) -> Parsed<()> {
    let opens_brace = content_chars(content).flatten().any(|(range, _)| content[range].starts_with(HOLE_OPEN));
    if content.contains(QUOTE) || opens_brace {
        let message = format!("template hole `{{{content}}}` cannot contain quotes or braces");
        return Err(line.error_at(token, message));
    }
    let (base, spec) = match josa_colon(content) {
        Some(colon) => (&content[..colon], Some(&content[colon + 1..])),
        None => (content, None),
    };
    let base_at = at + (base.len() - base.trim_start().len());
    let base = base.trim();
    let Some(spec) = spec else {
        if base.is_empty() {
            return Err(line.error_at(token, "template hole is empty"));
        }
        let hole = hole_parts(line, scope, token, (base_at, base, HoleRole::Plain))?;
        state.parts.extend_from_slice(&hole);
        state.last_hole = hole;
        return Ok(());
    };
    let (with_coda, without_coda) = josa_sides(line, token, spec)?;
    let base_parts = if base.is_empty() {
        if state.last_hole.is_empty() {
            return Err(line.error_at(token, "`{:조사}` needs a text expression hole right before it"));
        }
        std::mem::take(&mut state.last_hole)
    } else {
        hole_parts(line, scope, token, (base_at, base, HoleRole::JosaBase))?
    };
    let base = line.store.one(concat(line.store, base_parts));
    state.parts.push(josa_expr(line.store, base, (&with_coda, &without_coda)));
    state.last_hole.clear();
    Ok(())
}

fn flush_literal<'a>(line: &Line<'a>, text: &mut String, state: &mut TemplateState<'_, 'a>) {
    if !text.is_empty() {
        state.parts.push(TextExpr::Literal(line.store.text(text)));
        state.last_hole.clear();
        text.clear();
    }
}

fn parse_template<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, parts: &mut Vec<TextExpr<'a>>) -> Parsed<()> {
    let (_, token) = line.string("template")?;
    let written = line.written(&token);
    let units = content_chars(written)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| line.error_at(&token, error.fault.message()))?;
    let plain = |at: usize| {
        let (range, _) = units.get(at)?;
        written[range.clone()].chars().next().filter(|first| *first != ESCAPE)
    };
    let mut state = TemplateState { parts, last_hole: Vec::new() };
    let first_part = state.parts.len();
    let mut text = String::new();
    let mut at = 0;
    while let Some((range, found)) = units.get(at) {
        match (plain(at), plain(at + 1)) {
            (Some(HOLE_OPEN), Some(HOLE_OPEN)) | (Some(HOLE_CLOSE), Some(HOLE_CLOSE)) => {
                text.push(*found);
                at += 2;
            }
            (Some(HOLE_OPEN), _) => {
                let Some(close) = (at + 1..units.len()).find(|&next| plain(next) == Some(HOLE_CLOSE)) else {
                    return Err(line.error_at(&token, "template hole has no `}`"));
                };
                flush_literal(line, &mut text, &mut state);
                let content = range.end..units[close].0.start;
                parse_hole(line, scope, &token, (content.start, &written[content]), &mut state)?;
                at = close + 1;
            }
            (Some(HOLE_CLOSE), _) => return Err(line.error_at(&token, "template has an unmatched `}` (a literal one is `}}`)")),
            _ => {
                text.push(*found);
                at += 1;
            }
        }
    }
    flush_literal(line, &mut text, &mut state);
    if state.parts.len() == first_part {
        state.parts.push(TextExpr::Literal(line.store.text("")));
    }
    Ok(())
}

fn parse_template_operand<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, parts: &mut Vec<TextExpr<'a>>) -> Parsed<()> {
    if matches!(line.peek(), None | Some(Tok::Punct("++"))) {
        return Err(line.error_here("no text expression beside `++`"));
    }
    if matches!(line.peek(), Some(Tok::Str(_))) {
        return parse_template(line, scope, parts);
    }
    if line.is_word(IF_WORD) {
        line.at += 1;
        let branch = parse_branch(line, scope, parse_template_text)?;
        parts.push(TextExpr::If(line.store.one(branch)));
        return Ok(());
    }
    parts.push(parse_operand(line, scope)?);
    Ok(())
}

fn parse_template_text<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<TextExpr<'a>> {
    line.nested(|line| {
        let mut parts = Vec::new();
        parse_template_operand(line, scope, &mut parts)?;
        while line.eat_punct("++") {
            parse_template_operand(line, scope, &mut parts)?;
        }
        Ok(concat(line.store, parts))
    })
}

fn parse_select<'a>(
    line: &mut Line<'a>,
    builder: &mut RowBuilder<'a>,
    scope: &Scope<'_, 'a>,
    token: &Token,
) -> Parsed<()> {
    if scope.context != Context::Ending {
        return Err(line.error_at(token, "select register is used only in an ending table"));
    }
    line.expect_word("register")?;
    line.expect_punct("{")?;
    let mut arms: Vec<Arm<'a>> = Vec::new();
    loop {
        while line.eat_punct(";") {}
        if line.is_punct("}") {
            break;
        }
        let (registers_at, registers, cond) = parse_arm_head(line, scope, &ARM_GUARD_WORDS)?;
        let text = parse_template_text(line, scope)?;
        reject_unreachable_arm(line, &arms, registers_at, &registers)?;
        arms.push(Arm { registers: line.store.slice(&registers), cond, text });
        if !(line.is_punct(";") || line.is_punct("}") || line.at_line_start()) {
            return Err(line.leftover());
        }
    }
    let close = line.expect_punct("}")?;
    line.finish()?;
    builder.progress = Progress::Done(select_outcome(line, &close, &arms)?);
    Ok(())
}

fn original_head(line: &mut Line) -> Parsed<(RowKeyword, Token)> {
    let Some(first) = line.tokens.get(line.at).cloned() else {
        return Err(line.error_here("row line is empty"));
    };
    if let Tok::Ident(word) = &first.tok
        && let Ok(keyword) = word.parse::<RowKeyword>()
        && (keyword != RowKeyword::Fail || line.tokens.len() == line.at + 1)
    {
        line.at += 1;
        return Ok((keyword, first));
    }
    Ok((RowKeyword::Emit, first))
}

fn parse_original_clause<'a>(
    line: &mut Line<'a>,
    builder: &mut RowBuilder<'a>,
    scope: &Scope<'_, 'a>,
) -> Parsed<RowKeyword> {
    let (keyword, token) = original_head(line)?;
    expect_stage(line, builder, &token, keyword)?;
    match keyword {
        RowKeyword::Select => parse_select(line, builder, scope, &token)?,
        _ => parse_row_body(line, builder, scope, (keyword, &token, ORIGINAL))?,
    }
    Ok(keyword)
}

const ORIGINAL: Reading = Reading { text: parse_template_text, paren_leave: true };

fn close_remainder(file: &str, last: (usize, (usize, usize)), builder: &mut RowBuilder) -> Parsed<()> {
    match builder.progress_take() {
        Progress::Emitted(text) => {
            builder.progress = Progress::Done(Outcome::Emit { text, leave: Leave::Consumed });
            Ok(())
        }
        other => {
            let message = stage_message(&other, RowKeyword::Leave);
            builder.progress = other;
            Err(site_error(file, last, message))
        }
    }
}

fn original_atom_cond<'a>(
    store: Store<'a>,
    (file, no): (&'a str, usize),
    scope: &Scope<'_, 'a>,
    (atom, starts): (&Clause, &Rc<LineStarts>),
) -> Parsed<Cond<'a>> {
    let mut line = located_line(store, file, no, (&atom.text, &atom.origin), starts)?;
    let cond = parse_atom(&mut line, scope)?;
    line.finish()?;
    Ok(cond)
}

fn clause_site(clause: &Clause, starts: &Rc<LineStarts>) -> (usize, (usize, usize)) {
    let (line, column) = Site::new(clause.origin.clone(), starts).position(0);
    (line, (column - 1, clause.text.lines().next().map_or(0, str::len)))
}

pub fn row_from_decl<'a>(
    store: Store<'a>,
    file: &'a str,
    (head, classes): (&TableHead<'a>, &ClassProgram),
    (input, starts): (&RowInput, &Rc<LineStarts>),
) -> Parsed<Row<'a>> {
    let origin = Origin { file, line: input.line as u32, column: input.column as u32 };
    let mut builder =
        RowBuilder {
            id: store.text(&input.id.0),
            origin,
            frames: None,
            guards: Vec::new(),
            progress: Progress::Header,
        };
    for frame in &input.frames {
        let sites: Vec<_> = frame.alts.iter().map(|alt| clause_site(alt, starts)).collect();
        let scope = scope_of(head, classes, &builder);
        let lines = frame
            .alts
            .iter()
            .map(|alt| located_line(store, file, input.line, (alt.text.as_str(), &alt.origin), starts));
        let alts = MatchAlts { param: &frame.param, sites: &sites, lines, framing: Framing::Interior };
        parse_match_alts(store, file, &mut builder, &scope, alts)?;
    }
    if let Some(guard) = &input.guard {
        let scope = scope_of(head, classes, &builder);
        let atom_cond = |atom: &Clause| original_atom_cond(store, (file, input.line), &scope, (atom, starts));
        builder.guards.push(guard_cond(store, guard, &atom_cond)?);
    }
    let (mut emitted, mut left) = (false, false);
    for clause in &input.clauses {
        let mut line = located_line(store, file, input.line, (clause.text.as_str(), &clause.origin), starts)?;
        let scope = scope_of(head, classes, &builder);
        let keyword = parse_original_clause(&mut line, &mut builder, &scope)?;
        emitted |= keyword == RowKeyword::Emit;
        left |= keyword == RowKeyword::Leave;
    }
    let row_head = (input.line, (input.id_column, input.id.0.len()));
    let last = input.clauses.last().map_or(row_head, |clause| clause_site(clause, starts));
    if head.context == Context::Predicate && emitted && !left {
        close_remainder(file, last, &mut builder)?;
    }
    close_row(store, file, last, builder)
}
