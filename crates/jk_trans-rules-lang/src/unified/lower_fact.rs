use std::collections::hash_map::Entry;

use crate::census;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use jk_trans_rules_ir::fact_ir::{
    Anchor, Dir, EnumDecl, EnumId, Expr, FactDef, FactId, FactTable, FactTy, HitSeq, KindMask, MAX_ENUM_VARIANTS,
    MAX_LAZY_FACTS, NativeDecl, NativeKind, NativeRead, Part, Pick, Rel, ScanDef, ScanId, ScanResult, Scope, SeqMode, TokAll,
    TokTest, WalkRule,
};
use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_rules_ir::limits::MAX_WALK_RULES;
use jk_trans_rules_ir::rewrite_syntax::token_cond::{Cond, Key, Kind};
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::{AtomIR, CondIR, TestIR};

use super::admit::Admitted;
use super::admit_context::{ContextItem, admit_context};
use super::cursor::Cursor;
use super::error::{FileError, Span, UnifiedError};
use super::lexer::{before_collapse, collapse_spaces, top_mask};
use super::hir::{ExternDecl, FactDecl, File, Purity, ScanDecl};
use super::lower_rewrite::{SEG_FRAME, TOK_FRAME, check_extern_frame};
use super::names::{camel_case, is_identifier};
use crate::cst::SourceSpan;
use crate::cond_grammar;
use crate::table_lint::{CONTRADICTORY_CONDITION, cond_contradictory, conjunction_contradictory};
use crate::cond_parse::{Lookup, dnf_of_alts};
use crate::cond_profile::FACT;
use crate::cond_tree::{CondGrammar, Junction, parse_or};

const BOOL_TYPE: &str = "bool";
const OPTION_PREFIX: &str = "Option<";
const NONE_VARIANT: &str = "None";
const SELF_TYPE_KEYWORD: &str = "Self";
const ENUM_KIND: &str = "enum";
const DEFAULT_ENUM_PATH: &str = "grammar";
const SEG_PARAM_TYPE: &str = "Seg";
const SEG_UNIT: &str = "seg";
const TOK_UNIT: &str = "tok";
const SKIP_KEYWORD: &str = "skip";
const ONCE_KEYWORD: &str = "once";
const ELSE_KEYWORD: &str = "else";
const SCAN_KEYWORDS: [&str; 8] = ["from", "limit", "stop", SKIP_KEYWORD, ONCE_KEYWORD, "find", ELSE_KEYWORD, "yield"];
const SEG_FIND_FORM_MESSAGE: &str = "a segment scan is `find first <cond>`";
const ONCE_PLACEMENT_MESSAGE: &str = "`once` is used only right after a `skip expr` clause (no other clause between them)";
const ELSE_PLACEMENT_MESSAGE: &str =
    "the result of this scan cannot hold `else` (`else yes|no` is only for a seg scan that returns a bool value. Seg scans and token scans have none)";
const SEG_IF_KEYWORDS: [&str; 3] = ["if", "then", "else"];
const SEG_NONE_WORD: &str = "none";
const YIELD_SELF: &str = "self";
const WALK_READER: Scope = Scope::Seg;

pub struct FactSource<'f> {
    pub label: &'f str,
    pub file: &'f File,
}

struct Ctx<'s, 'l> {
    store: Store<'s>,
    lookup: Lookup<'l, 's>,
    facts: HashMap<String, FactId>,
    scans: HashMap<String, ScanId>,
    fact_variants: HashMap<String, String>,
    scan_variants: HashMap<String, String>,
    seg_scans: HashSet<String>,
    natives: Vec<NativeDecl>,
    enums: Vec<EnumDecl>,
    fact_tys: Vec<FactTy>,
    fact_scopes: Vec<Scope>,
    scan_scopes: Vec<Scope>,
}

struct Declaration<'a> {
    label: &'a str,
    at: Span,
}

struct DeclaredReads {
    label: String,
    at: Vec<Span>,
    native: usize,
    names: Vec<String>,
}

struct Pending {
    label: String,
    decl: FactDecl,
    ty: FactTy,
    scope: Scope,
}

impl<'s> Ctx<'s, '_> {
    fn fact_ty(&self, text: &str) -> Result<FactTy, String> {
        let text = text.trim();
        if text == BOOL_TYPE {
            return Ok(FactTy::Bool);
        }
        if text == SEG_PARAM_TYPE {
            return Ok(FactTy::Seg);
        }
        let (name, optional) = match text.strip_prefix(OPTION_PREFIX).and_then(|rest| rest.strip_suffix('>')) {
            Some(inner) => (inner.trim(), true),
            None => (text, false),
        };
        match self.enums.iter().position(|decl| decl.name == name) {
            Some(id) if optional => Ok(FactTy::OptEnum(id as EnumId)),
            Some(id) => Ok(FactTy::Enum(id as EnumId)),
            None => Err(format!("type `{text}` must be bool, Seg or an enum declared with `extern enum` (`Option<…>` allowed)")),
        }
    }

    fn rel(&self, word: &str) -> Option<Rel> {
        if let Some(rel) = Rel::of_word(word) {
            return Some(rel);
        }
        if let Some(&id) = self.facts.get(word)
            && self.fact_tys.get(usize::from(id)) == Some(&FactTy::Seg)
        {
            return Some(Rel::Ref(id));
        }
        if self.seg_scans.contains(word) {
            return self.scans.get(word).map(|&id| Rel::Scan(id));
        }
        None
    }

    fn rel_target_scope(&self, rel: Rel) -> Option<Scope> {
        match rel {
            Rel::Ref(id) => self.fact_scopes.get(usize::from(id)).copied(),
            Rel::Scan(id) => self.scan_scopes.get(usize::from(id)).copied(),
            _ => None,
        }
    }

    fn check_read(&self, reader: Scope, name: &str, target: Scope, redirects_line: bool) -> Result<(), String> {
        if reader.can_read(target, redirects_line) {
            return Ok(());
        }
        let (target, reader) = (target.word(), reader.word());
        Err(format!("the scope of `{name}` is {target} (a line scope cannot be read at a REL position that gets the value back; reader scope {reader})"))
    }

    fn check_rel_read(&self, reader: Scope, name: &str, rel: Rel) -> Result<(), String> {
        match self.rel_target_scope(rel) {
            Some(target) => self.check_read(reader, name, target, false),
            None => Ok(()),
        }
    }

    fn native(&self, name: &str, kind: NativeKind) -> Option<u16> {
        self.natives.iter().filter(|native| native.kind == kind).position(|native| native.name == name).map(|index| index as u16)
    }

    fn native_read(&self, name: &str) -> Option<NativeRead> {
        let fact = self.facts.get(name).map(|&id| NativeRead::Fact(id));
        fact.or_else(|| self.scans.get(name).map(|&id| NativeRead::Scan(id)))
    }

    fn native_dependencies(&self, name: &str, kind: NativeKind) -> Vec<Node> {
        let declared = self.natives.iter().filter(|native| native.kind == kind && native.name == name);
        declared.flat_map(|native| native.reads.iter().copied().map(Node::of_read)).collect()
    }

    fn cond<'t>(&self, text: &'t str) -> Result<CondIR<'s>, Fault<'t>> {
        let _reading = census::reading("fact", text);
        let cell = text.trim();
        let whole = |message: String| Fault { message, at: text };
        let placed = |message: String, span: Option<SourceSpan>| {
            let value = span.and_then(|span| cell.get(span.start as usize..span.end as usize));
            Fault { message, at: value.filter(|value| !value.is_empty()).unwrap_or(text) }
        };
        let expr = cond_grammar::cell(cell, FACT).map_err(|diag| placed(diag.message, Some(diag.span)))?;
        let terms = dnf_of_alts(&expr.alts, self.lookup, self.store)
            .map_err(|reject| placed(reject.message, reject.span))?;
        let mut rows: Vec<&'s [AtomIR<'s>]> = Vec::new();
        for term in &terms {
            let mut atoms = Vec::new();
            for cond in term {
                atoms.push(self.atom(cond).map_err(whole)?);
            }
            rows.push(self.store.slice(&atoms));
        }
        let cond = CondIR { terms: self.store.slice(&rows) };
        if cond_contradictory(&cond) {
            return Err(whole(CONTRADICTORY_CONDITION.to_owned()));
        }
        Ok(cond)
    }

    fn atom(&self, cond: &Cond<'s>) -> Result<AtomIR<'s>, String> {
        let test = if let Some(set) = FormSet::of_condition(&cond.kind) {
            TestIR::Form(set)
        } else {
            match &cond.kind {
                Kind::Field(key, patterns) if !matches!(key, Key::Dict | Key::DictExact | Key::OriginSurface | Key::Extern) => {
                    TestIR::Field { key: *key, patterns: self.store.slice_from_iter(patterns.iter().cloned()) }
                }
                Kind::Contains(key, texts) => TestIR::Contains { key: *key, texts: self.store.slice(texts) },
                Kind::Class { key, mask, set, min, max, span } => {
                    TestIR::Class { key: *key, mask: *mask, set, min: *min, max: *max, span: *span }
                }
                _ => return Err("a fact token condition uses only s l lb k p f t fk sc scs is mk, words·containment·character classes".to_owned()),
            }
        };
        Ok(AtomIR { negated: cond.neg, test })
    }
}

