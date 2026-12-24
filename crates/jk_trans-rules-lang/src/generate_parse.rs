use crate::cond_tree::{CondGrammar, Guard, Junction, parse_or};
use crate::generate_lex::{LexError, Tok, Token, tokenize};
use self::site::Site;
use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::reader::Phase;
use crate::repeated_values::repeated_message;
use crate::syntax::SyntaxError;
use jk_trans_rules_ir::value_text::QUOTE;
use crate::unified::chain_cond_parse::{NESTING_LIMIT, NESTING_MESSAGE};
use crate::unified::hir::Clause;
use jk_trans_rules_ir::generate_ir::{
    Arm, ArgValue, Branch, BridgeArg, CallArg, Cond, Context, FrameElem, FramesAlt, FramesMatch, Leave, Origin,
    Outcome, Param, PayloadPat, RegisterArg, Returns, Row, StemExpr, Subject, Suffix, Table, TableCall, TenseArg,
    TextExpr, UNRESOLVED_TABLE,
};
use jk_trans_rules_ir::generate_schema::{
    Bridge, BridgeParam, EnumKind, EnumValue, FrameTag, ParamKind,
    PayloadKind, Register, STEM_HUMBLE_FIELD, STEM_KIND_FIELD, STEM_KOREAN_KIND_FIELD,
    SchemaEnum, StemPred,
    TYPED_SPLIT_NEXT_FIELD, Tense, TextOp, TypedFlag,
};
use jk_trans_rules_ir::store::Store;
use std::rc::Rc;

mod decl;
mod site;

pub use self::site::LineStarts;

pub type Parsed<T> = Result<T, SyntaxError>;

pub struct FrameInput {
    pub param: String,
    pub alts: Vec<Clause>,
}

pub struct RowInput {
    pub id: RowId,
    pub line: usize,
    pub column: usize,
    pub id_column: usize,
    pub frames: Vec<FrameInput>,
    pub guard: Option<Guard>,
    pub clauses: Vec<Clause>,
}

pub struct TableInput {
    pub name: String,
    pub line: usize,
    pub column: usize,
    pub name_column: usize,
    pub kind: Context,
    pub params: Vec<(String, ParamKind)>,
    pub result: Returns,
    pub entry: bool,
    pub starts: Rc<LineStarts>,
    pub rows: Vec<RowInput>,
}

pub struct RowId(String);

impl RowId {
    pub fn parse(id: &str) -> Result<RowId, String> {
        let mut segments = id.split('.');
        let valid = segments.next() == Some(Phase::Generate.name()) && segments.clone().count() >= MIN_ID_SEGMENTS - 1 && segments.all(is_snake_name);
        if valid {
            Ok(RowId(id.to_string()))
        } else {
            Err(format!("a row ID takes the form `{}.<function>.<name>` with [a-z0-9_] pieces: `{id}`", Phase::Generate.name()))
        }
    }
}

const RESERVED_NAMES: [&str; 7] = ["stem", "folded", "tense", "typed", "past", "tail", "register"];
const EXPRESSION_KEYWORDS: [&str; 6] = ["space", "call", "true", "false", "ends", "starts"];
const MAX_INDEXED: usize = u8::MAX as usize + 1;
const MIN_ID_SEGMENTS: usize = 3;
const EQUALITY: &str = "`==`·`!=`";
const EQUALITY_OR_IN: &str = "`==`·`!=`·`in`";

struct Line<'a> {
    file: &'a str,
    no: usize,
    source: String,
    tokens: Vec<Token>,
    at: usize,
    end: usize,
    store: Store<'a>,
    nesting: usize,
    site: Option<Site>,
    line_starts: Vec<usize>,
}

impl<'a> Line<'a> {
    fn new(file: &'a str, no: usize, source: &str, tokens: Vec<Token>, store: Store<'a>, site: Option<Site>) -> Self {
        let mut line_starts = Vec::new();
        let mut kept = Vec::with_capacity(tokens.len());
        for token in tokens {
            if token.tok == Tok::Newline {
                line_starts.push(kept.len());
            } else {
                kept.push(token);
            }
        }
        line_starts.dedup();
        let (source, end) = (source.to_string(), source.trim_end().len());
        Line { file, no, source, tokens: kept, at: 0, end, store, nesting: 0, site, line_starts }
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.nesting >= NESTING_LIMIT {
            return Err(self.error_here(NESTING_MESSAGE));
        }
        self.nesting += 1;
        let parsed = parse(self);
        self.nesting -= 1;
        parsed
    }

    fn stored_string(&mut self, what: &str) -> Parsed<&'a str> {
        let (text, _) = self.string(what)?;
        Ok(self.store.text(&text))
    }

    fn located(&self, start: usize, len: usize, message: impl Into<String>) -> SyntaxError {
        match &self.site {
            Some(site) => {
                let (line, column) = site.position(start);
                SyntaxError::new(self.file, line, (column - 1, len), message)
            }
            None => SyntaxError::new(self.file, self.no, (start, len), message),
        }
    }

    fn error_at(&self, token: &Token, message: impl Into<String>) -> SyntaxError {
        self.located(token.start, token.len, message)
    }

    fn error_here(&self, message: impl Into<String>) -> SyntaxError {
        match self.tokens.get(self.at) {
            Some(token) => self.error_at(token, message),
            None => self.located(self.end, 1, message),
        }
    }

    fn unknown_value(&self, token: &Token, kind: EnumKind, name: &str) -> SyntaxError {
        let known = name_list(kind.variant_names().iter().copied());
        self.error_at(token, format!("value `{name}` is not in {}; possible values: {known}", kind.name()))
    }

    fn expect_equality(&mut self, wanted: &str) -> Parsed<bool> {
        if self.eat_punct("==") {
            return Ok(false);
        }
        if self.eat_punct("!=") {
            return Ok(true);
        }
        Err(self.error_here(format!("one of {wanted} expected (found {})", self.found())))
    }

    fn found(&self) -> String {
        match self.peek() {
            Some(Tok::Ident(name)) => format!("`{name}`"),
            Some(Tok::Str(text)) => format!("string \"{text}\""),
            Some(Tok::Punct(punct)) => format!("`{punct}`"),
            Some(Tok::Newline) | None => "end of line".to_string(),
        }
    }

    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.at).map(|token| &token.tok)
    }

    fn peek_nth(&self, offset: usize) -> Option<&Tok> {
        self.tokens.get(self.at + offset).map(|token| &token.tok)
    }

    fn is_punct(&self, punct: &str) -> bool {
        matches!(self.peek(), Some(Tok::Punct(found)) if *found == punct)
    }

    fn is_word(&self, word: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(found)) if found == word)
    }

    fn eat_punct(&mut self, punct: &str) -> bool {
        let matched = self.is_punct(punct);
        self.at += usize::from(matched);
        matched
    }

    fn eat_word(&mut self, word: &str) -> bool {
        let matched = self.is_word(word);
        self.at += usize::from(matched);
        matched
    }

    fn expect_punct(&mut self, punct: &str) -> Parsed<Token> {
        if !self.is_punct(punct) {
            return Err(self.error_here(format!("`{punct}` expected (found {})", self.found())));
        }
        self.at += 1;
        Ok(self.tokens[self.at - 1].clone())
    }

    fn expect_word(&mut self, word: &str) -> Parsed<Token> {
        if !self.is_word(word) {
            return Err(self.error_here(format!("`{word}` expected (found {})", self.found())));
        }
        self.at += 1;
        Ok(self.tokens[self.at - 1].clone())
    }

    fn ident(&mut self, what: &str) -> Parsed<(String, Token)> {
        match self.peek() {
            Some(Tok::Ident(name)) => {
                let name = name.clone();
                self.at += 1;
                Ok((name, self.tokens[self.at - 1].clone()))
            }
            _ => Err(self.error_here(format!("{what} expected (found {})", self.found()))),
        }
    }

    fn string(&mut self, what: &str) -> Parsed<(String, Token)> {
        match self.peek() {
            Some(Tok::Str(text)) => {
                let text = text.clone();
                self.at += 1;
                Ok((text, self.tokens[self.at - 1].clone()))
            }
            _ => Err(self.error_here(format!("{what} expected (found {})", self.found()))),
        }
    }

    fn written(&self, string: &Token) -> &str {
        &self.source[string.start + QUOTE.len_utf8()..string.start + string.len - QUOTE.len_utf8()]
    }

    fn leftover(&self) -> SyntaxError {
        self.error_here(format!("text left at the end of the line: {}", self.found()))
    }

    fn finish(&self) -> Parsed<()> {
        if self.at < self.tokens.len() {
            return Err(self.leftover());
        }
        Ok(())
    }

    fn at_line_start(&self) -> bool {
        self.line_starts.binary_search(&self.at).is_ok()
    }

    fn at_elems_end(&self, framing: Framing) -> bool {
        match framing {
            Framing::Bracketed => self.is_punct("]"),
            Framing::Interior => self.at >= self.tokens.len(),
        }
    }
}

