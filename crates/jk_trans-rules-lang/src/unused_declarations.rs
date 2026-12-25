use std::collections::{HashMap, HashSet};
use std::ops::Range;

use jk_trans_rules_ir::chain_ir::TailFamily;
use jk_trans_rules_ir::lexicon_table::LexiconTable;
use jk_trans_rules_ir::value_text::{outside_quotes, whole};
use proc_macro2::{Spacing, TokenStream, TokenTree};

use crate::class_emit::variant_name;
use crate::diag::{Diagnostic, ProofStatus, Severity, Span};
use crate::uses;

pub const UNUSED_DECLARATION: &str = "unused-declaration";

const NEGATED_CLASS_CELL_PREFIX: char = '!';

const REFERENCE_ASSUMPTION: &str = "references are taken from .rules sigil references and unquoted names, class name matches in data TSV cells, and Rust generated handles (Type::Name) and static names";

const CLASS_HANDLE: &str = "SemClass";
const FACT_HANDLES: [&str; 4] = ["BoolFact", "SegFact", "EnumFact", "OptFact"];
const SCAN_HANDLES: [&str; 2] = ["BoolScan", "SegScan"];
const CONTEXT_FACT_ENUM: &str = "ContextFact";
const CONTEXT_SCAN_ENUM: &str = "ContextScan";
const LIST_HANDLE: &str = "CommonList";
const LIST_TABLE_MACRO: &str = "common_lists_table";
const READER_AND_FACT: usize = 2;
const READER_TABLE_MACROS: [&str; 2] = ["lazy_readers", "next_fact_readers"];
const TEXT_TABLE_HANDLE: &str = "TopTextTable";
const TAIL_FAMILY_MODULE: &str = "tail_family";
pub const TABLE_REF_SUFFIX: &str = "_REF";
const USE_KEYWORD: &str = "use";
const ALIAS_KEYWORD: &str = "as";
const TEXT_PHASE_LINE: &str = "phase text";
const RUST_ENTRY_WORD: &str = "entry";
const NAMED_ENTRY_KEYWORDS: [&str; 3] = ["row", "group", "rule"];
const NAMED_BLOCK_KEYWORDS: [&str; 4] = ["fork", "guards", "rust", "extern"];
const EXTERN_GUARD_WORD: &str = "guard";
const JOINED_PUNCTUATION: [&str; 3] = ["::", "=>", "->"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::IntoStaticStr, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum Kind {
    List,
    Class,
    Cond,
    #[strum(to_string = "pattern", serialize = "pat")]
    Pattern,
    Map,
    Fact,
    Scan,
    Shape,
    Table,
}

struct Declaration<'a> {
    kind: Kind,
    name: &'a str,
    file: &'a str,
    line: usize,
    column: usize,
}

fn is_identifier_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn identifiers(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !is_identifier_char(c)).filter(|part| !part.is_empty())
}

pub fn is_comment(line: &str) -> bool {
    match line.trim_start().strip_prefix('#') {
        Some(rest) => rest.is_empty() || rest.starts_with(|c: char| c.is_whitespace() || c == '#'),
        None => false,
    }
}

fn declaration_of<'a>(file: &'a str, number: usize, line: &'a str) -> Option<Declaration<'a>> {
    if line.starts_with(char::is_whitespace) {
        return None;
    }
    let (keyword, rest) = line.split_once(char::is_whitespace)?;
    let kind = keyword.parse::<Kind>().ok()?;
    let trimmed = rest.trim_start();
    let length = trimmed.find(|c: char| !is_identifier_char(c)).unwrap_or(trimmed.len());
    if length == 0 {
        return None;
    }
    Some(Declaration { kind, name: &trimmed[..length], file, line: number, column: line.len() - trimmed.len() + 1 })
}

pub fn site_name(line: &str) -> Option<&str> {
    if is_comment(line) {
        return None;
    }
    if let Some(declaration) = declaration_of("", 0, line) {
        return Some(declaration.name);
    }
    let entry = entry_name_range(line);
    if !entry.is_empty() {
        return Some(&line[entry]);
    }
    let (keyword, rest) = line.split_once(char::is_whitespace)?;
    if !NAMED_BLOCK_KEYWORDS.contains(&keyword) {
        return None;
    }
    identifiers(rest).find(|word| *word != EXTERN_GUARD_WORD)
}

