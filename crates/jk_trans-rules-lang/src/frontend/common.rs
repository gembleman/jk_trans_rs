use super::*;
use crate::unified::{CellInput, CommonBodyInput, CommonDeclInput, CommonEntry};
use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::reader::Reader as RuleReader;

#[derive(Clone)]
pub struct CommonDecl {
    pub kind: CommonKind,
    pub name: StrId,
    pub line: usize,
    pub span: SourceSpan,
    pub name_span: SourceSpan,
    pub body_spans: Vec<SourceSpan>,
    pub body: CommonBody,
}

pub struct CommonIR {
    pub ir: OwnedRewriteIR,
    pub decls: Vec<CommonDecl>,
    classes: HashSet<String>,
}

struct Declaration<'t> {
    decl: &'t CommonDeclInput,
    file: &'t str,
    source: SourceId,
}

struct Lowered<'t, 's> {
    decl: &'t CommonDeclInput,
    file: &'t str,
    source: SourceId,
    name: &'s str,
    words: Vec<&'s str>,
    tests: Vec<cp::Test>,
}

impl Lowered<'_, '_> {
    fn is_blank(&self) -> bool {
        match self.decl.kind {
            CommonKind::List => self.words.is_empty(),
            CommonKind::Cond | CommonKind::Pattern => cells_of(self.decl).iter().any(|cell| cell.text.trim().is_empty()),
        }
    }
}

pub fn resolve_common_modules(modules: &cst::Modules, classes: &ClassProgram) -> Result<CommonIR, Vec<SyntaxError>> {
    let bump = Bump::new();
    let store = Store::new(&bump);
    let lowered = admitted(modules, store)?;
    build(&lowered, classes.names(), store)
}

pub fn registry_of(modules: &cst::Modules) -> uses::Registry {
    let mut registry = uses::Registry::default();
    for file in &modules.files {
        registry.add_module(&file.module);
        for entry in file.common.iter().flat_map(|common| &common.entries) {
            if let CommonEntry::Decl(decl) = entry {
                registry.add_name(uses::sigil_of(decl.kind), &decl.name, &file.module);
            }
        }
    }
    registry
}

#[derive(Default)]
pub struct CommonLists {
    registry: uses::Registry,
    words: BTreeMap<String, Vec<String>>,
}

impl CommonLists {
    pub fn registry(&self) -> &uses::Registry {
        &self.registry
    }

    pub fn words(&self, name: &str) -> Option<&[String]> {
        self.words.get(name).map(Vec::as_slice)
    }
}

pub fn declared_lists(modules: &cst::Modules) -> Result<CommonLists, Vec<SyntaxError>> {
    let bump = Bump::new();
    let lowered = admitted(modules, Store::new(&bump))?;
    let words = list_words(&lowered)?
        .into_iter()
        .map(|(name, words)| (name.to_owned(), words.into_iter().map(str::to_owned).collect()))
        .collect();
    Ok(CommonLists { registry: registry_of(modules), words })
}

pub fn check_uses(modules: &cst::Modules, registry: &uses::Registry) -> Result<(), SyntaxError> {
    let defines_common = modules.reader == RuleReader::Common;
    let views: Vec<uses::FileView> =
        modules.files.iter().map(|file| uses::FileView { file: &file.path, text: &file.text, module: defines_common.then_some(file.module.as_str()) }).collect();
    uses::check(&views, registry)
}

pub fn fix_uses_text(modules: &cst::Modules, file_index: usize, registry: &uses::Registry) -> Result<String, SyntaxError> {
    let defines_common = modules.reader == RuleReader::Common;
    let file = &modules.files[file_index];
    uses::fix_text(&uses::FileView { file: &file.path, text: &file.text, module: defines_common.then_some(file.module.as_str()) }, registry)
}

fn admitted<'t, 's>(modules: &'t cst::Modules, store: Store<'s>) -> Result<Vec<Lowered<'t, 's>>, Vec<SyntaxError>> {
    let mut declarations = Vec::new();
    let mut errors = Vec::new();
    gather(modules, 0, &mut declarations, &mut errors);
    let lowered = admit(declarations, store, &mut errors);
    if errors.is_empty() { Ok(lowered) } else { Err(errors) }
}