struct Scope<'s, 'a> {
    params: &'s [Param<'a>],
    classes: &'s ClassProgram,
    context: Context,
    origin: Origin<'a>,
    binds: &'s [FrameElem<'a>],
    tail: Option<&'a str>,
}

const FIXED_TEXT_FIELD: &str = "text";
const PAYLOAD_FIELD: &str = "payload";
const TEXT_ARG_KEYWORD: &str = "text";

impl<'a> Scope<'_, 'a> {
    fn find(&self, name: &str) -> Option<(u8, Param<'a>)> {
        let index = self.params.iter().position(|param| param.name == name)?;
        Some((u8::try_from(index).ok()?, self.params[index]))
    }

    fn bound(&self, name: &str) -> Option<(u8, FrameElem<'a>)> {
        let index = self.binds.iter().position(|elem| elem.bind == Some(name))?;
        Some((u8::try_from(index).ok()?, self.binds[index]))
    }

    fn fixed_bound(&self, line: &mut Line, name: &str, token: &Token) -> Parsed<u8> {
        let Some((index, elem)) = self.bound(name) else {
            return Err(line.error_at(token, format!("unknown name `{name}`")));
        };
        if !matches!(elem.tag, FrameTag::Fixed | FrameTag::Head) {
            let message = format!("`{name}` is not Fixed or Head, so `.{FIXED_TEXT_FIELD}` cannot be read");
            return Err(line.error_at(token, message));
        }
        line.expect_punct(".")?;
        line.expect_word(FIXED_TEXT_FIELD)?;
        Ok(index)
    }

    fn text_param(&self, line: &mut Line) -> Parsed<u8> {
        let (param, token) = line.ident("Text argument")?;
        match self.find(&param) {
            Some((index, Param { kind: ParamKind::Text, .. })) => Ok(index),
            _ => Err(line.error_at(&token, format!("`{param}` is not a Text argument"))),
        }
    }

    fn declared_class(&self, line: &mut Line<'a>) -> Parsed<&'a str> {
        let (name, token) = line.string("word class name (string)")?;
        if self.classes.class_named(&name).is_none() {
            let message = format!("word class `{name}` is not declared in data/rules/classes/");
            return Err(line.error_at(&token, message));
        }
        Ok(line.store.text(&name))
    }

    fn frames_named(&self, name: &str) -> Result<(u8, ParamKind), String> {
        match self.find(name) {
            Some((index, param)) if param.kind.holds_frames() => Ok((index, param.kind)),
            Some(_) => Err(format!("`{name}` is not a Frames or Frame argument")),
            None => Err(format!("unknown argument `{name}`")),
        }
    }

    fn frames_param(&self, line: &mut Line, what: &str) -> Parsed<(u8, ParamKind)> {
        let (name, token) = line.ident(what)?;
        self.frames_named(&name).map_err(|message| line.error_at(&token, message))
    }
}

fn site_error(file: &str, (line, span): (usize, (usize, usize)), message: impl Into<String>) -> SyntaxError {
    SyntaxError::new(file, line, span, message)
}

fn require_single_frame(line: &Line, kind: ParamKind, elems: usize) -> Parsed<()> {
    if kind == ParamKind::Frame && elems != 1 {
        return Err(line.error_here("a Frame argument needs exactly one element"));
    }
    Ok(())
}

pub(crate) fn name_list<'a>(names: impl Iterator<Item = &'a str>) -> String {
    names.collect::<Vec<_>>().join(", ")
}

fn parse_enum_values(line: &mut Line, kind: EnumKind) -> Parsed<Vec<EnumValue>> {
    let mut values = Vec::new();
    loop {
        let (name, token) = line.ident(&format!("{} value", kind.name()))?;
        let Some(value) = EnumValue::from_name(kind, &name) else {
            return Err(line.unknown_value(&token, kind, &name));
        };
        if values.contains(&value) {
            return Err(line.error_at(&token, repeated_message(&name)));
        }
        values.push(value);
        if !line.eat_punct("|") {
            return Ok(values);
        }
    }
}

fn parse_pat<'a>(line: &mut Line<'a>, kind: PayloadKind) -> Parsed<PayloadPat<'a>> {
    if line.eat_word("_") {
        return Ok(PayloadPat::Any);
    }
    match kind {
        PayloadKind::Str => {
            let mut texts = Vec::new();
            loop {
                let at = line.at;
                let text = line.stored_string("string")?;
                if texts.contains(&text) {
                    return Err(line.error_at(&line.tokens[at], repeated_message(text)));
                }
                texts.push(text);
                if !line.eat_punct("|") {
                    return Ok(PayloadPat::Str(line.store.slice(&texts)));
                }
            }
        }
        PayloadKind::OptionalEnum(_) if line.is_word("None") => {
            line.at += 1;
            Ok(PayloadPat::Absent)
        }
        PayloadKind::Enum(kind) | PayloadKind::OptionalEnum(kind) => {
            let values = parse_enum_values(line, kind)?;
            Ok(PayloadPat::Enum(line.store.slice(&values)))
        }
    }
}

fn parse_payload<'a>(line: &mut Line<'a>, tag: FrameTag) -> Parsed<Vec<PayloadPat<'a>>> {
    let kinds = tag.payload();
    if kinds.is_empty() {
        if line.is_punct("(") || line.is_punct("{") {
            return Err(line.error_here(format!("Frame {} has no payload", tag.name())));
        }
        return Ok(Vec::new());
    }
    let (open, close) = if tag.braced() { ("{", "}") } else { ("(", ")") };
    if !line.is_punct(open) {
        return Err(line.error_here(format!("Frame {} needs a payload (`{}{open}…{close}`)", tag.name(), tag.name())));
    }
    line.at += 1;
    let mut pats = Vec::new();
    for (index, kind) in kinds.iter().enumerate() {
        if index > 0 {
            line.expect_punct(",")?;
        }
        pats.push(parse_pat(line, *kind)?);
    }
    line.expect_punct(close)?;
    Ok(pats)
}