impl<'t> Cursor<'t> {
    fn done(&mut self) -> bool {
        self.skip_space();
        self.rest().is_empty()
    }

    fn eat(&mut self, token: &str) -> bool {
        self.skip_space();
        self.eat_exact(token)
    }

    fn peek_is(&mut self, token: &str) -> bool {
        self.skip_space();
        self.rest().starts_with(token)
    }

    fn eat_single_bar(&mut self) -> bool {
        self.skip_space();
        if self.rest().starts_with('|') && !self.rest().starts_with("||") {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> &'t str {
        self.skip_space();
        self.take_while(|c| c.is_ascii_alphanumeric() || c == '_')
    }

    fn bracket(&mut self) -> Result<&'t str, String> {
        self.skip_space();
        if !self.rest().starts_with('[') {
            return Err(format!("expected `[cond]`: {}", self.rest()));
        }
        self.enclosed().ok_or_else(|| "no `]` matching `[`".to_owned())
    }

    fn number(&mut self) -> Result<u8, String> {
        let word = self.word();
        word.parse::<u8>().map_err(|_| format!("expected an integer 0 to 255: `{word}`"))
    }
}

#[derive(Clone, Copy)]
enum Node {
    Fact(FactId),
    Scan(ScanId),
}

impl Node {
    fn of_rel(rel: Rel) -> Option<Node> {
        match rel {
            Rel::Ref(id) => Some(Node::Fact(id)),
            Rel::Scan(id) => Some(Node::Scan(id)),
            _ => None,
        }
    }

    fn of_read(read: NativeRead) -> Node {
        match read {
            NativeRead::Fact(id) => Node::Fact(id),
            NativeRead::Scan(id) => Node::Scan(id),
        }
    }
}

struct Fault<'t> {
    message: String,
    at: &'t str,
}

struct ExprParser<'c, 's, 'l, 't> {
    ctx: &'c Ctx<'s, 'l>,
    reader: Scope,
    cursor: Cursor<'t>,
    mark: &'t str,
    deps: Vec<Node>,
}

