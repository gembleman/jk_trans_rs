use super::pieces::{TopMask, before_last, before_top, enclosed, gap, spaced_name, word};
use super::{BLOCK_OPEN, RawItem};
use crate::grammar_base::Parsed;
use crate::unified::error::{Result, Span, UnifiedError};
use crate::unified::hir::*;
use crate::unified::lexer::comma_parts;
use crate::unified::table_stmt_parse::{self, ColumnList};
use jk_trans_rules_ir::fact_ir::Scope;
use winnow::combinator::{opt, preceded, terminated};
use winnow::prelude::*;
use winnow::token::{rest, take_till};

const EXTERN_KINDS: [&str; 6] = ["action", "guard", "fact", "fn", "pass", "enum"];
const ENUM_KIND: &str = "enum";
const ENUM_FORM_MESSAGE: &str = "must have the form `extern enum name { variant, … }`";
const PARAMS_OPEN: char = '(';
const RETURNS_ARROW: &str = "->";
const BLOCK_CLOSING: char = '}';

struct FactHead<'a> {
    name: &'a str,
    ty: &'a str,
    scope: &'a str,
}

struct TypePart<'a> {
    ty: &'a str,
    after_at: Option<&'a str>,
}

struct FactHeadParts<'a> {
    name: &'a str,
    typed: Option<TypePart<'a>>,
    unread: &'a str,
}

fn type_part<'a>(i: &mut &'a str) -> Parsed<TypePart<'a>> {
    (take_till(0.., '@'), opt(preceded('@', rest)))
        .map(|(ty, after_at)| TypePart { ty, after_at })
        .parse_next(i)
}

fn fact_head<'a>(i: &mut &'a str) -> Parsed<FactHeadParts<'a>> {
    (spaced_name, opt(preceded(':', type_part)), rest)
        .map(|(name, typed, unread)| FactHeadParts { name, typed, unread })
        .parse_next(i)
}

fn scope_words<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    (preceded(gap, word), preceded(gap, word), rest)
        .map(|(scope, extra, _)| (scope, extra))
        .parse_next(i)
}

fn parse_fact_head<'a>(item: &RawItem, text: &'a str) -> Result<FactHead<'a>> {
    let form = "must have the form `name : type @ scope`";
    let Ok(parts) = fact_head.parse(text) else {
        return item.fail(text, form);
    };
    let name = parts.name;
    let Some(typed) = parts.typed else {
        return item.fail(if parts.unread.is_empty() { name } else { parts.unread }, form);
    };
    item.require_declaration_name(name)?;
    let Some(after_at) = typed.after_at else {
        let words = Scope::ALL.map(Scope::word).join("|");
        return item.fail(typed.ty.trim(), format!("no scope `@ {words}`"));
    };
    let Ok((scope, extra)) = scope_words.parse(after_at) else {
        return item.fail(after_at, "empty scope");
    };
    if scope.is_empty() {
        return item.fail(after_at, "empty scope");
    }
    if !extra.is_empty() {
        return item.fail(extra, format!("unknown word `{extra}` (the head is only `name : type @ scope`)"));
    }
    Ok(FactHead { name, ty: typed.ty.trim(), scope })
}

fn head_and_body<'a>(
    keyword: &'static str,
    top: &TopMask<'a>,
) -> impl FnMut(&mut &'a str) -> Parsed<(&'a str, &'a str)> {
    move |i| {
        preceded((gap, keyword, gap), (terminated(before_top(top, "="), "="), rest.map(str::trim)))
            .parse_next(i)
    }
}

fn split_head_body<'a>(item: &'a RawItem, keyword: &'static str) -> Result<(FactHead<'a>, &'a str)> {
    let top = item.top_mask(&item.head)?;
    let Ok((head, body)) = head_and_body(keyword, &top).parse(&item.head) else {
        return item.fail_head(format!("`{keyword}` has no `=`"));
    };
    Ok((parse_fact_head(item, head)?, body))
}

pub(super) fn parse_fact(item: &RawItem) -> Result<FactDecl> {
    let (head, body) = split_head_body(item, "fact")?;
    Ok(FactDecl {
        head: item.head_span(),
        line: item.line,
        at: item.span_of(head.name),
        ty_at: item.span_of(head.ty),
        scope_at: item.span_of(head.scope),
        name: head.name.to_string(),
        ty: head.ty.to_string(),
        scope: head.scope.to_string(),
        body: item.source_text(body),
    })
}