fn parse_elem<'a>(line: &mut Line<'a>) -> Parsed<FrameElem<'a>> {
    let (mut name, mut token) = line.ident("Frame name")?;
    let mut bind = None;
    if line.eat_punct("@") {
        bind = Some(line.store.text(&name));
        (name, token) = line.ident("Frame name")?;
    }
    let Some(tag) = FrameTag::from_name(&name) else {
        let known = name_list(FrameTag::ALL.iter().map(|tag| tag.name()));
        return Err(line.error_at(&token, format!("unknown Frame name `{name}`; possible names: {known}")));
    };
    let pats = parse_payload(line, tag)?;
    let payload = line.store.slice(&pats);
    Ok(FrameElem { bind, tag, payload })
}

struct ParsedElems<'a> {
    elems: Vec<FrameElem<'a>>,
    tail: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Framing {
    Bracketed,
    Interior,
}

fn parse_elems<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, allow_tail: bool) -> Parsed<ParsedElems<'a>> {
    parse_framed(line, scope, allow_tail, Framing::Bracketed)
}

fn parse_framed<'a>(
    line: &mut Line<'a>,
    scope: &Scope<'_, 'a>,
    allow_tail: bool,
    framing: Framing,
) -> Parsed<ParsedElems<'a>> {
    if framing == Framing::Bracketed {
        line.expect_punct("[")?;
    }
    let mut elems = Vec::new();
    let mut tail = None;
    while !line.at_elems_end(framing) {
        if matches!(line.peek_nth(1), Some(Tok::Punct(".."))) {
            let (name, token) = line.ident("tail name")?;
            if !allow_tail {
                return Err(line.error_at(&token, "a tail `name..` cannot be used here (only match of a Frames argument uses it)"));
            }
            line.at += 1;
            if !line.at_elems_end(framing) {
                return Err(line.error_here("a tail `name..` goes at the very end of the pattern"));
            }
            if scope.find(&name).is_some() || elems.iter().any(|elem: &FrameElem| elem.bind == Some(name.as_str())) {
                return Err(line.error_at(&token, format!("name `{name}` is already used")));
            }
            tail = Some(line.store.text(&name));
            break;
        }
        let elem = parse_elem(line)?;
        if elems.len() >= MAX_INDEXED {
            return Err(line.error_here(format!("too many Frame elements (at most {MAX_INDEXED})")));
        }
        if let Some(bind) = elem.bind
            && (scope.find(bind).is_some() || elems.iter().any(|other: &FrameElem| other.bind == Some(bind)))
        {
            return Err(line.error_here(format!("name `{bind}` is already used")));
        }
        elems.push(elem);
    }
    if framing == Framing::Bracketed {
        line.expect_punct("]")?;
    }
    Ok(ParsedElems { elems, tail })
}

pub struct CellText {
    pub start: usize,
    pub len: usize,
    pub message: String,
}

fn cell_error(located: SyntaxError) -> CellText {
    let start = located.column - 1;
    CellText { start, len: located.len, message: located.message }
}

pub fn parse_frame_list<'a>(store: Store<'a>, text: &str) -> Result<Vec<FrameElem<'a>>, CellText> {
    let tokens = tokenize(text).map_err(|error| CellText { start: error.start, len: error.len, message: error.message })?;
    let mut line = Line::new("", 0, text, tokens, store, None);
    let origin = Origin { file: "", line: 0, column: 0 };
    let no_classes = ClassProgram::default();
    let scope =
        Scope { params: &[], classes: &no_classes, context: Context::Predicate, origin, binds: &[], tail: None };
    let parsed = parse_elems(&mut line, &scope, false).and_then(|parsed| line.finish().map(|()| parsed));
    let parsed = parsed.map_err(|located| cell_error(located))?;
    if parsed.elems.is_empty() {
        return Err(CellText { start: 0, len: text.len(), message: "Frames cell is empty".to_string() });
    }
    if let Some(bound) = parsed.elems.iter().find(|elem| elem.bind.is_some()) {
        let message = format!("a Frames cell of a table has no name binding: {}", bound.bind.unwrap_or_default());
        return Err(CellText { start: 0, len: text.len(), message });
    }
    Ok(parsed.elems)
}

struct CondParser<'l, 'b, 'a> {
    line: &'l mut Line<'a>,
    scope: &'l Scope<'b, 'a>,
}

impl<'a> CondGrammar for CondParser<'_, '_, 'a> {
    type Node = Cond<'a>;
    type Error = SyntaxError;

    fn eat_punct(&mut self, punct: &str) -> bool {
        self.line.eat_punct(punct)
    }

    fn expect_close(&mut self) -> Parsed<()> {
        self.line.expect_punct(")").map(|_| ())
    }

    fn operand(&mut self, depth: usize) -> Parsed<Cond<'a>> {
        let outer = std::mem::replace(&mut self.line.nesting, depth);
        let atom = parse_atom(self.line, self.scope);
        self.line.nesting = outer;
        atom
    }

    fn join(&mut self, junction: Junction, items: Vec<Cond<'a>>) -> Cond<'a> {
        joined(self.line.store, junction, items)
    }

    fn negate(&mut self, inner: Cond<'a>) -> Cond<'a> {
        Cond::Not(self.line.store.one(inner))
    }

    fn nesting_exceeded(&mut self, message: &'static str) -> SyntaxError {
        self.line.error_here(message)
    }
}

fn joined<'a>(store: Store<'a>, junction: Junction, items: Vec<Cond<'a>>) -> Cond<'a> {
    let mut parts = Vec::new();
    for item in items {
        match (junction, item) {
            (Junction::Or, Cond::Or(inner)) | (Junction::And, Cond::And(inner)) => parts.extend_from_slice(inner),
            (_, other) => parts.push(other),
        }
    }
    let parts = store.slice(&parts);
    match junction {
        Junction::Or => Cond::Or(parts),
        Junction::And => Cond::And(parts),
    }
}

fn parse_cond<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<Cond<'a>> {
    line.nested(|line| {
        let depth = line.nesting;
        parse_or(&mut CondParser { line, scope }, depth)
    })
}

fn parse_atom<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<Cond<'a>> {
    let (name, token) = line.ident("condition")?;
    match name.as_str() {
        "past" => {
            line.expect_punct("(")?;
            line.expect_punct(")")?;
            Ok(Cond::Past)
        }
        "negated_perfect" => {
            if scope.context == Context::Ending {
                return Err(line.error_at(
                    &token,
                    "an ending table cannot read negated_perfect (negated_perfect is context of a predicate table)",
                ));
            }
            line.expect_punct("(")?;
            line.expect_punct(")")?;
            Ok(Cond::NegatedPerfect)
        }
        "typed" => {
            if scope.context == Context::Ending {
                return Err(line.error_at(&token, "an ending table cannot read typed (typed is context of a predicate table)"));
            }
            line.expect_punct(".")?;
            let (field, field_token) = line.ident("typed field")?;
            if field == TYPED_SPLIT_NEXT_FIELD {
                return parse_comparison_to(line, Subject::TypedSplitNext, EnumKind::SplitNext);
            }
            match TypedFlag::from_name(&field) {
                Some(flag) => Ok(Cond::Flag(flag)),
                None => {
                    let known = name_list(TypedFlag::ALL.iter().map(|flag| flag.name()));
                    Err(line.error_at(&field_token, format!("unknown typed field `{field}`; possible fields: {known}")))
                }
            }
        }
        "ends" => {
            line.expect_punct("(")?;
            let param = scope.text_param(line)?;
            line.expect_punct(",")?;
            let text = line.stored_string("ending text (string)")?;
            line.expect_punct(")")?;
            Ok(Cond::TextEnds { param, text })
        }
        "ends_class" => {
            line.expect_punct("(")?;
            let param = scope.text_param(line)?;
            line.expect_punct(",")?;
            let class = scope.declared_class(line)?;
            line.expect_punct(")")?;
            Ok(Cond::TextEndsClass { param, class })
        }
        "begins" => {
            line.expect_punct("(")?;
            let param = scope.text_param(line)?;
            line.expect_punct(",")?;
            let text = line.stored_string("leading text (string)")?;
            line.expect_punct(")")?;
            Ok(Cond::TextStarts { param, text })
        }
        "true" => Ok(Cond::Const(true)),
        "false" => Ok(Cond::Const(false)),
        "starts" => {
            line.expect_punct("(")?;
            let (param, kind) = scope.frames_param(line, "Frames argument")?;
            line.expect_punct(",")?;
            let elems = parse_elems(line, scope, false)?.elems;
            require_single_frame(line, kind, elems.len())?;
            line.expect_punct(")")?;
            Ok(Cond::Starts { param, elems: line.store.slice(&elems) })
        }
        _ if scope.bound(&name).is_some() => parse_fixed_text_cond(line, scope, &name, &token),
        _ => parse_comparison(line, scope, &name, &token),
    }
}