pub struct DeclaredName {
    pub kind: &'static str,
    pub line: usize,
    pub start: usize,
    pub end: usize,
}

pub fn declared_names(text: &str) -> Vec<DeclaredName> {
    let mut found = Vec::new();
    let mut offset = 0;
    for (index, raw) in text.split_inclusive('\n').enumerate() {
        let line = raw.trim_end();
        if let Some(declaration) = declaration_of("", index + 1, line).filter(|_| !is_comment(line)) {
            let start = offset + declaration.column - 1;
            let end = start + declaration.name.len();
            found.push(DeclaredName { kind: declaration.kind.into(), line: index + 1, start, end });
        }
        offset += raw.len();
    }
    found
}

fn code_of(line: &str) -> String {
    let mut code = vec![b' '; line.len()];
    for (at, c) in outside_quotes(line) {
        if c.is_ascii() {
            code[at] = c as u8;
        }
    }
    String::from_utf8_lossy(&code).into_owned()
}

fn template_calls(line: &str) -> impl Iterator<Item = &str> {
    line.split('{').skip(1).filter_map(|part| {
        let length = part.find(|c: char| !is_identifier_char(c))?;
        (length > 0 && part[length..].starts_with('(')).then(|| &part[..length])
    })
}

fn entry_name_range(code: &str) -> Range<usize> {
    let line = code.trim_start();
    let Some((keyword, rest)) = line.split_once(char::is_whitespace) else { return 0..0 };
    if !NAMED_ENTRY_KEYWORDS.contains(&keyword) {
        return 0..0;
    }
    let name = rest.trim_start();
    let start = code.len() - name.len();
    let length = name.find(|c: char| c == ':' || c.is_whitespace()).unwrap_or(name.len());
    start..start + length
}

#[derive(Default)]
struct RuleReferences {
    lists: HashSet<String>,
    conditions: HashSet<String>,
    names: HashSet<String>,
    shapes: HashSet<String>,
    text_calls: HashSet<String>,
    rust_entries: HashSet<String>,
}

impl RuleReferences {
    fn read_sigils(&mut self, file: &str, text: &str) {
        let decls = uses::read_header(file, text).map(|header| header.decls).unwrap_or_default();
        let calls_tables = text.lines().any(|line| line.trim_end() == TEXT_PHASE_LINE);
        for reference in uses::references(text, &decls) {
            if calls_tables && reference.sigil == '@' {
                self.text_calls.insert(reference.name.clone());
            }
            let names = if reference.sigil == '@' { &mut self.lists } else { &mut self.conditions };
            names.insert(reference.name);
        }
    }

    fn read_bare(&mut self, line: &str, declared: Option<&Declaration<'_>>) {
        if line.trim_start().starts_with(USE_KEYWORD) {
            return;
        }
        let code = code_of(line);
        let head = declared.map(|declaration| declaration.column - 1);
        if let Some(Declaration { kind: Kind::Table, name, .. }) = declared
            && let Some((_, shape)) = code.split_once(':')
        {
            self.shapes.extend(identifiers(shape).next().map(str::to_owned));
            if identifiers(shape).any(|word| word == RUST_ENTRY_WORD) {
                self.rust_entries.insert(name.to_string());
            }
        }
        self.names.extend(template_calls(line).map(str::to_owned));
        let entry_name = entry_name_range(&code);
        for word in identifiers(&code) {
            let at = word.as_ptr() as usize - code.as_ptr() as usize;
            if entry_name.contains(&at) {
                continue;
            }
            let sigil = at > 0 && matches!(code.as_bytes()[at - 1], b'@' | b'%');
            if !sigil && head != Some(at) {
                self.names.insert(word.to_owned());
            }
        }
    }
}

#[derive(Default)]
struct RustReferences {
    names: HashSet<String>,
    paths: HashMap<String, HashSet<String>>,
    listed: HashMap<String, String>,
    mapped: HashSet<String>,
}