pub(super) fn parse_scan(item: &RawItem) -> Result<ScanDecl> {
    let (head, body) = split_head_body(item, "scan")?;
    Ok(ScanDecl {
        head: item.head_span(),
        line: item.line,
        at: item.span_of(head.name),
        ty_at: item.span_of(head.ty),
        scope_at: item.span_of(head.scope),
        name: head.name.to_string(),
        ty: head.ty.to_string(),
        scope: head.scope.to_string(),
        body: item.source_text(body),
    })
}

fn reject_param_marks(item: &RawItem, extern_name: &str, column: &Column) -> Result<()> {
    let mark = match (column.role, &column.after) {
        (Some(role), _) => format!("role `{}`", role.keyword()),
        (None, Some(_)) => "`= …`".to_string(),
        (None, None) => return Ok(()),
    };
    let message = format!("extern {extern_name}: argument `{}` cannot take {mark} (only `name: type`)", column.name.text);
    Err(UnifiedError::at(item.span_of_file(&column.name.span), message))
}

fn param_of(column: Column) -> (String, String) {
    (column.name.text, column.ty.text)
}

fn extern_head<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    preceded((gap, "extern", gap), (terminated(word, gap), rest)).parse_next(i)
}

struct FnHead<'a> {
    name: &'a str,
    params: Option<&'a str>,
    returns: Option<&'a str>,
    purity: &'a str,
}

fn fn_head<'a>(i: &mut &'a str) -> Parsed<FnHead<'a>> {
    let name = take_till(0.., |c: char| c.is_whitespace() || c == PARAMS_OPEN);
    let returns = preceded((RETURNS_ARROW, gap), word);
    (terminated(name, gap), opt(terminated(enclosed, gap)), opt(terminated(returns, gap)), rest)
        .map(|(name, params, returns, purity)| FnHead { name, params, returns, purity })
        .parse_next(i)
}

pub(super) fn parse_extern(item: &RawItem) -> Result<ExternDecl> {
    let Ok((kind, declared)) = extern_head.parse(&item.head) else {
        return item.fail_head("must have the form `extern kind name …`");
    };
    if !EXTERN_KINDS.contains(&kind) {
        return item.fail(kind, format!("the extern kind is {}: `{kind}`", EXTERN_KINDS.join("|")));
    }
    if kind == ENUM_KIND {
        return parse_extern_enum(item, declared);
    }
    let Ok(FnHead { name, params: listed, returns, purity: marked }) = fn_head.parse(declared) else {
        return item.fail(declared, "must have the form `extern kind name(args) -> result type mark`");
    };
    if name.is_empty() {
        return item.fail(declared, format!("extern {kind} has no name"));
    }
    let at = item.span_of(name);
    let name = name.to_string();
    let mut params = Vec::new();
    let mut params_at = Vec::new();
    if let Some(listed) = listed {
        for column in table_stmt_parse::columns(item, listed, ColumnList::Params)? {
            reject_param_marks(item, &name, &column)?;
            params_at.push(item.span_of_file(&column.name.span));
            params.push(param_of(column));
        }
    } else if returns.is_none() && marked.starts_with(PARAMS_OPEN) {
        return item.fail(marked, "missing `)` of extern");
    }
    let returns_at = returns.map(|word| item.span_of(word));
    let returns = returns.map(str::to_string);
    let Purities { purity, purity_at, reads_at } = parse_purity(item, &name, marked)?;
    let (head, line, kind) = (item.head_span(), item.line, kind.to_string());
    Ok(ExternDecl { head, line, at, params_at, returns_at, purity_at, reads_at, kind, name, params, returns, purity })
}

struct EnumHead<'a> {
    name: &'a str,
    unread: &'a str,
    braced: &'a str,
}

fn enum_head<'a>(i: &mut &'a str) -> Parsed<EnumHead<'a>> {
    let name = take_till(0.., |c: char| c.is_whitespace() || c == BLOCK_OPEN);
    (terminated(name, gap), take_till(0.., BLOCK_OPEN), rest)
        .map(|(name, unread, braced): (&str, &str, &str)| {
            EnumHead { name, unread: unread.trim_end(), braced }
        })
        .parse_next(i)
}