fn parse_fixed_text_cond<'a>(
    line: &mut Line<'a>,
    scope: &Scope<'_, 'a>,
    name: &str,
    token: &Token,
) -> Parsed<Cond<'a>> {
    let elem = scope.fixed_bound(line, name, token)?;
    parse_text_equality(line, |text| Cond::FixedTextIs { elem, text })
}

enum Compared<'a> {
    Subject(Subject, EnumKind),
    Done(Cond<'a>),
}

fn parse_stem_field<'a>(line: &mut Line<'a>, of_folded: bool) -> Parsed<Compared<'a>> {
    line.expect_punct(".")?;
    let (field, token) = line.ident(if of_folded { "folded field" } else { "stem field" })?;
    if !of_folded && field == STEM_KIND_FIELD {
        return Ok(Compared::Subject(Subject::StemKind, EnumKind::PredKind));
    }
    if !of_folded && field == STEM_KOREAN_KIND_FIELD {
        return Ok(Compared::Subject(Subject::StemKoreanKind, EnumKind::PredKind));
    }
    if !of_folded && field == STEM_HUMBLE_FIELD {
        return Ok(Compared::Subject(Subject::StemHumble, EnumKind::Humble));
    }
    match StemPred::from_name(&field) {
        Some(pred) if of_folded => Ok(Compared::Done(Cond::FoldedIs(pred))),
        Some(pred) => Ok(Compared::Done(Cond::StemIs(pred))),
        None => {
            let known = name_list(StemPred::ALL.iter().map(|pred| pred.name()));
            let message = if of_folded {
                format!("unknown folded field `{field}`; possible fields: {known}")
            } else {
                format!("unknown stem field `{field}`; possible fields: {STEM_KIND_FIELD}, {STEM_KOREAN_KIND_FIELD}, {STEM_HUMBLE_FIELD}, {known}")
            };
            Err(line.error_at(&token, message))
        }
    }
}

fn compared_name<'a>(
    line: &mut Line<'a>,
    scope: &Scope<'_, 'a>,
    name: &str,
    token: &Token,
) -> Parsed<Compared<'a>> {
    match name {
        "stem" => parse_stem_field(line, false),
        "folded" => parse_stem_field(line, true),
        "tense" => Ok(Compared::Subject(Subject::Tense, EnumKind::Tense)),
        "register" => Ok(Compared::Subject(Subject::Register, EnumKind::Register)),
        _ => match scope.find(name) {
            Some((index, Param { kind: ParamKind::Enum(kind), .. })) => {
                Ok(Compared::Subject(Subject::Param(index), kind))
            }
            Some((index, Param { kind: ParamKind::Bool, .. })) => Ok(Compared::Done(Cond::Bool(index))),
            Some((param, Param { kind: ParamKind::Text, .. })) => {
                let is = |text| Cond::TextIs { param, text };
                Ok(Compared::Done(parse_text_equality(line, is)?))
            }
            Some(_) => Err(line.error_at(token, format!("`{name}` is Frames or Frame and cannot be compared"))),
            None => Err(line.error_at(token, format!("unknown name `{name}`"))),
        },
    }
}

fn parse_comparison<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, name: &str, token: &Token) -> Parsed<Cond<'a>> {
    let (subject, kind) = match compared_name(line, scope, name, token)? {
        Compared::Subject(subject, kind) => (subject, kind),
        Compared::Done(cond) => return Ok(cond),
    };
    parse_comparison_to(line, subject, kind)
}

fn parse_colon_values<'a>(line: &mut Line<'a>, subject: Subject, kind: EnumKind) -> Parsed<Cond<'a>> {
    let negated = line.eat_punct("!");
    let values = parse_enum_values(line, kind)?;
    let cond = match values.as_slice() {
        [value] => Cond::Is { subject, value: *value },
        _ => Cond::In { subject, values: line.store.slice(&values) },
    };
    Ok(negate_if(line.store, negated, cond))
}

fn parse_comparison_to<'a>(line: &mut Line<'a>, subject: Subject, kind: EnumKind) -> Parsed<Cond<'a>> {
    if line.eat_punct(":") {
        return parse_colon_values(line, subject, kind);
    }
    if line.eat_word("in") {
        let values = parse_enum_values(line, kind)?;
        return Ok(Cond::In { subject, values: line.store.slice(&values) });
    }
    let negated = line.expect_equality(EQUALITY_OR_IN)?;
    let (value_name, value_token) = line.ident(&format!("{} value", kind.name()))?;
    let Some(value) = EnumValue::from_name(kind, &value_name) else {
        return Err(line.unknown_value(&value_token, kind, &value_name));
    };
    Ok(negate_if(line.store, negated, Cond::Is { subject, value }))
}

fn negate_if<'a>(store: Store<'a>, negated: bool, cond: Cond<'a>) -> Cond<'a> {
    if negated { Cond::Not(store.one(cond)) } else { cond }
}

fn parse_text_equality<'a>(line: &mut Line<'a>, is: impl FnOnce(&'a str) -> Cond<'a>) -> Parsed<Cond<'a>> {
    let colon = line.eat_punct(":");
    let negated = if colon { line.eat_punct("!") } else { line.expect_equality(EQUALITY)? };
    let text = line.stored_string("string to compare")?;
    if colon && line.is_punct("|") {
        return Err(line.error_here(format!("one of {EQUALITY} expected (got `in`)")));
    }
    Ok(negate_if(line.store, negated, is(text)))
}

fn parse_branch<'a, T: Copy>(
    line: &mut Line<'a>,
    scope: &Scope<'_, 'a>,
    parse_side: fn(&mut Line<'a>, &Scope<'_, 'a>) -> Parsed<T>,
) -> Parsed<Branch<'a, T>> {
    let cond = parse_cond(line, scope)?;
    line.expect_punct("{")?;
    let then = parse_side(line, scope)?;
    line.expect_punct("}")?;
    line.expect_word("else")?;
    line.expect_punct("{")?;
    let otherwise = parse_side(line, scope)?;
    line.expect_punct("}")?;
    Ok(Branch { cond, then, otherwise })
}