impl<'s> CondGrammar for ExprParser<'_, 's, '_, '_> {
    type Node = Expr<'s>;
    type Error = String;

    fn eat_punct(&mut self, punct: &str) -> bool {
        !(punct == "!" && self.cursor.peek_is("!=")) && self.cursor.eat(punct)
    }

    fn expect_close(&mut self) -> Result<(), String> {
        if self.cursor.eat(")") { Ok(()) } else { Err("missing `)`".to_owned()) }
    }

    fn operand(&mut self, _depth: usize) -> Result<Expr<'s>, String> {
        self.atom()
    }

    fn join(&mut self, junction: Junction, items: Vec<Expr<'s>>) -> Expr<'s> {
        let items = self.ctx.store.slice(&items);
        match junction {
            Junction::Or => Expr::Or(items),
            Junction::And => Expr::And(items),
        }
    }

    fn negate(&mut self, inner: Expr<'s>) -> Expr<'s> {
        Expr::Not(self.ctx.store.one(inner))
    }

    fn nesting_exceeded(&mut self, message: &'static str) -> String {
        message.to_owned()
    }
}

impl<'c, 's, 'l, 't> ExprParser<'c, 's, 'l, 't> {
    fn new(ctx: &'c Ctx<'s, 'l>, reader: Scope, text: &'t str) -> Self {
        ExprParser { ctx, reader, cursor: Cursor::new(text), mark: text, deps: Vec::new() }
    }

    fn fault(&self, message: String) -> Fault<'t> {
        Fault { message, at: self.mark }
    }

    fn word(&mut self) -> &'t str {
        let word = self.cursor.word();
        self.mark = if word.is_empty() { self.cursor.rest() } else { word };
        word
    }

    fn parse(ctx: &'c Ctx<'s, 'l>, reader: Scope, text: &'t str) -> Result<(Expr<'s>, Vec<Node>), Fault<'t>> {
        let mut parser = ExprParser::new(ctx, reader, text);
        let expr = parse_or(&mut parser, 0).map_err(|message| parser.fault(message))?;
        if !parser.cursor.done() {
            let tail = parser.cursor.rest();
            return Err(Fault { message: format!("could not parse the tail: `{tail}`"), at: tail });
        }
        Ok((expr, parser.deps))
    }

    fn atom(&mut self) -> Result<Expr<'s>, String> {
        let word = self.word();
        if word.is_empty() {
            return Err(format!("expected an expression: `{}`", self.cursor.rest()));
        }
        match word {
            "true" => return Ok(Expr::Const(true)),
            "false" => return Ok(Expr::Const(false)),
            _ => {}
        }
        if let Some(rel) = self.rel_of(word)?
            && self.cursor.eat_exact(".")
        {
            return self.after_rel(rel);
        }
        if self.cursor.eat_exact("(") {
            return self.native_call(word);
        }
        if let Some(&id) = self.ctx.facts.get(word) {
            if self.ctx.fact_tys.get(usize::from(id)).is_some_and(|ty| *ty != FactTy::Bool) {
                return Err(format!("value fact `{word}` cannot be used in a bool expression (use a Seg fact at a REL position, like `{word}.kind`)"));
            }
            self.ctx.check_read(self.reader, word, self.ctx.fact_scopes[usize::from(id)], true)?;
            self.deps.push(Node::Fact(id));
            return Ok(Expr::Fact(id));
        }
        if self.ctx.seg_scans.contains(word) {
            return Err(format!("Seg scan `{word}` cannot be used in a bool expression (use it at a REL position, like `{word}.kind`)"));
        }
        if let Some(&id) = self.ctx.scans.get(word) {
            self.ctx.check_read(self.reader, word, self.ctx.scan_scopes[usize::from(id)], true)?;
            self.deps.push(Node::Scan(id));
            return Ok(Expr::Scan { scan: id });
        }
        Err(format!("unknown name `{word}` (fact·scan·extern fact)"))
    }

    fn rel_of(&mut self, word: &str) -> Result<Option<Rel>, String> {
        let Some(rel) = self.ctx.rel(word) else {
            return Ok(None);
        };
        self.ctx.check_rel_read(self.reader, word, rel)?;
        self.deps.extend(Node::of_rel(rel));
        Ok(Some(rel))
    }

    fn parse_seg(ctx: &'c Ctx<'s, 'l>, reader: Scope, text: &'t str) -> Result<(Expr<'s>, Vec<Node>), Fault<'t>> {
        let mut parser = ExprParser::new(ctx, reader, text);
        let clauses = split_clauses(text, &SEG_IF_KEYWORDS);
        if clauses.len() == 1 {
            let expr = parser.seg_atom(clauses[0].text).map_err(|message| parser.fault(message))?;
            return Ok((expr, parser.deps));
        }
        let keywords: Vec<&str> = clauses[1..].iter().map(|clause| clause.keyword).collect();
        let shaped = clauses[0].text.is_empty() && (keywords == ["if", "then"] || keywords == ["if", "then", "else"]);
        if !shaped {
            let message = format!("the body of a Seg fact is `REL` or `if expr then REL [else REL]`: `{text}`");
            return Err(Fault { message, at: text });
        }
        let (cond, cond_deps) = ExprParser::parse(ctx, reader, clauses[1].text)?;
        parser.deps.extend(cond_deps);
        let then = parser.seg_atom(clauses[2].text).map_err(|message| parser.fault(message))?;
        let other = match clauses.get(3) {
            Some(clause) => parser.seg_atom(clause.text).map_err(|message| parser.fault(message))?,
            None => Expr::SegNone,
        };
        let store = ctx.store;
        let expr = Expr::SegIf { cond: store.one(cond), then: store.one(then), other: store.one(other) };
        Ok((expr, parser.deps))
    }

    fn seg_atom(&mut self, text: &'t str) -> Result<Expr<'s>, String> {
        let word = text.trim();
        self.mark = word;
        if word == SEG_NONE_WORD {
            return Ok(Expr::SegNone);
        }
        match self.rel_of(word)? {
            Some(rel) => Ok(Expr::SegOf(rel)),
            None => Err(format!("a Seg value is prev2|prev|self|next|next2|none or a Seg fact·scan name: `{word}`")),
        }
    }

    fn parse_value(
        ctx: &'c Ctx<'s, 'l>,
        reader: Scope,
        text: &'t str,
        ty: FactTy,
    ) -> Result<(Expr<'s>, Vec<Node>), Fault<'t>> {
        let mut parser = ExprParser::new(ctx, reader, text);
        parser.value(ty).map_err(|message| parser.fault(message))
    }

    fn value(&mut self, ty: FactTy) -> Result<(Expr<'s>, Vec<Node>), String> {
        let ctx = self.ctx;
        let text = self.cursor.text;
        let name = self.word();
        if name.is_empty() || !self.cursor.eat_exact("(") {
            return Err(format!("the body of an enum fact is a single value extern call `name(REL)`: `{text}`"));
        }
        let Some(native) = ctx.native(name, NativeKind::SegValue) else {
            return Err(format!("no `extern fact {name}(seg: Seg) -> enum pure` declaration"));
        };
        let declared = ctx.natives.iter().filter(|decl| decl.kind == NativeKind::SegValue).nth(usize::from(native));
        if declared.map(|decl| decl.ty) != Some(ty) {
            return Err(format!("the return type of extern fact {name} differs from the type of this fact"));
        }
        let rel = self.native_rel(name)?;
        if !self.cursor.done() {
            return Err(format!("could not parse the tail: `{}`", self.cursor.rest()));
        }
        self.deps.extend(ctx.native_dependencies(name, NativeKind::SegValue));
        Ok((Expr::EnumNative { rel, native }, std::mem::take(&mut self.deps)))
    }

    fn native_rel(&mut self, name: &str) -> Result<Rel, String> {
        let rel_word = self.word();
        let Some(rel) = self.rel_of(rel_word)? else {
            return Err(format!("the argument of {name}(…) is prev2|prev|self|next|next2 or a Seg fact·scan name: `{rel_word}`"));
        };
        if !self.cursor.eat(")") {
            return Err(format!("missing `)` in {name}(…)"));
        }
        Ok(rel)
    }

    fn native_call(&mut self, name: &str) -> Result<Expr<'s>, String> {
        let Some(native) = self.ctx.native(name, NativeKind::SegFact) else {
            if self.ctx.native(name, NativeKind::SegValue).is_some() {
                return Err(format!("extern fact `{name}`, which returns a value, is used only as the whole body of an enum fact"));
            }
            return Err(format!("no `extern fact {name}(seg: Seg) -> bool pure` declaration"));
        };
        let rel = self.native_rel(name)?;
        self.deps.extend(self.ctx.native_dependencies(name, NativeKind::SegFact));
        Ok(Expr::SegNative { rel, native })
    }

    fn after_rel(&mut self, rel: Rel) -> Result<Expr<'s>, String> {
        let word = self.word();
        match word {
            "exists" => Ok(Expr::Exists(rel)),
            "kind" => self.kind(rel),
            _ => match Part::of_word(word) {
                Some(part) => self.after_part(rel, part),
                None => Err(format!("`{}.` is followed by exists·kind·content·function·span: `{word}`", rel.word())),
            },
        }
    }

    fn kind(&mut self, rel: Rel) -> Result<Expr<'s>, String> {
        if !self.cursor.eat("==") {
            return Err("kind takes only `==`".to_owned());
        }
        let mut mask = KindMask::NONE;
        loop {
            let name = self.word();
            let Some(bit) = KindMask::of_name(name) else {
                return Err(format!("unknown segment kind `{name}`"));
            };
            mask = mask.union(bit);
            if !self.cursor.eat_single_bar() {
                break;
            }
        }
        Ok(Expr::Kind { rel, mask })
    }

    fn bracket_cond(&mut self) -> Result<CondIR<'s>, String> {
        let text = self.cursor.bracket()?;
        self.mark = text;
        self.ctx.cond(text).map_err(|fault| {
            self.mark = fault.at;
            fault.message
        })
    }

    fn after_part(&mut self, rel: Rel, part: Part) -> Result<Expr<'s>, String> {
        if self.cursor.eat_exact(".") {
            let word = self.word();
            return match word {
                "empty" => Ok(Expr::Empty { rel, part, empty: true }),
                "nonempty" => Ok(Expr::Empty { rel, part, empty: false }),
                _ => {
                    let pick = self.pick(word)?;
                    self.anchored(Anchor { rel, part, pick })
                }
            };
        }
        if self.cursor.eat("==") {
            return self.sequence(rel, part, SeqMode::Exact);
        }
        let word = self.word();
        match word {
            "ends" => self.sequence(rel, part, SeqMode::Ends),
            "starts" => self.sequence(rel, part, SeqMode::Starts),
            "any" => {
                let cond = self.bracket_cond()?;
                Ok(Expr::Any { rel, part, cond })
            }
            _ => Err(format!("`{}.{}` is followed by .pick·== ends starts any: `{word}`", rel.word(), <&str>::from(part))),
        }
    }

    fn pick(&mut self, word: &str) -> Result<Pick, String> {
        let mut counted = |make: fn(u8) -> Pick| -> Result<Pick, String> {
            if !self.cursor.eat_exact("(") {
                return Err(format!("must have the form `{word}(N)`"));
            }
            let n = self.cursor.number()?;
            if !self.cursor.eat(")") {
                return Err(format!("missing `)` in `{word}(N)`"));
            }
            Ok(make(n))
        };
        match word {
            "first" => Ok(Pick::First),
            "last" => Ok(Pick::Last),
            "at" => counted(Pick::At),
            "end" => counted(Pick::FromEnd),
            "before" => counted(Pick::Before),
            "back" => counted(Pick::Back),
            _ => Err(format!("unknown position `{word}` (first·last·at(N)·end(N)·before(N)·back(N))")),
        }
    }

    fn anchored(&mut self, anchor: Anchor) -> Result<Expr<'s>, String> {
        if !self.cursor.eat(":") {
            return Err("an anchor must be followed by `: [cond]` or `: guard(name)`".to_owned());
        }
        if self.cursor.peek_is("[") {
            let cond = self.bracket_cond()?;
            return Ok(Expr::Tok { anchor, cond });
        }
        let word = self.word();
        if word != "guard" || !self.cursor.eat_exact("(") {
            return Err(format!("expected `[cond]` or `guard(name)`: `{word}`"));
        }
        let name = self.word();
        let Some(guard) = self.ctx.native(name, NativeKind::TokGuard) else {
            return Err(format!("no `extern guard {name}(tok: Tok) -> bool pure` declaration"));
        };
        if !self.cursor.eat(")") {
            return Err("missing `)` in guard(…)".to_owned());
        }
        Ok(Expr::TokGuard { anchor, guard })
    }

    fn sequence(&mut self, rel: Rel, part: Part, mode: SeqMode) -> Result<Expr<'s>, String> {
        let mut conds = Vec::new();
        let mut optional_flags = Vec::new();
        while self.cursor.peek_is("[") {
            conds.push(self.bracket_cond()?);
            let is_optional = self.cursor.eat_exact("?");
            if is_optional && mode != SeqMode::Starts {
                return Err("`[cond]?` is used only in a starts sequence".to_owned());
            }
            optional_flags.push(is_optional);
        }
        if conds.is_empty() {
            return Err("expected at least one `[cond]` in the sequence".to_owned());
        }
        if optional_flags.contains(&true) && conds.len() > OPTIONAL_SEQUENCE_LIMIT {
            return Err(format!("a sequence with `[cond]?` has at most {OPTIONAL_SEQUENCE_LIMIT} elements"));
        }
        let optional = optional_flags
            .iter()
            .enumerate()
            .filter(|(_, is_optional)| **is_optional)
            .fold(0u32, |mask, (index, _)| mask | 1 << index);
        Ok(Expr::Seq { rel, part, mode, conds: self.ctx.store.slice(&conds), optional })
    }
}