fn gather<'t>(modules: &'t cst::Modules, index: usize, out: &mut Vec<Declaration<'t>>, errors: &mut Vec<SyntaxError>) {
    let file = &modules.files[index];
    let Some(common) = &file.common else {
        let message = format!("a common file starts with a `phase {}` header", RuleReader::Common.head().name());
        errors.push(SyntaxError::file_wide(&file.path, message));
        return;
    };
    let mut children = file.children.iter();
    for entry in &common.entries {
        match entry {
            CommonEntry::Module => {
                if let Some(&child) = children.next() {
                    gather(modules, child, out, errors);
                }
            }
            CommonEntry::Decl(decl) => out.push(Declaration { decl, file: &file.path, source: SourceId(index as u32) }),
        }
    }
}

fn cell_error(file: &str, cell: &CellInput, Spanned { start, len, message }: Spanned) -> SyntaxError {
    SyntaxError::new(file, cell.line, (cell.column + start, len), message)
}

fn lowered_words(file: &str, cell: &CellInput) -> Result<Vec<String>, SyntaxError> {
    let _source = census::source(file);
    let _reading = census::reading("common_list", &cell.text);
    format::lower_list(&cell.text).map_err(|error| cell_error(file, cell, error))
}

fn parsed_tests(file: &str, decl: &CommonDeclInput) -> Result<Vec<cp::Test>, Vec<SyntaxError>> {
    let _source = census::source(file);
    let reading = if decl.kind == CommonKind::Cond { "common_cond" } else { "common_slot" };
    let mut tests = Vec::new();
    let mut errors = Vec::new();
    for (index, cell) in cells_of(decl).into_iter().enumerate() {
        let _reading = census::reading(reading, &cell.text);
        match cp::Test::parse(&cell.text, COMMON) {
            Ok(test) => tests.push(test),
            Err(failure) => errors.push(located_at(file, decl, index, failure.range, &failure.message)),
        }
    }
    if errors.is_empty() { Ok(tests) } else { Err(errors) }
}

fn admit<'t, 's>(declarations: Vec<Declaration<'t>>, store: Store<'s>, errors: &mut Vec<SyntaxError>) -> Vec<Lowered<'t, 's>> {
    let mut out = Vec::new();
    for declaration in declarations {
        match lowered(declaration, store) {
            Ok(item) => out.push(item),
            Err(found) => errors.extend(found),
        }
    }
    out
}

fn lowered<'t, 's>(declaration: Declaration<'t>, store: Store<'s>) -> Result<Lowered<'t, 's>, Vec<SyntaxError>> {
    let Declaration { decl, file, source } = declaration;
    let (words, tests) = match (&decl.body, decl.kind) {
        (CommonBodyInput::Cell(cell), CommonKind::List) => {
            (lowered_words(file, cell).map_err(|error| vec![error])?, Vec::new())
        }
        (CommonBodyInput::Slots(slots), _) if slots.is_empty() => {
            return Err(vec![named_at(file, decl, "missing required field: slot")]);
        }
        _ if cells_of(decl).iter().any(|cell| cell.text.trim().is_empty()) => (Vec::new(), Vec::new()),
        _ => (Vec::new(), parsed_tests(file, decl)?),
    };
    let (name_line, name_column) = decl.name_at;
    let name_site = (name_line, (name_column, decl.name.len()));
    let word_site = cells_of(decl).first().map_or(name_site, |cell| (cell.line, (cell.column, cell.shown.len())));
    let unwritable: Vec<SyntaxError> = std::iter::once((name_site, &decl.name))
        .chain(words.iter().map(|word| (word_site, word)))
        .filter_map(|((line, span), cell)| format::check_cell(file, line, span, cell).err())
        .collect();
    if !unwritable.is_empty() {
        return Err(unwritable);
    }
    let name = store.text(&decl.name);
    let words = words.iter().map(|word| store.text(word)).collect();
    Ok(Lowered { decl, file, source, name, words, tests })
}

pub(super) struct Scope<'s> {
    words: HashMap<&'s str, Vec<&'s str>>,
    pub(super) conds: HashMap<&'s str, Vec<Vec<tc::Cond<'s>>>>,
    patterns: HashSet<&'s str>,
    classes: HashSet<String>,
}