fn parse_stem<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<StemExpr<'a>> {
    line.nested(|line| parse_stem_expr(line, scope))
}

fn parse_stem_expr<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<StemExpr<'a>> {
    let (name, token) = line.ident("stem expression")?;
    match name.as_str() {
        "stem" => Ok(StemExpr::Stem),
        "folded" => Ok(StemExpr::Folded),
        "past" => {
            line.expect_punct("(")?;
            line.expect_word("stem")?;
            line.expect_punct(")")?;
            Ok(StemExpr::PastStem)
        }
        "negated_copula" => Ok(StemExpr::NegatedCopula),
        "copula_past_stem" => parse_copula_past_stem(line, scope),
        "if" => {
            let branch = parse_branch(line, scope, parse_stem)?;
            Ok(StemExpr::If(line.store.one(branch)))
        }
        _ => Err(line.error_at(
            &token,
            format!(
                "not a stem expression `{name}`; possible expressions: stem, folded, past(stem), negated_copula, copula_past_stem(text argument), if … {{ }} else {{ }}"
            ),
        )),
    }
}

fn parse_copula_past_stem<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<StemExpr<'a>> {
    line.expect_punct("(")?;
    let param = scope.text_param(line)?;
    line.expect_punct(")")?;
    Ok(StemExpr::CopulaPast(param))
}

fn parse_qualified<T: SchemaEnum>(line: &mut Line) -> Parsed<T> {
    let kind = T::KIND;
    let (kind_name, kind_token) = line.ident(&format!("{}.value", kind.name()))?;
    if kind_name != kind.name() {
        return Err(line.error_at(&kind_token, format!("`{}.value` expected (got `{kind_name}`)", kind.name())));
    }
    line.expect_punct(".")?;
    let (name, token) = line.ident(&format!("{} value", kind.name()))?;
    match EnumValue::from_name(kind, &name).and_then(EnumValue::get::<T>) {
        Some(value) => Ok(value),
        None => Err(line.unknown_value(&token, kind, &name)),
    }
}

fn parse_tense_arg(line: &mut Line) -> Parsed<TenseArg> {
    if line.eat_word("tense") {
        return Ok(TenseArg::Context);
    }
    Ok(TenseArg::Fixed(parse_qualified::<Tense>(line)?))
}

fn parse_register_arg(line: &mut Line) -> Parsed<RegisterArg> {
    if line.eat_word("register") {
        return Ok(RegisterArg::Context);
    }
    Ok(RegisterArg::Fixed(parse_qualified::<Register>(line)?))
}

fn parse_suffix<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<Suffix<'a>> {
    if matches!(line.peek(), Some(Tok::Str(_))) {
        return Ok(Suffix::Literal(line.stored_string("suffix to attach (string)")?));
    }
    let (name, token) = line.ident("suffix to attach (string or .text of Fixed)")?;
    Ok(Suffix::FixedText(scope.fixed_bound(line, &name, &token)?))
}

fn is_arg_boundary(tok: Option<&Tok>) -> bool {
    matches!(tok, Some(Tok::Punct(punct)) if *punct == "," || *punct == ")")
}

fn parse_qualified_enum<'a>(line: &mut Line<'a>, kind: EnumKind) -> Parsed<ArgValue<'a>> {
    line.at += 2;
    let (name, token) = line.ident(&format!("{} value", kind.name()))?;
    match EnumValue::from_name(kind, &name) {
        Some(value) => Ok(ArgValue::Enum(value)),
        None => Err(line.unknown_value(&token, kind, &name)),
    }
}

fn is_payload_access(line: &Line) -> bool {
    matches!(line.peek_nth(1), Some(Tok::Punct(".")))
        && matches!(line.peek_nth(2), Some(Tok::Ident(field)) if field == PAYLOAD_FIELD)
}

fn parse_payload_arg<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<ArgValue<'a>> {
    let (name, token) = line.ident("name bound to a Frame")?;
    line.expect_punct(".")?;
    line.expect_word(PAYLOAD_FIELD)?;
    let Some((elem, bound)) = scope.bound(&name) else {
        return Err(line.error_at(&token, format!("unknown name `{name}`")));
    };
    match bound.tag.payload() {
        [PayloadKind::Enum(kind)] => Ok(ArgValue::Payload { elem, kind: *kind }),
        _ => Err(line.error_at(&token, format!("`{name}` is not a Frame with one enum payload, so `.{PAYLOAD_FIELD}` cannot be read"))),
    }
}

fn parse_arg_value<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<ArgValue<'a>> {
    if matches!(line.peek(), Some(Tok::Ident(name)) if scope.bound(name).is_some()) && is_payload_access(line) {
        return parse_payload_arg(line, scope);
    }
    if let Some(Tok::Ident(name)) = line.peek().cloned() {
        if name == TEXT_ARG_KEYWORD && matches!(line.peek_nth(1), Some(Tok::Punct("("))) {
            line.at += 2;
            let text = parse_text(line, scope)?;
            line.expect_punct(")")?;
            return Ok(ArgValue::Text(text));
        }
        if let Some((index, _)) = scope.bound(&name)
            && is_arg_boundary(line.peek_nth(1))
        {
            line.at += 1;
            return Ok(ArgValue::Frame(index));
        }
        if let Some(kind) = EnumKind::from_name(&name)
            && matches!(line.peek_nth(1), Some(Tok::Punct(".")))
        {
            return parse_qualified_enum(line, kind);
        }
        if let Some((index, param)) = scope.find(&name)
            && param.kind != ParamKind::Bool
            && is_arg_boundary(line.peek_nth(1))
        {
            line.at += 1;
            return Ok(ArgValue::Param(index));
        }
        if scope.tail == Some(name.as_str()) && is_arg_boundary(line.peek_nth(1)) {
            line.at += 1;
            return Ok(ArgValue::Tail);
        }
    }
    Ok(ArgValue::Bool(parse_cond(line, scope)?))
}

fn parse_call<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<&'a TableCall<'a>> {
    let origin = scope.origin;
    let (table, _) = line.ident("table name")?;
    line.expect_punct("(")?;
    let mut stem = None;
    let mut context = CallContext::INHERITED;
    let mut args = Vec::new();
    let mut first = true;
    while !line.is_punct(")") {
        if !first {
            line.expect_punct(",")?;
        }
        first = false;
        let (key, _) = line.ident("argument name")?;
        line.expect_punct("=")?;
        match key.as_str() {
            "stem" => stem = Some(parse_stem(line, scope)?),
            "tense" => context.tense = parse_tense_arg(line)?,
            "register" => context.register = parse_register_arg(line)?,
            _ => {
                let value = parse_arg_value(line, scope)?;
                args.push(CallArg { param: line.store.text(&key), value });
            }
        }
    }
    line.expect_punct(")")?;
    line.expect_punct("?")?;
    let store = line.store;
    let table = store.text(&table);
    let (tense, register) = (context.tense, context.register);
    let args = store.slice(&args);
    Ok(store.one(TableCall { origin, table, index: UNRESOLVED_TABLE, stem, tense, register, args }))
}

struct CallContext {
    tense: TenseArg,
    register: RegisterArg,
}

impl CallContext {
    const INHERITED: CallContext = CallContext { tense: TenseArg::Context, register: RegisterArg::Context };
}