const OPTIONAL_SEQUENCE_LIMIT: usize = u32::BITS as usize;

struct ClauseText<'t> {
    keyword: &'t str,
    text: &'t str,
    at: usize,
}

fn split_clauses<'t>(text: &'t str, keywords: &[&'t str]) -> Vec<ClauseText<'t>> {
    let mut starts: Vec<(usize, &str)> = Vec::new();
    let top = top_mask(text).unwrap_or_else(|_| vec![false; text.len()]);
    let bytes = text.as_bytes();
    for (offset, _) in text.char_indices() {
        let boundary = offset == 0 || bytes[offset - 1].is_ascii_whitespace();
        if !top[offset] || !boundary {
            continue;
        }
        for keyword in keywords {
            let after = &text[offset..];
            if after.starts_with(keyword)
                && after[keyword.len()..].chars().next().is_none_or(char::is_whitespace)
            {
                starts.push((offset, keyword));
                break;
            }
        }
    }
    let mut clauses = Vec::new();
    let first_end = starts.first().map_or(text.len(), |(offset, _)| *offset);
    clauses.push(ClauseText { keyword: "", text: text[..first_end].trim(), at: 0 });
    for (index, (offset, keyword)) in starts.iter().enumerate() {
        let end = starts.get(index + 1).map_or(text.len(), |(next, _)| *next);
        clauses.push(ClauseText { keyword, text: text[offset + keyword.len()..end].trim(), at: *offset });
    }
    clauses
}

struct Lowerer<'s, 'l> {
    ctx: Ctx<'s, 'l>,
    declared_reads: Vec<DeclaredReads>,
    errors: Vec<FileError>,
}

fn extern_reads(decl: &ExternDecl, kind: NativeKind) -> Result<Vec<String>, String> {
    match &decl.purity {
        Purity::Pure => Ok(Vec::new()),
        Purity::Writes(_) => Err("a context extern is read-only, so `writes(…)` cannot be used".to_owned()),
        Purity::Reads(_) if kind == NativeKind::TokGuard => {
            Err("a guard takes only a token and reads no fact·scan, so `reads(…)` cannot be used".to_owned())
        }
        Purity::Reads(names) if names.is_empty() => Err("`reads(…)` needs at least one fact·scan name".to_owned()),
        Purity::Reads(names) => Ok(names.clone()),
    }
}

impl<'s, 'l> Lowerer<'s, 'l> {
    fn error(&mut self, label: &str, at: Span, message: impl Into<String>) {
        self.errors.push(UnifiedError::at(at, message).in_file(label));
    }

    fn declare_extern_enum(&mut self, label: &str, decl: &ExternDecl) {
        let (path, name) = match decl.name.rsplit_once("::") {
            Some((_, last)) => (decl.name.clone(), last.to_owned()),
            None => (format!("{DEFAULT_ENUM_PATH}::{}", decl.name), decl.name.clone()),
        };
        let variants: Vec<String> = decl.params.iter().map(|(variant, _)| variant.clone()).collect();
        let variant_at = |index: usize| decl.params_at.get(index).copied().unwrap_or(decl.at);
        let problem = if !path.split("::").all(is_path_segment) || !is_camel_ident(&name) {
            Some((decl.at, "the name must be letters, digits and underscores, and an enum name must start with a capital".to_owned()))
        } else if variants.is_empty() || variants.len() > MAX_ENUM_VARIANTS {
            Some((decl.at, format!("there must be 1 to {MAX_ENUM_VARIANTS} variants")))
        } else if let Some((index, bad)) = variants.iter().enumerate().find(|(_, variant)| !is_camel_ident(variant) || *variant == NONE_VARIANT) {
            Some((variant_at(index), format!("variant `{bad}` must be letters and digits starting with a capital, and `{NONE_VARIANT}` cannot be used")))
        } else if name == SELF_TYPE_KEYWORD {
            Some((decl.at, format!("`{SELF_TYPE_KEYWORD}` is a Rust reserved word and cannot be an enum or variant name")))
        } else if let Some(index) = variants.iter().position(|variant| variant == SELF_TYPE_KEYWORD) {
            Some((variant_at(index), format!("`{SELF_TYPE_KEYWORD}` is a Rust reserved word and cannot be an enum or variant name")))
        } else if let Some(position) = (1..variants.len()).find(|at| variants[..*at].contains(&variants[*at])) {
            Some((variant_at(position), format!("variant `{}` is duplicated", variants[position])))
        } else if self.ctx.enums.iter().any(|known| known.name == name) {
            Some((decl.at, "an enum with the same name already exists".to_owned()))
        } else {
            None
        };
        match problem {
            Some((at, message)) => self.error(label, at, format!("extern enum {}: {message}", decl.name)),
            None => self.ctx.enums.push(EnumDecl { name, path, variants }),
        }
    }

    fn declare_extern(&mut self, label: &str, decl: &ExternDecl) {
        let returned = decl.returns.as_deref().ok_or_else(|| "missing -> type".to_owned()).and_then(|text| self.ctx.fact_ty(text));
        let returns_at = decl.returns_at.unwrap_or(decl.at);
        let ty = match returned {
            Ok(ty) => ty,
            Err(reason) => {
                let message = format!("extern {}: `-> bool` or `-> enum` must be followed by `pure`·`reads(…)`: {reason}", decl.name);
                return self.error(label, returns_at, message);
            }
        };
        if ty == FactTy::Seg {
            let message = format!("extern {}: an extern does not return Seg (define Seg with fact·scan)", decl.name);
            return self.error(label, returns_at, message);
        }
        let (frame, kind) = match (decl.kind.as_str(), ty) {
            ("fact", FactTy::Bool) => (SEG_FRAME, NativeKind::SegFact),
            ("fact", _) => (SEG_FRAME, NativeKind::SegValue),
            ("guard", FactTy::Bool) => (TOK_FRAME, NativeKind::TokGuard),
            _ => {
                let message = format!("extern {} {}: only `fact name(seg: Seg)` or `guard name(tok: Tok) -> bool` is accepted", decl.kind, decl.name);
                let params_at = decl.params_at.first().copied().unwrap_or(decl.at);
                return self.error(label, params_at, message);
            }
        };
        if let Err(error) = check_extern_frame(decl, frame) {
            return self.errors.push(error.in_file(label));
        }
        let names = match extern_reads(decl, kind) {
            Ok(names) => names,
            Err(reason) => return self.error(label, decl.purity_at, format!("extern {}: {reason}", decl.name)),
        };
        if !is_identifier(&decl.name) {
            return self.error(label, decl.at, format!("extern {}: the name must be lower-case letters, digits and underscores", decl.name));
        }
        let camel = camel_case(&decl.name);
        if let Some(message) = reserved_variant_message(&camel) {
            return self.error(label, decl.at, format!("extern {}: {message}", decl.name));
        }
        if self.ctx.natives.iter().any(|known| known.kind == kind && camel_case(&known.name) == camel) {
            return self.error(label, decl.at, format!("extern {}: already exists in the same kind", decl.name));
        }
        self.ctx.natives.push(NativeDecl { name: decl.name.clone(), kind, ty, reads: Vec::new() });
        if !names.is_empty() {
            let native = self.ctx.natives.len() - 1;
            let at = decl.reads_at.clone();
            self.declared_reads.push(DeclaredReads { label: label.to_owned(), at, native, names });
        }
    }

    fn resolve_native_reads(&mut self) {
        for declared in std::mem::take(&mut self.declared_reads) {
            let native = self.ctx.natives[declared.native].name.clone();
            let mut reads: Vec<NativeRead> = Vec::new();
            for (name, &at) in declared.names.iter().zip(&declared.at) {
                let problem = match self.ctx.native_read(name) {
                    None => Some("no such fact·scan"),
                    Some(read) if reads.contains(&read) => Some("duplicate name"),
                    Some(read) => {
                        reads.push(read);
                        None
                    }
                };
                if let Some(problem) = problem {
                    let message = format!("extern {native}: `{name}` in reads(…): {problem}");
                    self.error(&declared.label, at, message);
                }
            }
            self.ctx.natives[declared.native].reads = reads;
        }
    }

    fn claim_variant(&mut self, name: &str, is_scan: bool) -> Result<(), String> {
        let variant = camel_case(name);
        if let Some(message) = reserved_variant_message(&variant) {
            return Err(format!("`{name}`: {message}"));
        }
        let ctx = &mut self.ctx;
        let variants = if is_scan { &mut ctx.scan_variants } else { &mut ctx.fact_variants };
        match variants.entry(variant) {
            Entry::Occupied(taken) => {
                Err(format!("`{name}`: enum variant `{}` overlaps `{}`", taken.key(), taken.get()))
            }
            Entry::Vacant(free) => {
                free.insert(name.to_owned());
                Ok(())
            }
        }
    }

    fn parse_scope(&mut self, label: &str, at: Span, what: &str, name: &str, text: &str) -> Option<Scope> {
        let scope = text.parse::<Scope>().ok();
        if scope.is_none() {
            let words = Scope::ALL.map(Scope::word).join("|");
            self.error(label, at, format!("{what} {name}: the scope is {words}: `{text}`"));
        }
        scope
    }

    fn register(&mut self, label: &str, at: Span, name: &str, is_scan: bool, ty: FactTy, scope: Scope) -> bool {
        let known = self.ctx.facts.contains_key(name) || self.ctx.scans.contains_key(name);
        if known || !is_identifier(name) {
            self.error(label, at, format!("`{name}`: the name is duplicated or not lower-case letters, digits and underscores"));
            return false;
        }
        if let Err(message) = self.claim_variant(name, is_scan) {
            self.error(label, at, message);
            return false;
        }
        if let Err(message) = self.check_id_fits(is_scan) {
            self.error(label, at, format!("`{name}`: {message}"));
            return false;
        }
        if is_scan {
            let id = self.ctx.scans.len() as ScanId;
            self.ctx.scans.insert(name.to_owned(), id);
            self.ctx.scan_scopes.push(scope);
        } else {
            let id = self.ctx.facts.len() as FactId;
            self.ctx.facts.insert(name.to_owned(), id);
            self.ctx.fact_tys.push(ty);
            self.ctx.fact_scopes.push(scope);
        }
        true
    }

    fn check_id_fits(&self, is_scan: bool) -> Result<(), String> {
        if is_scan && ScanId::try_from(self.ctx.scans.len()).is_err() {
            return Err(format!("at most {} scans", usize::from(ScanId::MAX) + 1));
        }
        if !is_scan && self.ctx.facts.len() >= MAX_LAZY_FACTS {
            return Err(format!("at most {MAX_LAZY_FACTS} facts (the runtime override value uses 15 bits)"));
        }
        Ok(())
    }

    fn register_fact(&mut self, label: &str, decl: &FactDecl, out: &mut Vec<Pending>) {
        let Some(scope) = self.parse_scope(label, decl.scope_at, "fact", &decl.name, &decl.scope) else {
            return;
        };
        match self.ctx.fact_ty(&decl.ty) {
            Ok(ty) => {
                if self.register(label, decl.at, &decl.name, false, ty, scope) {
                    out.push(Pending { label: label.to_owned(), decl: decl.clone(), ty, scope });
                }
            }
            Err(reason) => self.error(label, decl.ty_at, format!("fact {}: {reason}", decl.name)),
        }
    }
}

fn reserved_variant_message(variant: &str) -> Option<String> {
    (variant == SELF_TYPE_KEYWORD)
        .then(|| format!("the name that becomes enum variant `{variant}` is a Rust reserved word and cannot be used"))
}

fn is_path_segment(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_camel_ident(text: &str) -> bool {
    text.chars().next().is_some_and(|first| first.is_ascii_uppercase()) && text.chars().all(|c| c.is_ascii_alphanumeric())
}

pub fn lower_facts<'s, 'l>(
    sources: &[FactSource<'_>],
    lookup: Lookup<'l, 's>,
    store: Store<'s>,
) -> Result<FactTable<'s>, Vec<FileError>> {
    let mut lowerer = Lowerer::new(lookup, store);
    let admitted = lowerer.admit_sources(sources);
    lowerer.declare_extern_enums(&admitted);
    let declared = lowerer.declare_items(admitted);
    lowerer.resolve_native_reads();
    let (table, dependencies) = lowerer.lower_declared(&declared);
    if lowerer.errors.is_empty() {
        lowerer.check_cycles(&table, &dependencies.facts, &dependencies.scans, &declared.sites());
    }
    if lowerer.errors.is_empty() { Ok(table) } else { Err(lowerer.errors) }
}

struct PendingScan<'f> {
    label: &'f str,
    decl: &'f ScanDecl,
    scope: Scope,
}

struct Declared<'f> {
    facts: Vec<Pending>,
    scans: Vec<PendingScan<'f>>,
}