impl<'s> cond_parse::Names<'s> for Scope<'s> {
    fn words(&self, name: &str) -> Option<Vec<&'s str>> {
        self.words.get(name).cloned()
    }
    fn cond(&self, name: &str) -> Option<&Vec<Vec<tc::Cond<'s>>>> {
        self.conds.get(name)
    }
    fn is_pattern(&self, name: &str) -> bool {
        self.patterns.contains(name)
    }
    fn is_class(&self, name: &str) -> bool {
        self.classes.contains(name)
    }
    fn extern_guard(&self, _name: &str) -> bool {
        false
    }
}

fn cells_of(decl: &CommonDeclInput) -> Vec<&CellInput> {
    match &decl.body {
        CommonBodyInput::Cell(cell) => vec![cell],
        CommonBodyInput::Slots(slots) => slots.iter().map(|slot| &slot.cell).collect(),
    }
}

fn slot_quants(decl: &CommonDeclInput) -> Vec<rs::Quant> {
    match &decl.body {
        CommonBodyInput::Cell(_) => Vec::new(),
        CommonBodyInput::Slots(slots) => slots.iter().map(|slot| slot.quant).collect(),
    }
}

fn piece_field(kind: CommonKind, number: usize) -> String {
    match kind {
        CommonKind::List => "words".to_string(),
        CommonKind::Cond => "when".to_string(),
        CommonKind::Pattern => format!("slot {number}"),
    }
}

fn span_of(source: SourceId, (start, end): (usize, usize)) -> SourceSpan {
    SourceSpan { source, start: start as u32, end: end as u32 }
}

fn named_at(file: &str, decl: &CommonDeclInput, message: &str) -> SyntaxError {
    let (line, column) = decl.name_at;
    SyntaxError::new(file, line, (column, decl.name.len()), message)
}

fn located(item: &Lowered<'_, '_>, message: &str) -> SyntaxError {
    named_at(item.file, item.decl, message)
}

fn located_at(file: &str, decl: &CommonDeclInput, index: usize, inside: Option<(usize, usize)>, message: &str) -> SyntaxError {
    let cell = cells_of(decl)[index];
    let (start, len) = inside.unwrap_or((0, cell.shown.len()));
    let before = &cell.text[..start];
    let (line, column) = match before.rfind('\n') {
        Some(last) => (cell.line + before.matches('\n').count(), start - last - 1),
        None => (cell.line, cell.column + start),
    };
    let mut error = SyntaxError::new(file, line, (column, len), message);
    error.field = Some(piece_field(decl.kind, index));
    error
}

type ListWords<'s> = HashMap<&'s str, Vec<&'s str>>;

fn list_words<'s>(lowered: &[Lowered<'_, 's>]) -> Result<ListWords<'s>, Vec<SyntaxError>> {
    let mut words = HashMap::new();
    let mut seen: HashSet<(bool, &str)> = HashSet::new();
    let mut errors = Vec::new();
    for item in lowered {
        if !seen.insert((item.decl.kind == CommonKind::List, item.name)) {
            errors.push(located(item, "duplicate name"));
        } else if item.is_blank() {
            errors.push(located(item, "body is empty"));
        } else if item.decl.kind == CommonKind::List {
            words.insert(item.name, item.words.clone());
        }
    }
    if errors.is_empty() { Ok(words) } else { Err(errors) }
}

fn cond_body<'s>(
    item: &Lowered<'_, 's>,
    scope: &mut Scope<'s>,
    builder: &mut Builder,
    store: Store<'s>,
) -> Result<CommonBody, SyntaxError> {
    let _source = census::source(item.file);
    let _reading = census::continuing("common_cond");
    let lowered = item.tests[0].lower(scope, store);
    let alts = lowered.map_err(|failure| {
        scope.conds.insert(item.name, Vec::new());
        located_at(item.file, item.decl, 0, failure.range, &failure.message)
    })?;
    let terms = builder.terms(&alts);
    scope.conds.insert(item.name, alts);
    Ok(CommonBody::Cond { terms: terms.map_err(|message| located(item, &message))? })
}