fn parse_operand<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<TextExpr<'a>> {
    let (name, token) = line.ident("text expression")?;
    if let Some(operand) = OPERANDS.iter().find(|operand| operand.name == name) {
        return operand.parse(line, scope);
    }
    match name.as_str() {
        "space" => Ok(TextExpr::Space),
        "call" => Ok(TextExpr::Call(parse_call(line, scope)?)),
        _ if scope.bound(&name).is_some() => Ok(TextExpr::FixedText(scope.fixed_bound(line, &name, &token)?)),
        _ if matches!(scope.find(&name), Some((_, Param { kind: ParamKind::Text, .. }))) => {
            let (index, _) = scope.find(&name).expect("matched above");
            Ok(TextExpr::TextParam(index))
        }
        "replace_end" => REPLACE_END.parse(line, scope),
        "if" => {
            let branch = parse_branch(line, scope, parse_text)?;
            Ok(TextExpr::If(line.store.one(branch)))
        }
        _ => parse_text_op(line, scope, &name, &token),
    }
}

fn parse_text_op<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, name: &str, token: &Token) -> Parsed<TextExpr<'a>> {
    let Some(op) = TextOp::from_name(name) else {
        let known = name_list(TextOp::ALL.iter().map(|op| op.name()));
        let message = format!("unknown operation `{name}`; possible operations: {OPERATION_LIST}{known}");
        return Err(line.error_at(token, message));
    };
    line.expect_punct("(")?;
    let stem = parse_stem(line, scope)?;
    let suffix = if op.takes_suffix() {
        line.expect_punct(",")?;
        Some(parse_suffix(line, scope)?)
    } else {
        None
    };
    line.expect_punct(")")?;
    Ok(TextExpr::Op { op, stem, suffix })
}

#[derive(Clone, Copy)]
enum ArgShape {
    Text,
    Stem,
    Leave,
    TenseArg,
    Word(&'static str),
    Str(&'static str),
}

use ArgShape as A;

enum Part<'a> {
    Text(&'a TextExpr<'a>),
    Stem(StemExpr<'a>),
    Leave(Leave),
    Tense(TenseArg),
    Str(&'a str),
}

struct Parts<'a>(std::collections::VecDeque<Part<'a>>);

macro_rules! part_accessors {
    ($($method:ident, $variant:ident, $shape:literal => $ty:ty;)*) => {
        $(
            fn $method(&mut self) -> $ty {
                match self.next() {
                    Part::$variant(part) => part,
                    _ => unreachable!("the argument shape is {}", $shape),
                }
            }
        )*
    };
}

impl<'a> Parts<'a> {
    fn next(&mut self) -> Part<'a> {
        self.0.pop_front().expect("the argument shape produced this part")
    }

    part_accessors! {
        text, Text, "Text" => &'a TextExpr<'a>;
        stem, Stem, "Stem" => StemExpr<'a>;
        leave, Leave, "Leave" => Leave;
        tense, Tense, "TenseArg" => TenseArg;
        string, Str, "Str" => &'a str;
    }
}

impl ArgShape {
    fn parse<'a>(self, line: &mut Line<'a>, scope: &Scope<'_, 'a>, parts: &mut Parts<'a>) -> Parsed<()> {
        let part = match self {
            ArgShape::Text => {
                let text = parse_text(line, scope)?;
                Part::Text(line.store.one(text))
            }
            ArgShape::Stem => Part::Stem(parse_stem(line, scope)?),
            ArgShape::Leave => Part::Leave(parse_leave(line, scope)?),
            ArgShape::TenseArg => Part::Tense(parse_tense_arg(line)?),
            ArgShape::Word(word) => return line.expect_word(word).map(drop),
            ArgShape::Str(what) => Part::Str(line.stored_string(what)?),
        };
        parts.0.push_back(part);
        Ok(())
    }
}

struct Operand {
    name: &'static str,
    shape: &'static [ArgShape],
    build: Build,
}

impl Operand {
    fn parse<'a>(&self, line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<TextExpr<'a>> {
        line.expect_punct("(")?;
        let mut parts = Parts(Default::default());
        for (index, shape) in self.shape.iter().enumerate() {
            if index > 0 {
                line.expect_punct(",")?;
            }
            shape.parse(line, scope, &mut parts)?;
        }
        line.expect_punct(")")?;
        Ok((self.build)(&mut parts))
    }
}

const OPERATION_LIST: &str = concat!(
    "literal, space, declarative_plain_text, adnominal, quotative_declarative_plain, ",
    "embedded_question, embedded_question_prospective, josa_ro, ",
    "josa, word_tail, call, replace_end, if, "
);
const WITH_CODA_LABEL: &str = "text with coda (string)";
const WITHOUT_CODA_LABEL: &str = "text without coda (string)";
const FROM_LABEL: &str = "suffix to replace (string)";
const TO_LABEL: &str = "new suffix (string)";
const TENSED_STEM: &[ArgShape] = &[A::Stem, A::Word("tense")];
const JOSA_SHAPE: &[ArgShape] = &[A::Text, A::Str(WITH_CODA_LABEL), A::Str(WITHOUT_CODA_LABEL)];
const REPLACE_SHAPE: &[ArgShape] = &[A::Text, A::Str(FROM_LABEL), A::Str(TO_LABEL)];

type Build = for<'a> fn(&mut Parts<'a>) -> TextExpr<'a>;

const fn operand(name: &'static str, shape: &'static [ArgShape], build: Build) -> Operand {
    Operand { name, shape, build }
}

const REPLACE_END: Operand = operand("replace_end", REPLACE_SHAPE, replace_end);

const OPERANDS: &[Operand] = &[
    operand("literal", &[A::Str("string")], |a| TextExpr::Literal(a.string())),
    operand("declarative_plain_text", TENSED_STEM, declarative_plain_text),
    operand("adnominal", &[A::Stem, A::TenseArg], adnominal),
    operand("embedded_question", TENSED_STEM, |a| embedded_question(a, false)),
    operand("embedded_question_prospective", TENSED_STEM, |a| embedded_question(a, true)),
    operand("quotative_declarative_plain", TENSED_STEM, quotative_declarative_plain),
    operand("josa_ro", &[A::Text], |a| TextExpr::JosaRo(a.text())),
    operand("josa", JOSA_SHAPE, josa),
    operand("word_tail", &[A::Leave], |a| TextExpr::WordTail { frames: a.leave() }),
];

fn declarative_plain_text<'a>(parts: &mut Parts<'a>) -> TextExpr<'a> {
    TextExpr::DeclarativePlainText(parts.stem())
}

fn quotative_declarative_plain<'a>(parts: &mut Parts<'a>) -> TextExpr<'a> {
    TextExpr::QuotativeDeclarativePlain(parts.stem())
}

fn adnominal<'a>(parts: &mut Parts<'a>) -> TextExpr<'a> {
    TextExpr::Adnominal { stem: parts.stem(), tense: parts.tense() }
}

fn embedded_question<'a>(parts: &mut Parts<'a>, prospective: bool) -> TextExpr<'a> {
    TextExpr::EmbeddedQuestion { stem: parts.stem(), prospective }
}

fn josa<'a>(parts: &mut Parts<'a>) -> TextExpr<'a> {
    TextExpr::Josa { base: parts.text(), with_coda: parts.string(), without_coda: parts.string() }
}

fn replace_end<'a>(parts: &mut Parts<'a>) -> TextExpr<'a> {
    TextExpr::ReplaceEnd { text: parts.text(), from: parts.string(), to: parts.string() }
}

fn parse_text<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<TextExpr<'a>> {
    line.nested(|line| parse_text_chain(line, scope))
}

fn concat<'a>(store: Store<'a>, mut parts: Vec<TextExpr<'a>>) -> TextExpr<'a> {
    if parts.len() == 1 { parts.remove(0) } else { TextExpr::Concat(store.slice(&parts)) }
}