impl Declared<'_> {
    fn sites(&self) -> Vec<Declaration<'_>> {
        self.facts
            .iter()
            .map(|item| Declaration { label: &item.label, at: item.decl.at })
            .chain(self.scans.iter().map(|scan| Declaration { label: scan.label, at: scan.decl.at }))
            .collect()
    }
}

#[derive(Default)]
struct Dependencies {
    facts: Vec<Vec<Node>>,
    scans: Vec<Vec<Node>>,
}

impl<'s, 'l> Lowerer<'s, 'l> {
    fn new(lookup: Lookup<'l, 's>, store: Store<'s>) -> Self {
        let ctx = Ctx {
            store,
            lookup,
            facts: HashMap::new(),
            scans: HashMap::new(),
            fact_variants: HashMap::new(),
            scan_variants: HashMap::new(),
            seg_scans: HashSet::new(),
            natives: Vec::new(),
            enums: Vec::new(),
            fact_tys: Vec::new(),
            fact_scopes: Vec::new(),
            scan_scopes: Vec::new(),
        };
        Lowerer { ctx, declared_reads: Vec::new(), errors: Vec::new() }
    }

    fn admit_sources<'f>(&mut self, sources: &[FactSource<'f>]) -> Vec<(&'f str, Vec<ContextItem<'f>>)> {
        let mut admitted = Vec::new();
        for source in sources {
            let Admitted { items, errors } = admit_context(source.file);
            self.errors.extend(errors.into_iter().map(|error| error.in_file(source.label)));
            admitted.push((source.label, items));
        }
        admitted
    }

    fn declare_extern_enums(&mut self, admitted: &[(&str, Vec<ContextItem<'_>>)]) {
        for (label, items) in admitted {
            for item in items {
                if let ContextItem::Extern(decl) = item
                    && decl.kind == ENUM_KIND
                {
                    self.declare_extern_enum(label, decl);
                }
            }
        }
    }

    fn declare_items<'f>(&mut self, admitted: Vec<(&'f str, Vec<ContextItem<'f>>)>) -> Declared<'f> {
        let mut declared = Declared { facts: Vec::new(), scans: Vec::new() };
        for (label, items) in admitted {
            for item in items {
                match item {
                    ContextItem::Extern(decl) if decl.kind == ENUM_KIND => {}
                    ContextItem::Extern(decl) => self.declare_extern(label, decl),
                    ContextItem::Fact(decl) => self.register_fact(label, decl, &mut declared.facts),
                    ContextItem::Scan(decl) => declared.scans.extend(self.register_scan(label, decl)),
                    ContextItem::Module => {}
                }
            }
        }
        declared
    }

    fn register_scan<'f>(&mut self, label: &'f str, decl: &'f ScanDecl) -> Option<PendingScan<'f>> {
        let scope = self.parse_scope(label, decl.scope_at, "scan", &decl.name, &decl.scope)?;
        if !self.register(label, decl.at, &decl.name, true, FactTy::Bool, scope) {
            return None;
        }
        if decl.ty.trim() == SEG_PARAM_TYPE {
            self.ctx.seg_scans.insert(decl.name.clone());
        }
        Some(PendingScan { label, decl, scope })
    }

    fn lower_declared(&mut self, declared: &Declared<'_>) -> (FactTable<'s>, Dependencies) {
        let mut table = FactTable {
            facts: Vec::new(),
            scans: Vec::new(),
            natives: self.ctx.natives.clone(),
            enums: self.ctx.enums.clone(),
        };
        let mut dependencies = Dependencies::default();
        for item in &declared.facts {
            if let Some((def, deps)) = self.lower_fact(item) {
                table.facts.push(def);
                dependencies.facts.push(deps);
            }
        }
        for scan in &declared.scans {
            if let Some((def, deps)) = self.lower_scan(scan.label, scan.decl, scan.scope) {
                table.scans.push(def);
                dependencies.scans.push(deps);
            }
        }
        (table, dependencies)
    }

    fn lower_fact(&mut self, pending: &Pending) -> Option<(FactDef<'s>, Vec<Node>)> {
        let (label, decl, ty, scope) = (pending.label.as_str(), &pending.decl, pending.ty, pending.scope);
        let name = &decl.name;
        let _source = census::source(label);
        let parsed = match ty {
            FactTy::Bool => ExprParser::parse(&self.ctx, scope, &decl.body.text),
            FactTy::Seg => ExprParser::parse_seg(&self.ctx, scope, &decl.body.text),
            _ => ExprParser::parse_value(&self.ctx, scope, &decl.body.text, ty),
        };
        match parsed {
            Ok((expr, deps)) => Some((FactDef { name: self.ctx.store.text(name), scope, ty, expr }, deps)),
            Err(Fault { message, at }) => {
                self.error(label, decl.body.span(at), format!("fact {name}: {message}"));
                None
            }
        }
    }

    fn check_cycles(
        &mut self,
        table: &FactTable<'s>,
        facts: &[Vec<Node>],
        scans: &[Vec<Node>],
        declarations: &[Declaration<'_>],
    ) {
        if table.facts.len() != self.ctx.facts.len() || table.scans.len() != self.ctx.scans.len() {
            return;
        }
        let fact_count = table.facts.len();
        let index_of = |node: Node| match node {
            Node::Fact(id) => usize::from(id),
            Node::Scan(id) => fact_count + usize::from(id),
        };
        let edges: Vec<Vec<usize>> =
            facts.iter().chain(scans).map(|deps| deps.iter().map(|&node| index_of(node)).collect()).collect();
        let describe = |index: usize| match index.checked_sub(fact_count) {
            None => format!("fact `{}`", table.facts[index].name),
            Some(scan) => format!("scan `{}`", table.scans[scan].name),
        };
        if let Some(cycle) = find_cycle(&edges) {
            let origin = &declarations[cycle[0]];
            let path: Vec<String> = cycle.into_iter().map(describe).collect();
            let message = format!("{}: facts·scans call each other in a cycle (reads(…) of an extern counts as a call)", path.join(" → "));
            self.error(origin.label, origin.at, message);
        }
    }

    fn lower_scan(&mut self, label: &str, decl: &ScanDecl, scope: Scope) -> Option<(ScanDef<'s>, Vec<Node>)> {
        let name = &decl.name;
        let _source = census::source(label);
        let seg_valued = match decl.ty.trim() {
            BOOL_TYPE => false,
            SEG_PARAM_TYPE => true,
            other => {
                self.error(label, decl.ty_at, format!("scan {name}: the type is bool or Seg: `{other}`"));
                return None;
            }
        };
        let clauses = split_clauses(&decl.body.text, &SCAN_KEYWORDS);
        match self.scan_body(&clauses, seg_valued, scope) {
            Ok(ScanBody { dir, from, limit, result, deps }) => {
                Some((ScanDef { name: self.ctx.store.text(name), scope, dir, from, limit, result }, deps))
            }
            Err(ScanFault { message, clause, at }) => {
                let clause = &clauses[clause];
                let start = clause.text.as_ptr() as usize - decl.body.text.as_ptr() as usize;
                let part = at.map(|part| (start + part.start, part.len()));
                let (at, len) = part.unwrap_or((clause.at, (start + clause.text.len()).saturating_sub(clause.at)));
                let at = decl.body.span_at(at, len);
                self.error(label, at, format!("scan {name}: {message}"));
                None
            }
        }
    }

    fn scan_body(&self, clauses: &[ClauseText<'_>], seg_valued: bool, scope: Scope) -> Result<ScanBody<'s>, ScanFault> {
        let texts: Vec<String> = clauses.iter().map(|clause| collapse_spaces(clause.text)).collect();
        let head = ScanHead::parse(&texts[0], seg_valued).map_err(|message| ScanFault::at(0, message))?;
        let mut draft = ScanDraft::new(head, scope);
        let mut written: HashSet<&str> = HashSet::new();
        for (index, clause) in clauses.iter().enumerate().skip(1) {
            let keyword = clause.keyword;
            if is_single_use(keyword, draft.head.unit_is_seg) && !written.insert(keyword) {
                return Err(ScanFault::at(index, format!("`{keyword}` is used only once")));
            }
            let previous = clauses[index - 1].keyword;
            let clause = ScanClause { keyword, previous, text: &texts[index] };
            self.read_scan_clause(&mut draft, clause).map_err(|fault| ScanFault::within(index, clauses[index].text, &texts[index], fault))?;
        }
        draft.finish(clauses, self.ctx.store)
    }

    fn read_scan_clause<'t>(&self, draft: &mut ScanDraft<'s, 't>, clause: ScanClause<'t>) -> Result<(), Fault<'t>> {
        let ScanClause { keyword, previous, text } = clause;
        let unit_is_seg = draft.head.unit_is_seg;
        let whole = |message: String| Fault { message, at: &text[..0] };
        match keyword {
            "from" => {
                draft.from = self.ctx.rel(text).ok_or_else(|| format!("after from comes prev2|prev|self|next|next2: `{text}`")).map_err(whole)?;
                self.ctx.check_rel_read(draft.scope, text, draft.from).map_err(whole)?;
                draft.deps.extend(Node::of_rel(draft.from));
            }
            "limit" => draft.limit = Some(limit_bound(text, if unit_is_seg { SEG_UNIT } else { TOK_UNIT }).map_err(whole)?),
            "stop" if unit_is_seg => draft.rules.push(WalkRule::Stop(self.walk_expr(text, &mut draft.deps)?)),
            SKIP_KEYWORD if unit_is_seg => {
                draft.rules.push(WalkRule::Skip { when: self.walk_expr(text, &mut draft.deps)?, once: false })
            }
            ONCE_KEYWORD => draft.mark_once(text, previous).map_err(whole)?,
            "find" if unit_is_seg => {
                draft.has_find = true;
                let text = text.strip_prefix("first ").ok_or_else(|| whole(SEG_FIND_FORM_MESSAGE.to_owned()))?;
                draft.rules.push(WalkRule::Find(self.walk_expr(text, &mut draft.deps)?));
            }
            "find" => {
                let text = text.strip_prefix("latest ").ok_or_else(|| whole("a token scan is `find latest [cond]…`".to_owned()))?;
                draft.hits = self.hit_alternatives(text, "find latest")?;
            }
            "stop" => draft.stop_conds = self.hit_alternatives(text, "stop")?,
            "yield" => draft.yielded = Some(text),
            ELSE_KEYWORD => draft.read_else(text).map_err(whole)?,
            other => return Err(whole(format!("`{other}` cannot be used in this scan"))),
        }
        Ok(())
    }

    fn walk_expr<'t>(&self, text: &'t str, deps: &mut Vec<Node>) -> Result<Expr<'s>, Fault<'t>> {
        let (expr, found) = ExprParser::parse(&self.ctx, WALK_READER, text)?;
        deps.extend(found);
        Ok(expr)
    }

    fn tok_test<'t>(&self, cursor: &mut Cursor<'t>) -> Result<TokTest<'s>, Fault<'t>> {
        if cursor.peek_is("[") {
            let rest = cursor.rest();
            let cell = cursor.bracket().map_err(|message| Fault { message, at: rest })?;
            return Ok(TokTest::Cond(self.ctx.cond(cell)?));
        }
        let start = cursor.rest();
        let negated = cursor.eat("!");
        let word = cursor.word();
        if word != "guard" || !cursor.eat("(") {
            let message = format!("expected `[cond]`, `guard(name)` or `!guard(name)`: `{word}{}`", cursor.rest());
            return Err(Fault { message, at: start });
        }
        let name = cursor.word();
        let Some(guard) = self.ctx.native(name, NativeKind::TokGuard) else {
            return Err(Fault { message: format!("no `extern guard {name}(tok: Tok) -> bool pure` declaration"), at: name });
        };
        if !cursor.eat(")") {
            return Err(Fault { message: "missing `)` in guard(…)".to_owned(), at: start });
        }
        Ok(if negated { TokTest::NotGuard(guard) } else { TokTest::Guard(guard) })
    }

    fn tok_all<'t>(&self, cursor: &mut Cursor<'t>) -> Result<TokAll<'s>, Fault<'t>> {
        let start = cursor.rest();
        let mut tests = vec![self.tok_test(cursor)?];
        while cursor.eat("&") {
            tests.push(self.tok_test(cursor)?);
        }
        let conds: Vec<CondIR> = tests.iter().filter_map(|test| if let TokTest::Cond(cond) = test { Some(*cond) } else { None }).collect();
        if conjunction_contradictory(&conds) {
            let at = &start[..start.len() - cursor.rest().len()];
            return Err(Fault { message: CONTRADICTORY_CONDITION.to_owned(), at: at.trim() });
        }
        Ok(self.ctx.store.slice(&tests))
    }

    fn starts_tok_test(cursor: &mut Cursor<'_>) -> bool {
        cursor.peek_is("[") || cursor.peek_is("guard(") || cursor.peek_is("!guard(")
    }

    fn hit_sequence<'t>(&self, cursor: &mut Cursor<'t>) -> Result<HitSeq<'s>, Fault<'t>> {
        let start = cursor.rest();
        let failed = |message: &str| Fault { message: message.to_owned(), at: start };
        let mut elems: Vec<TokAll<'s>> = Vec::new();
        let mut anchor: Option<usize> = None;
        loop {
            let marked = cursor.eat("^");
            if !Self::starts_tok_test(cursor) {
                if marked {
                    return Err(failed("`^` is followed by `[cond]` or `guard(name)`"));
                }
                break;
            }
            if marked && anchor.replace(elems.len()).is_some() {
                return Err(failed("`^` is used only once per sequence"));
            }
            elems.push(self.tok_all(cursor)?);
        }
        if elems.is_empty() {
            return Err(failed("`find latest`·`stop` must be followed by at least one `[cond]` or `guard(name)`"));
        }
        let anchor = u8::try_from(anchor.unwrap_or(0)).map_err(|_| failed("the sequence is too long"))?;
        Ok(HitSeq { elems: self.ctx.store.slice(&elems), anchor })
    }

    fn hit_alternatives<'t>(&self, text: &'t str, keyword: &str) -> Result<Vec<HitSeq<'s>>, Fault<'t>> {
        let mut cursor = Cursor::new(text);
        let mut hits = vec![self.hit_sequence(&mut cursor)?];
        while cursor.eat_single_bar() {
            hits.push(self.hit_sequence(&mut cursor)?);
        }
        if !cursor.done() {
            let rest = cursor.rest();
            return Err(Fault { message: format!("text left after `{keyword}`: `{rest}`"), at: rest });
        }
        Ok(hits)
    }
}