fn enum_variants<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    preceded(BLOCK_OPEN, (before_last(BLOCK_CLOSING), preceded(BLOCK_CLOSING, rest))).parse_next(i)
}

fn parse_extern_enum(item: &RawItem, text: &str) -> Result<ExternDecl> {
    let Ok(EnumHead { name, unread, braced }) = enum_head.parse(text) else {
        return item.fail(text, ENUM_FORM_MESSAGE);
    };
    if braced.is_empty() {
        return item.fail(text, ENUM_FORM_MESSAGE);
    }
    let from_closing = text.rfind(BLOCK_CLOSING).map(|at| &text[at..]);
    let tail_message = "text is left after the `}` of extern enum";
    let Ok((variants, tail)) = enum_variants.parse(braced) else {
        return match from_closing {
            Some(from_closing) => item.fail(from_closing, tail_message),
            None => item.fail(braced, "missing `}` of extern enum"),
        };
    };
    if !tail.trim().is_empty() {
        return item.fail(from_closing.unwrap_or(tail), tail_message);
    }
    if !unread.is_empty() {
        return item.fail(unread, ENUM_FORM_MESSAGE);
    }
    if name.is_empty() {
        return item.fail(text, ENUM_FORM_MESSAGE);
    }
    let parts = item.listed(comma_parts(variants))?;
    let words: Vec<&str> = parts.into_iter().flat_map(str::split_whitespace).collect();
    let params_at = words.iter().map(|variant| item.span_of(variant)).collect();
    let params = words.iter().map(|variant| (variant.to_string(), String::new())).collect();
    let (head, line, at, kind) = (item.head_span(), item.line, item.span_of(name), ENUM_KIND.to_string());
    let name = name.to_string();
    let (returns_at, purity_at, reads_at, purity) = (None, head, Vec::new(), Purity::Pure);
    Ok(ExternDecl { head, line, at, params_at, returns_at, purity_at, reads_at, kind, name, params, returns: None, purity })
}

struct Purities {
    purity: Purity,
    purity_at: Span,
    reads_at: Vec<Span>,
}

fn purity_head<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    let mark = take_till(0.., |c: char| c.is_whitespace() || c == PARAMS_OPEN);
    (terminated(mark, gap), rest).parse_next(i)
}

fn parse_purity(item: &RawItem, name: &str, text: &str) -> Result<Purities> {
    let missing = || format!("extern {name}: a pure|reads(…)|writes(…) mark is required");
    let Ok((word, clause)) = purity_head.parse(text) else {
        return item.fail(text, missing());
    };
    let (purity, reads, suffix) = match word {
        "pure" => (Purity::Pure, Vec::new(), clause),
        "reads" => {
            let (names, suffix) = purity_names(item, name, word, clause)?;
            (Purity::Reads(names.iter().map(|name| name.to_string()).collect()), names, suffix)
        }
        "writes" => {
            let (names, suffix) = purity_names(item, name, word, clause)?;
            (Purity::Writes(names.iter().map(|name| name.to_string()).collect()), names, suffix)
        }
        _ => return item.fail(text, missing()),
    };
    if !suffix.is_empty() {
        return item.fail(suffix, format!("extern {name}: text is left after the mark: `{suffix}` (only one mark is used)"));
    }
    let reads_at = reads.iter().map(|read| item.span_of(read)).collect();
    Ok(Purities { purity, purity_at: item.span_of(text), reads_at })
}

fn name_clause<'a>(i: &mut &'a str) -> Parsed<(&'a str, &'a str)> {
    (enclosed, rest.map(str::trim)).parse_next(i)
}

fn purity_names<'t>(item: &RawItem, name: &str, word: &str, clause: &'t str) -> Result<(Vec<&'t str>, &'t str)> {
    if !clause.starts_with(PARAMS_OPEN) {
        return item.fail(word, format!("extern {name}: must be `{word}(name…)`"));
    }
    let Ok((inner, suffix)) = name_clause.parse(clause) else {
        return item.fail(clause, format!("extern {name}: missing `)`"));
    };
    let parts = item.listed(comma_parts(inner))?;
    let names = parts.into_iter().flat_map(str::split_whitespace).collect();
    Ok((names, suffix))
}