fn parse_text_chain<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<TextExpr<'a>> {
    let mut parts = vec![parse_operand(line, scope)?];
    while line.eat_punct("++") {
        parts.push(parse_operand(line, scope)?);
    }
    Ok(concat(line.store, parts))
}

fn is_reserved_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
        || EXPRESSION_KEYWORDS.contains(&name)
        || OPERANDS.iter().any(|operand| operand.name == name)
}

fn is_snake_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        && !name.starts_with(|ch: char| ch.is_ascii_digit())
}

fn declare_params<'a>(store: Store<'a>, columns: &[(String, ParamKind)]) -> Result<Vec<Param<'a>>, String> {
    let mut params: Vec<Param<'a>> = Vec::new();
    for (name, kind) in columns {
        if !is_snake_name(name) || is_reserved_name(name) {
            return Err(format!("cannot be used as an argument name `{name}`"));
        }
        if params.iter().any(|param| param.name == name.as_str()) {
            return Err(format!("duplicate argument `{name}`"));
        }
        if params.len() >= MAX_INDEXED {
            return Err(format!("too many arguments (at most {MAX_INDEXED})"));
        }
        params.push(Param { name: store.text(name), kind: *kind });
    }
    Ok(params)
}

struct TableHead<'a> {
    name: &'a str,
    context: Context,
    params: Vec<Param<'a>>,
    entry: bool,
}

fn declare_table<'a>(store: Store<'a>, input: &TableInput) -> Result<TableHead<'a>, String> {
    let name = input.name.as_str();
    if !is_snake_name(name) {
        return Err(format!("a table name is [a-z0-9_]: `{name}`"));
    }
    let context = input.kind;
    let params = declare_params(store, &input.params)?;
    let wanted = context.returns();
    if input.result != wanted {
        return Err(format!("{} table returns {} (got `{}`)", context.keyword(), wanted.keyword(), input.result.keyword()));
    }
    Ok(TableHead { name: store.text(name), context, params, entry: input.entry })
}

enum Progress<'a> {
    Header,
    Emitted(TextExpr<'a>),
    Done(Outcome<'a>),
}

struct RowBuilder<'a> {
    id: &'a str,
    origin: Origin<'a>,
    frames: Option<FramesMatch<'a>>,
    guards: Vec<Cond<'a>>,
    progress: Progress<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq, strum::IntoStaticStr, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum RowKeyword {
    Emit,
    Select,
    Leave,
    Call,
    Fail,
}

fn stage_accepts(progress: &Progress, wanted: RowKeyword) -> bool {
    use RowKeyword as K;
    matches!(
        (progress, wanted),
        (Progress::Header, K::Emit | K::Select | K::Call | K::Fail) | (Progress::Emitted(_), K::Leave)
    )
}

fn stage_message(progress: &Progress, wanted: RowKeyword) -> String {
    let wanted = <&str>::from(wanted);
    match progress {
        Progress::Header => {
            format!("`{wanted}` cannot come here (order: emit/select register/call rust/fail)")
        }
        Progress::Emitted(_) => format!("the line after `emit` is `leave` (got `{wanted}`)"),
        Progress::Done(_) => format!("only `}}` follows the result (got `{wanted}`)"),
    }
}

fn expect_stage(line: &Line, builder: &RowBuilder, keyword: &Token, wanted: RowKeyword) -> Parsed<()> {
    if stage_accepts(&builder.progress, wanted) {
        return Ok(());
    }
    Err(line.error_at(keyword, stage_message(&builder.progress, wanted)))
}

struct MatchAlts<'p, I> {
    param: &'p str,
    sites: &'p [(usize, (usize, usize))],
    lines: I,
    framing: Framing,
}

fn parse_match_alts<'a>(
    store: Store<'a>,
    file: &'a str,
    builder: &mut RowBuilder<'a>,
    scope: &Scope<'_, 'a>,
    MatchAlts { param, sites, lines, framing }: MatchAlts<'_, impl Iterator<Item = Parsed<Line<'a>>>>,
) -> Parsed<()> {
    if builder.frames.is_some() {
        return Err(site_error(file, sites[0], "one `match` per row"));
    }
    let (param, kind) = scope.frames_named(param).map_err(|message| site_error(file, sites[0], message))?;
    let mut alts = Vec::new();
    for line in lines {
        let mut line = line?;
        let parsed = parse_framed(&mut line, scope, kind == ParamKind::Frames, framing)?;
        line.finish()?;
        require_single_frame(&line, kind, parsed.elems.len())?;
        alts.push(FramesAlt { elems: store.slice(&parsed.elems), tail: parsed.tail });
    }
    check_alt_binds(file, sites, &alts)?;
    builder.frames = Some(FramesMatch { param, alts: store.slice(&alts) });
    Ok(())
}

fn check_alt_binds<'a>(file: &str, sites: &[(usize, (usize, usize))], alts: &[FramesAlt<'a>]) -> Parsed<()> {
    let first = &alts[0];
    for (alt, &site) in alts.iter().zip(sites).skip(1) {
        let width = first.elems.len().max(alt.elems.len());
        let same_binds = (0..width).all(|index| {
            let (left, right) = (first.elems.get(index), alt.elems.get(index));
            let bind = |elem: Option<&FrameElem<'a>>| elem.and_then(|found| found.bind);
            bind(left) == bind(right) && (bind(left).is_none() || left.map(|e| e.tag) == right.map(|e| e.tag))
        });
        if !same_binds || alt.tail != first.tail {
            return Err(site_error(file, site, "each alternative must bind the same name and the same Frame at the same position, with the same tail name"));
        }
    }
    Ok(())
}

fn parse_leave(line: &mut Line, scope: &Scope) -> Parsed<Leave> {
    if line.eat_punct("[") {
        line.expect_punct("]")?;
        return Ok(Leave::Consumed);
    }
    let (name, token) = line.ident("leave target")?;
    if let Some((index, param)) = scope.find(&name) {
        return match param.kind {
            ParamKind::Frames => Ok(Leave::Param(index)),
            ParamKind::Frame | ParamKind::Bool | ParamKind::Text | ParamKind::Enum(_) => {
                Err(line.error_at(&token, format!("`{name}` is not a Frames argument")))
            }
        };
    }
    match scope.tail {
        Some(tail) if tail == name => Ok(Leave::Tail),
        _ => Err(line.error_at(&token, format!("a `leave` target is one of a Frames argument, the tail name of the pattern, or `[]`: `{name}`"))),
    }
}

fn parse_bridge_arg<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, wanted: BridgeParam) -> Parsed<BridgeArg<'a>> {
    match wanted {
        BridgeParam::Frames => Ok(BridgeArg::Frames(parse_leave(line, scope)?)),
        BridgeParam::Text => Ok(BridgeArg::Text(parse_text(line, scope)?)),
        BridgeParam::Tense => Ok(BridgeArg::Tense(parse_tense_arg(line)?)),
        BridgeParam::Register => Ok(BridgeArg::Register(parse_register_arg(line)?)),
    }
}