const UNVISITED: u8 = 0;
const ON_PATH: u8 = 1;
const FINISHED: u8 = 2;

fn find_cycle(edges: &[Vec<usize>]) -> Option<Vec<usize>> {
    let mut state = vec![UNVISITED; edges.len()];
    for start in 0..edges.len() {
        if state[start] != UNVISITED {
            continue;
        }
        state[start] = ON_PATH;
        let mut path = vec![(start, 0usize)];
        while let Some(&(node, edge)) = path.last() {
            let Some(&next) = edges[node].get(edge) else {
                state[node] = FINISHED;
                path.pop();
                continue;
            };
            let top = path.len() - 1;
            path[top].1 += 1;
            match state[next] {
                FINISHED => {}
                ON_PATH => {
                    let at = path.iter().position(|&(member, _)| member == next).unwrap_or(0);
                    let mut cycle: Vec<usize> = path[at..].iter().map(|&(member, _)| member).collect();
                    cycle.push(next);
                    return Some(cycle);
                }
                _ => {
                    state[next] = ON_PATH;
                    path.push((next, 0));
                }
            }
        }
    }
    None
}

struct ScanFault {
    message: String,
    clause: usize,
    at: Option<Range<usize>>,
}

impl ScanFault {
    fn at(clause: usize, message: impl Into<String>) -> Self {
        ScanFault { message: message.into(), clause, at: None }
    }