fn rust_tokens(file: &str, text: &str) -> Result<Vec<String>, String> {
    let stream: TokenStream = text.parse().map_err(|error| format!("{file}: cannot read as Rust tokens: {error}"))?;
    let mut tokens = Vec::new();
    flatten(stream, &mut tokens);
    Ok(tokens)
}

fn flatten(stream: TokenStream, tokens: &mut Vec<String>) {
    let mut joined = String::new();
    for tree in stream {
        let TokenTree::Punct(punct) = tree else {
            if !joined.is_empty() {
                tokens.push(std::mem::take(&mut joined));
            }
            match tree {
                TokenTree::Group(group) => flatten(group.stream(), tokens),
                other => tokens.push(other.to_string()),
            }
            continue;
        };
        joined.push(punct.as_char());
        if punct.spacing() == Spacing::Alone || JOINED_PUNCTUATION.contains(&joined.as_str()) || !starts_joined(&joined) {
            tokens.push(std::mem::take(&mut joined));
        }
    }
    if !joined.is_empty() {
        tokens.push(joined);
    }
}

fn starts_joined(text: &str) -> bool {
    JOINED_PUNCTUATION.iter().any(|joined| joined.starts_with(text))
}

impl RustReferences {
    fn read(&mut self, file: &str, text: &str) -> Result<(), String> {
        let tokens = rust_tokens(file, text)?;
        let holds = |name: &str| tokens.iter().any(|token| token == name);
        let (holds_list_table, holds_reader_table) = (holds(LIST_TABLE_MACRO), READER_TABLE_MACROS.iter().any(|name| holds(name)));
        let mut generics: Vec<&str> = Vec::new();
        let mut owner: Option<&str> = None;
        let mut aliases: HashMap<&str, &str> = HashMap::new();
        for window in tokens.windows(3).filter(|window| window[1] == ALIAS_KEYWORD) {
            aliases.insert(&window[2], &window[0]);
        }
        for (index, token) in tokens.iter().enumerate() {
            let before = |back: usize| index.checked_sub(back).map(|at| tokens[at].as_str());
            match token.as_str() {
                "<" => {
                    let name = if before(1) == Some("::") { before(2) } else { before(1) };
                    generics.push(name.unwrap_or_default());
                }
                ">" => owner = generics.pop(),
                "::" => {
                    let qualifier = if before(1) == Some(">") { owner } else { before(1) };
                    if let (Some(qualifier), Some(name)) = (qualifier, tokens.get(index + 1)) {
                        let qualifier = aliases.get(qualifier).copied().unwrap_or(qualifier);
                        self.paths.entry(qualifier.to_owned()).or_default().insert(name.clone());
                    }
                }
                "=>" if holds_list_table => {
                    let literal = tokens.get(index + 1).and_then(|next| whole(next).ok().flatten());
                    if let (Some(variant), Some(name)) = (before(1), literal) {
                        self.listed.insert(variant.to_owned(), name.into_owned());
                    }
                }
                "=>" if holds_reader_table => self.mapped.extend(tokens.iter().skip(index + 1).take(READER_AND_FACT).cloned()),
                _ if token.starts_with(is_identifier_char) => {
                    self.names.insert(token.clone());
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn has_path(&self, qualifiers: &[&str], name: &str) -> bool {
        qualifiers.iter().any(|&qualifier| self.paths.get(qualifier).is_some_and(|names| names.contains(name)))
    }

    fn holds(&self, declaration: &Declaration<'_>, lists: &HashSet<&str>) -> bool {
        let name = declaration.name;
        let upper = name.to_ascii_uppercase();
        let variant = variant_name(name);
        match declaration.kind {
            Kind::Class => self.has_path(&[CLASS_HANDLE], &variant),
            Kind::Fact => {
                let typed = self.has_path(&FACT_HANDLES, &upper) || self.has_path(&[CONTEXT_FACT_ENUM], &variant);
                typed || self.mapped.contains(upper.as_str())
            }
            Kind::Scan => {
                let typed = self.has_path(&SCAN_HANDLES, &upper) || self.has_path(&[CONTEXT_SCAN_ENUM], &variant);
                typed || self.mapped.contains(upper.as_str())
            }
            Kind::List => lists.contains(name),
            Kind::Map | Kind::Shape => {
                let handle = if declaration.kind == Kind::Map { upper.as_str() } else { name };
                self.names.contains(handle)
            }
            Kind::Table => {
                let reference = format!("{upper}{TABLE_REF_SUFFIX}");
                let family = |family: &TailFamily| {
                    family.table_id() == name && self.has_path(&[TAIL_FAMILY_MODULE], &family.name().to_ascii_uppercase())
                };
                self.names.contains(reference.as_str())
                    || self.has_path(&[TEXT_TABLE_HANDLE], &upper)
                    || self.paths.contains_key(name)
                    || TailFamily::ALL.iter().any(family)
                    || LexiconTable::from_name(name).is_some()
            }
            Kind::Cond | Kind::Pattern => false,
        }
    }

    fn used_lists(&self) -> HashSet<&str> {
        let used = self.listed.iter().filter(|(variant, _)| self.has_path(&[LIST_HANDLE], variant));
        used.map(|(_, name)| name.as_str()).collect()
    }
}

fn unused(declaration: &Declaration<'_>) -> Diagnostic {
    let label = <&str>::from(declaration.kind);
    Diagnostic {
        code: UNUSED_DECLARATION,
        severity: Severity::Error,
        proof_status: ProofStatus::AssumesContract,
        primary_span: Some(Span {
            file: declaration.file.to_string(),
            line: declaration.line,
            column: Some(declaration.column),
            field: label.to_string(),
            offset: None,
            len: declaration.name.len(),
            note: String::new(),
            file_only: false,
        }),
        related_spans: Vec::new(),
        rule_id: Some(declaration.name.to_string()),
        message: format!("unused {label} declaration: not referenced by .rules, Rust generated handles or TSV"),
        assumptions: vec![REFERENCE_ASSUMPTION.to_string()],
    }
}

pub fn diagnostics(rules: &[(&str, &str)], rust: &[(&str, &str)], tables: &[(&str, &str)]) -> Result<Vec<Diagnostic>, String> {
    let mut declarations: Vec<Declaration<'_>> = Vec::new();
    let mut references = RuleReferences::default();
    for &(file, text) in rules {
        references.read_sigils(file, text);
        for (index, line) in text.lines().enumerate() {
            if is_comment(line) {
                continue;
            }
            let declared = declaration_of(file, index + 1, line);
            references.read_bare(line, declared.as_ref());
            declarations.extend(declared);
        }
    }
    let class_names: HashSet<&str> = declarations
        .iter()
        .filter(|declaration| declaration.kind == Kind::Class)
        .map(|declaration| declaration.name)
        .collect();
    let mut cell_classes: HashSet<&str> = HashSet::new();
    for &(_, text) in tables {
        for line in text.lines().filter(|line| !is_comment(line)) {
            for cell in line.split('\t') {
                let class_reference = cell.strip_prefix(NEGATED_CLASS_CELL_PREFIX).unwrap_or(cell);
                cell_classes.extend(class_names.get(class_reference));
            }
        }
    }
    let mut code = RustReferences::default();
    for &(file, text) in rust {
        code.read(file, text)?;
    }
    let lists = code.used_lists();
    Ok(declarations
        .iter()
        .filter(|declaration| {
            let name = declaration.name;
            let by_rules = match declaration.kind {
                Kind::List => references.lists.contains(name),
                Kind::Cond | Kind::Pattern => references.conditions.contains(name),
                Kind::Shape => references.shapes.contains(name),
                Kind::Class => references.names.contains(name) || cell_classes.contains(name),
                Kind::Table => [&references.names, &references.text_calls, &references.rust_entries].iter().any(|used| used.contains(name)),
                Kind::Map | Kind::Fact | Kind::Scan => references.names.contains(name),
            };
            !by_rules && !code.holds(declaration, &lists)
        })
        .map(unused)
        .collect())
}