fn pattern_body<'s>(
    item: &Lowered<'_, 's>,
    scope: &mut Scope<'s>,
    builder: &mut Builder,
    store: Store<'s>,
) -> Result<CommonBody, Vec<SyntaxError>> {
    let _source = census::source(item.file);
    let _reading = census::continuing("common_slot");
    let mut slots = Vec::new();
    let mut errors = Vec::new();
    let quants = slot_quants(item.decl);
    for (index, test) in item.tests.iter().enumerate() {
        match test.lower(scope, store) {
            Ok(alts) => slots.push(rs::Slot::new(quants[index], alts)),
            Err(failure) => errors.push(located_at(item.file, item.decl, index, failure.range, &failure.message)),
        }
    }
    scope.patterns.insert(item.name);
    if !errors.is_empty() {
        return Err(errors);
    }
    let slots = builder.slots(&slots).map_err(|message| vec![located(item, &message)])?;
    Ok(CommonBody::Pattern { slots })
}

fn build<'s>(lowered: &[Lowered<'_, 's>], classes: HashSet<String>, store: Store<'s>) -> Result<CommonIR, Vec<SyntaxError>> {
    let mut scope = Scope { words: list_words(lowered)?, conds: HashMap::new(), patterns: HashSet::new(), classes };
    let mut builder = Builder::new();
    let mut decls = Vec::new();
    let mut errors = Vec::new();
    for item in lowered {
        let name = builder.text(item.name);
        let body = match item.decl.kind {
            CommonKind::List => {
                let ids: Vec<StrId> = item.words.iter().map(|word| builder.text(word)).collect();
                Ok(CommonBody::List { words: builder.ir.alloc(ids) })
            }
            CommonKind::Cond => cond_body(item, &mut scope, &mut builder, store).map_err(|error| vec![error]),
            CommonKind::Pattern => pattern_body(item, &mut scope, &mut builder, store),
        };
        let body = match body {
            Ok(body) => body,
            Err(found) => {
                errors.extend(found);
                continue;
            }
        };
        let body_spans = cells_of(item.decl).iter().map(|cell| span_of(item.source, (cell.start, cell.end))).collect();
        decls.push(CommonDecl {
            kind: item.decl.kind,
            name,
            line: item.decl.line,
            span: span_of(item.source, item.decl.span),
            name_span: span_of(item.source, item.decl.name_span),
            body_spans,
            body,
        });
    }
    if errors.is_empty() { Ok(CommonIR { ir: builder.ir, decls, classes: scope.classes }) } else { Err(errors) }
}

pub fn to_lists(common: &CommonIR) -> Lists<'_> {
    let view = common.ir.view();
    let reader = Reader::new(&view);
    let (mut words, mut conds, mut patterns) = (HashMap::new(), HashMap::new(), HashMap::new());
    for decl in &common.decls {
        let name = reader.text(decl.name);
        match decl.body {
            CommonBody::List { words: ids } => {
                words.insert(name, view.slice(ids).iter().map(|&id| reader.text(id)).collect());
            }
            CommonBody::Cond { terms } => {
                conds.insert(name, reader.terms(terms));
            }
            CommonBody::Pattern { slots } => {
                patterns.insert(name, reader.slots(slots));
            }
        }
    }
    Lists::from_parts(words, conds, patterns, common.classes.clone())
}

impl CommonIR {
    pub fn decl_table(&self) -> (Vec<CommonDeclIR>, Vec<SpanPair>) {
        let pair = |span: SourceSpan| (span.start, span.end);
        let (mut decls, mut spans) = (Vec::new(), Vec::new());
        for decl in &self.decls {
            let body_spans = SliceId::new(spans.len() as u32, decl.body_spans.len() as u32);
            spans.extend(decl.body_spans.iter().map(|&span| pair(span)));
            let kind = match decl.kind {
                CommonKind::List => CommonKindIR::List,
                CommonKind::Cond => CommonKindIR::Cond,
                CommonKind::Pattern => CommonKindIR::Pattern,
            };
            decls.push(CommonDeclIR { kind, name: decl.name, line: decl.line as u32, span: pair(decl.span), name_span: pair(decl.name_span), body_spans, body: decl.body });
        }
        (decls, spans)
    }

    pub fn count(&self, kind: CommonKind) -> usize {
        self.decls.iter().filter(|decl| decl.kind == kind).count()
    }
}