    fn within(clause: usize, original: &str, collapsed: &str, fault: Fault<'_>) -> Self {
        let from = (fault.at.as_ptr() as usize).checked_sub(collapsed.as_ptr() as usize);
        let part = from.map(|from| from..from + fault.at.len()).filter(|part| part.end <= collapsed.len());
        let at = part.and_then(|part| before_collapse(original, collapsed, part));
        ScanFault { message: fault.message, clause, at }
    }
}

struct ScanBody<'s> {
    dir: Dir,
    from: Rel,
    limit: Option<u16>,
    result: ScanResult<'s>,
    deps: Vec<Node>,
}

struct ScanHead {
    dir: Dir,
    unit_is_seg: bool,
    seg_valued: bool,
}

impl ScanHead {
    fn parse(text: &str, seg_valued: bool) -> Result<Self, String> {
        let words: Vec<&str> = text.split_whitespace().collect();
        let (dir, unit_is_seg) = match words.as_slice() {
            ["ahead", "over", "seg"] => (Dir::Ahead, true),
            ["back", "over", "seg"] => (Dir::Back, true),
            ["up", "over", "head"] => (Dir::Head, true),
            ["back", "over", "deps"] => (Dir::Deps, true),
            ["back", "over", "tok"] => (Dir::Back, false),
            _ => return Err(format!("the head is `ahead|back over seg`, `up over head`, `back over deps` or `back over tok`: `{text}`")),
        };
        Ok(ScanHead { dir, unit_is_seg, seg_valued })
    }