fn parse_bridge_call<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>) -> Parsed<Outcome<'a>> {
    line.expect_word("rust")?;
    let (name, token) = line.ident("Rust function name")?;
    let Some(function) = Bridge::from_name(&name) else {
        let known = name_list(Bridge::ALL.iter().map(|bridge| bridge.name()));
        return Err(line.error_at(&token, format!("unregistered Rust bridge `{name}`; registered bridges: {known}")));
    };
    line.expect_punct("(")?;
    let mut args = Vec::new();
    for (index, wanted) in function.params().iter().enumerate() {
        if index > 0 {
            line.expect_punct(",")?;
        }
        args.push(parse_bridge_arg(line, scope, *wanted)?);
    }
    line.expect_punct(")")?;
    line.finish()?;
    Ok(Outcome::Bridge { function, args: line.store.slice(&args) })
}

fn registers_covered_without_guard(arms: &[Arm]) -> Vec<EnumValue> {
    arms.iter().filter(|arm| arm.cond.is_none()).flat_map(|arm| arm.registers.iter().copied()).collect()
}

fn select_outcome<'a>(line: &Line<'a>, close: &Token, arms: &[Arm<'a>]) -> Parsed<Outcome<'a>> {
    let covered = registers_covered_without_guard(arms);
    if let Some(missing) = EnumKind::Register.variant_names().iter().find(|name| {
        !covered.iter().any(|value| value.name() == **name)
    }) {
        let message = format!("select register has no unconditional `{missing}` variant (each register needs one)");
        return Err(line.error_at(close, message));
    }
    Ok(Outcome::Select(line.store.slice(arms)))
}

type ArmHead<'a> = (usize, Vec<EnumValue>, Option<Cond<'a>>);

fn parse_arm_head<'a>(line: &mut Line<'a>, scope: &Scope<'_, 'a>, guard_words: &[&str]) -> Parsed<ArmHead<'a>> {
    let registers_at = line.at;
    let registers = parse_enum_values(line, EnumKind::Register)?;
    let guarded = guard_words.iter().any(|word| line.eat_word(word));
    let cond = if guarded { Some(parse_cond(line, scope)?) } else { None };
    line.expect_punct("=>")?;
    Ok((registers_at, registers, cond))
}

fn reject_unreachable_arm(line: &Line, arms: &[Arm], registers_at: usize, registers: &[EnumValue]) -> Parsed<()> {
    let covered = registers_covered_without_guard(arms);
    if registers.iter().all(|register| covered.contains(register)) {
        let token = line.tokens[registers_at].clone();
        return Err(line.error_at(&token, "an earlier variant already takes this register unconditionally (unreachable variant)"));
    }
    Ok(())
}

type TextReader = for<'a, 'b, 'c> fn(&'c mut Line<'a>, &Scope<'b, 'a>) -> Parsed<TextExpr<'a>>;

#[derive(Clone, Copy)]
struct Reading {
    text: TextReader,
    paren_leave: bool,
}

fn parse_row_body<'a>(
    line: &mut Line<'a>,
    builder: &mut RowBuilder<'a>,
    scope: &Scope<'_, 'a>,
    (keyword, token, reading): (RowKeyword, &Token, Reading),
) -> Parsed<()> {
    use RowKeyword as K;
    match keyword {
        K::Select => unreachable!("callers open select themselves"),
        K::Emit if scope.context == Context::Ending => {
            let text = (reading.text)(line, scope)?;
            line.finish()?;
            builder.progress = Progress::Done(Outcome::Text(text));
            Ok(())
        }
        K::Call if scope.context == Context::Ending => {
            Err(line.error_at(token, "call rust cannot be used in an ending table"))
        }
        K::Emit => {
            let text = (reading.text)(line, scope)?;
            line.finish()?;
            builder.progress = Progress::Emitted(text);
            Ok(())
        }
        K::Leave => {
            let Progress::Emitted(text) = builder.progress_take() else { unreachable!("stage checked") };
            let wrapped = reading.paren_leave && line.eat_punct("(");
            let leave = parse_leave(line, scope)?;
            if wrapped {
                line.expect_punct(")")?;
            }
            line.finish()?;
            builder.progress = Progress::Done(Outcome::Emit { text, leave });
            Ok(())
        }
        K::Call if line.is_word("rust") => {
            builder.progress = Progress::Done(parse_bridge_call(line, scope)?);
            Ok(())
        }
        K::Call => {
            let delegated = parse_call(line, scope)?;
            line.finish()?;
            builder.progress = Progress::Done(Outcome::Delegate(delegated));
            Ok(())
        }
        K::Fail => {
            line.finish()?;
            builder.progress = Progress::Done(Outcome::Fail);
            Ok(())
        }
    }
}

impl<'a> RowBuilder<'a> {
    fn progress_take(&mut self) -> Progress<'a> {
        std::mem::replace(&mut self.progress, Progress::Header)
    }
}

fn close_row<'a>(store: Store<'a>, file: &str, last: (usize, (usize, usize)), builder: RowBuilder<'a>) -> Parsed<Row<'a>> {
    match builder.progress {
        Progress::Done(outcome) => Ok(Row {
            id: builder.id,
            origin: builder.origin,
            frames: builder.frames,
            guards: store.slice(&builder.guards),
            outcome,
        }),
        Progress::Emitted(_) => Err(site_error(file, last, "no `leave` after `emit`")),
        Progress::Header => {
            let message = format!("row {} needs one of emit, select register, call rust, fail", builder.id);
            Err(site_error(file, last, message))
        }
    }
}

fn guard_cond<'a>(store: Store<'a>, guard: &Guard, atom_cond: &dyn Fn(&Clause) -> Parsed<Cond<'a>>) -> Parsed<Cond<'a>> {
    let members = |parts: &[Guard]| parts.iter().map(|part| guard_cond(store, part, atom_cond)).collect::<Parsed<Vec<_>>>();
    match guard {
        Guard::Atom(atom) => atom_cond(atom),
        Guard::Not(inner) => Ok(Cond::Not(store.one(guard_cond(store, inner, atom_cond)?))),
        Guard::And(parts) => Ok(joined(store, Junction::And, members(parts)?)),
        Guard::Or(parts) => Ok(joined(store, Junction::Or, members(parts)?)),
    }
}

fn scope_of<'s, 'a>(head: &'s TableHead<'a>, classes: &'s ClassProgram, builder: &RowBuilder<'a>) -> Scope<'s, 'a> {
    let binds = builder.frames.map_or(&[][..], |frames| frames.first().elems);
    let tail = builder.frames.and_then(|frames| frames.first().tail);
    Scope { params: &head.params, classes, context: head.context, origin: builder.origin, binds, tail }
}

fn build_row<'a>(
    store: Store<'a>,
    file: &'a str,
    head: &TableHead<'a>,
    classes: &ClassProgram,
    input: &RowInput,
    starts: &Rc<LineStarts>,
) -> Parsed<Row<'a>> {
    decl::row_from_decl(store, file, (head, classes), (input, starts))
}

pub fn build_table<'a>(
    store: Store<'a>,
    file: &str,
    input: &TableInput,
    classes: &ClassProgram,
) -> Result<Table<'a>, Vec<SyntaxError>> {
    let head = declare_table(store, input).map_err(|message| {
        vec![SyntaxError::new(file, input.line, (input.name_column, input.name.len()), message)]
    })?;
    let stored_file = store.text(file);
    let origin = Origin { file: stored_file, line: input.line as u32, column: input.column as u32 };
    let mut rows = Vec::new();
    let mut errors = Vec::new();
    for row in &input.rows {
        match build_row(store, stored_file, &head, classes, row, &input.starts) {
            Ok(built) => rows.push(built),
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    Ok(Table {
        name: head.name,
        origin,
        context: head.context,
        params: store.slice(&head.params),
        returns: head.context.returns(),
        entry: head.entry,
        rows: store.slice(&rows),
    })
}