    fn carries_else(&self) -> bool {
        self.unit_is_seg && !self.seg_valued
    }
}

struct ScanClause<'t> {
    keyword: &'t str,
    previous: &'t str,
    text: &'t str,
}

struct ScanDraft<'s, 't> {
    head: ScanHead,
    scope: Scope,
    from: Rel,
    limit: Option<u16>,
    rules: Vec<WalkRule<'s>>,
    end: bool,
    hits: Vec<HitSeq<'s>>,
    stop_conds: Vec<HitSeq<'s>>,
    yielded: Option<&'t str>,
    has_find: bool,
    deps: Vec<Node>,
}

impl<'s> ScanDraft<'s, '_> {
    fn new(head: ScanHead, scope: Scope) -> Self {
        ScanDraft {
            head,
            scope,
            from: Rel::SelfSeg,
            limit: None,
            rules: Vec::new(),
            end: false,
            hits: Vec::new(),
            stop_conds: Vec::new(),
            yielded: None,
            has_find: false,
            deps: Vec::new(),
        }
    }

    fn mark_once(&mut self, text: &str, previous: &str) -> Result<(), String> {
        if !text.is_empty() {
            return Err(format!("text left after `once`: `{text}`"));
        }
        if previous != SKIP_KEYWORD {
            return Err(ONCE_PLACEMENT_MESSAGE.to_owned());
        }
        if let Some(WalkRule::Skip { once, .. }) = self.rules.last_mut() {
            *once = true;
        }
        Ok(())
    }

    fn read_else(&mut self, text: &str) -> Result<(), String> {
        if !self.head.carries_else() {
            return Err(ELSE_PLACEMENT_MESSAGE.to_owned());
        }
        self.end = match text {
            "yes" => true,
            "no" => false,
            other => return Err(format!("after else comes yes|no: `{other}`")),
        };
        Ok(())
    }

    fn finish(self, clauses: &[ClauseText<'_>], store: Store<'s>) -> Result<ScanBody<'s>, ScanFault> {
        let clause_of = |word: &str| clauses.iter().position(|clause| clause.keyword == word).unwrap_or(0);
        check_walk_rule_count(self.rules.len()).map_err(|message| ScanFault::at(0, message))?;
        if self.yielded.is_some() && !self.head.seg_valued {
            return Err(ScanFault::at(clause_of("yield"), "`yield` is used only in a Seg scan"));
        }
        let result = if self.head.seg_valued {
            let found_at = clause_of(if self.has_find { "find" } else { "yield" });
            self.target_result(store).map_err(|message| ScanFault::at(found_at, message))?
        } else if self.head.unit_is_seg {
            self.first_result(store).map_err(|message| ScanFault::at(0, message))?
        } else {
            self.latest_result(store).map_err(|message| ScanFault::at(0, message))?
        };
        Ok(ScanBody { dir: self.head.dir, from: self.from, limit: self.limit, result, deps: self.deps })
    }

    fn target_result(&self, store: Store<'s>) -> Result<ScanResult<'s>, &'static str> {
        if !self.head.unit_is_seg {
            return Err("a Seg scan uses only the heads `ahead|back over seg`·`up over head`·`back over deps`");
        }
        if self.yielded != Some(YIELD_SELF) {
            return Err("a Seg scan ends with `yield self`");
        }
        if self.has_find {
            return Err("a Seg scan has no find (only stop·skip·once·limit)");
        }
        if self.rules.is_empty() {
            return Err("a Seg scan needs one of stop·skip");
        }
        Ok(ScanResult::Target { rules: store.slice(&self.rules) })
    }

    fn first_result(&self, store: Store<'s>) -> Result<ScanResult<'s>, &'static str> {
        if self.rules.is_empty() {
            return Err("a seg scan needs one of stop·skip·find");
        }
        Ok(ScanResult::First { rules: store.slice(&self.rules), end: self.end })
    }

    fn latest_result(&self, store: Store<'s>) -> Result<ScanResult<'s>, &'static str> {
        if self.hits.is_empty() {
            return Err("a token scan needs `find latest [cond]…`");
        }
        Ok(ScanResult::Latest { hits: store.slice(&self.hits), stop: store.slice(&self.stop_conds) })
    }
}

fn check_walk_rule_count(count: usize) -> Result<(), String> {
    if count <= MAX_WALK_RULES {
        return Ok(());
    }
    Err(format!("{count} stop·skip·find clauses exceed the limit of {MAX_WALK_RULES} (the runtime once mark uses 64 bits)"))
}

fn is_single_use(keyword: &str, unit_is_seg: bool) -> bool {
    match keyword {
        "from" | "limit" | "else" | "yield" => true,
        "find" | "stop" => !unit_is_seg,
        _ => false,
    }
}

fn limit_bound(text: &str, unit: &str) -> Result<u16, String> {
    let mut cursor = Cursor::new(text);
    let bound = cursor.word().parse::<u16>().map_err(|_| format!("an integer follows limit: `{text}`"))?;
    let spelled = cursor.word();
    if !cursor.done() || !(spelled.is_empty() || spelled == unit) {
        return Err(format!("after limit comes `integer` or `integer {unit}`: `{text}`"));
    }
    Ok(bound)
}
