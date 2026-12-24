use crate::rust_ident;
use crate::syntax::SyntaxError;
use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_ir::{CellShape, ColumnIR, ColumnRole, EnumKind, KeyMode, ResultType, SelectPolicy, TableCaps};
use crate::unified::lexer::{STRAY_CLOSER_MESSAGE, top_ranges};

const MAX_COLUMNS: usize = u8::MAX as usize + 1;
const FRAMES: &str = "Frames";
const SURFACE: &str = "Surface";
const SURFACE_RUN: &str = "SurfaceRun";
const UNIQUE: &str = "unique";
const PREFIX_TOKENS: &str = "Tokens(prefix)";
const WHOLE_TOKENS: &str = "Tokens(whole)";
const TOKEN: &str = "Token";
const OPTIONAL_TOKEN: &str = "Token?";
const TOKENS: &str = "Tokens";
const LEXEME: &str = "Lexeme";
const FACTS_OPEN: &str = "Facts(";
const AFTER_CALL: &str = "after";
const FILE_ORDER: &str = "file_order";
const RUN_KEYS: &str = "Tokens(prefix)·SurfaceRun";

#[derive(Clone, Copy)]
pub struct Spot<'a> {
    pub file: &'a str,
    pub line: usize,
    pub column: usize,
}

impl<'a> Spot<'a> {
    pub fn new(file: &'a str, line: usize, column: usize) -> Self {
        Spot { file, line, column }
    }
}

#[derive(Clone, Copy)]
pub struct WrappedLine {
    pub text_at: usize,
    pub line: usize,
    pub column: usize,
}

#[derive(Clone, Copy)]
struct Placement<'a> {
    start: Spot<'a>,
    wrapped: &'a [WrappedLine],
}

impl<'a> Placement<'a> {
    fn spot_at(&self, offset: usize) -> Spot<'a> {
        let started = self.wrapped.partition_point(|wrap| wrap.text_at <= offset);
        match started.checked_sub(1).map(|index| self.wrapped[index]) {
            Some(wrap) => {
                let column = wrap.column + offset - wrap.text_at;
                Spot { line: wrap.line, column, ..self.start }
            }
            None => Spot { column: self.start.column + offset, ..self.start },
        }
    }
}

#[derive(Clone, Copy)]
pub struct Piece<'a> {
    pub text: &'a str,
    pub spot: Spot<'a>,
    at: usize,
    placement: Placement<'a>,
}

impl<'a> Piece<'a> {
    pub fn new(text: &'a str, spot: Spot<'a>) -> Self {
        Piece { text, spot, at: 0, placement: Placement { start: spot, wrapped: &[] } }
    }

    pub fn of_cell(file: &'a str, cell: &'a CellInput) -> Self {
        let start = Spot::new(file, cell.line, cell.column);
        let placement = Placement { start, wrapped: &cell.wrapped };
        Piece { text: &cell.text, spot: start, at: 0, placement }
    }

    pub fn slice(&self, from: usize, to: usize) -> Piece<'a> {
        let at = self.at + from;
        let spot = self.placement.spot_at(at);
        Piece { text: &self.text[from..to], spot, at, placement: self.placement }
    }

    pub fn trim(&self) -> Piece<'a> {
        let lead = self.text.len() - self.text.trim_start().len();
        self.slice(lead, lead + self.text.trim().len())
    }

    pub fn strip_prefix(&self, prefix: &str) -> Option<Piece<'a>> {
        self.text.starts_with(prefix).then(|| self.slice(prefix.len(), self.text.len()).trim())
    }

    pub fn split_word(&self) -> (Piece<'a>, Piece<'a>) {
        match self.text.find(char::is_whitespace) {
            Some(at) => (self.slice(0, at), self.slice(at, self.text.len()).trim()),
            None => (*self, self.slice(self.text.len(), self.text.len())),
        }
    }

    pub fn split_top(&self, separator: char) -> Result<Vec<Piece<'a>>, SyntaxError> {
        let separator_len = |tail: &str| tail.starts_with(separator).then_some(separator.len_utf8());
        let parts = top_ranges(self.text, separator_len).map_err(|stray| {
            error_at(self.slice(stray.at, stray.at + 1), STRAY_CLOSER_MESSAGE)
        })?;
        Ok(parts.into_iter().map(|part| self.slice(part.start, part.end).trim()).collect())
    }
}

pub fn error_at(piece: Piece, message: impl Into<String>) -> SyntaxError {
    let first_line_len = piece.text.lines().next().map_or(0, str::len);
    SyntaxError::new(piece.spot.file, piece.spot.line, (piece.spot.column, first_line_len), message)
}

pub struct ColumnInput {
    pub role: ColumnRole,
    pub name: CellInput,
    pub shape: CellInput,
    pub after_key: Option<CellInput>,
}

pub enum PolicyInput {
    FileOrder,
    Unique,
    GroupOrder,
    HostOrder(String),
    Sections(Vec<String>),
    LongestTokens(String),
}

pub struct ShapeInput {
    pub name: String,
    pub line: usize,
    pub name_column: usize,
    pub columns: Vec<ColumnInput>,
    pub result: Option<CellInput>,
    pub used: bool,
}

pub struct SelectInput {
    pub text: CellInput,
    pub policies: Vec<PolicyInput>,
}

pub struct CellInput {
    pub text: String,
    pub line: usize,
    pub column: usize,
    pub wrapped: Vec<WrappedLine>,
}

pub struct RowInput {
    pub id: String,
    pub line: usize,
    pub column: usize,
    pub id_column: usize,
    pub cells: Vec<CellInput>,
    pub result: CellInput,
}

pub struct GroupInput {
    pub id: String,
    pub line: usize,
    pub id_column: usize,
    pub alternatives: Vec<Vec<CellInput>>,
    pub rows: Vec<RowInput>,
}

pub enum BodyInput {
    Row(RowInput),
    Group(GroupInput),
}

pub struct TableInput {
    pub name: String,
    pub shape: usize,
    pub line: usize,
    pub column: usize,
    pub name_column: usize,
    pub caps: TableCaps,
    pub select: SelectInput,
    pub body: Vec<BodyInput>,
}

#[derive(Clone, Copy)]
pub struct ResolvedShape<'s> {
    pub name: &'s str,
    pub columns: &'s [ColumnIR<'s>],
    pub result_type: ResultType,
}

pub struct TableHeader<'s> {
    pub columns: &'s [ColumnIR<'s>],
    pub result_type: ResultType,
    pub policies: Vec<SelectPolicy<'s>>,
}


fn parse_shape(shape: Piece, after: Option<Piece>, columns: &[ColumnIR]) -> Result<CellShape, SyntaxError> {
    let squeezed: String = shape.text.chars().filter(|c| !c.is_whitespace()).collect();
    let known = [
        PREFIX_TOKENS, WHOLE_TOKENS, SURFACE_RUN, SURFACE, TOKEN,
        OPTIONAL_TOKEN, TOKENS, FRAMES, LEXEME,
    ];
    let fact_kind = squeezed.strip_prefix(FACTS_OPEN).and_then(|rest| rest.strip_suffix(')')).and_then(EnumKind::from_name);
    let enum_kind = EnumKind::from_name(&squeezed);
    if let Some(mode) = KeyMode::from_name(&squeezed) {
        if let Some(after) = after {
            return Err(error_at(after, format!("`= {AFTER_CALL}(…)` is used only on {OPTIONAL_TOKEN} and closed enum columns")));
        }
        return Ok(CellShape::TextKey(mode));
    }
    if !known.contains(&squeezed.as_str()) && enum_kind.is_none() && fact_kind.is_none() {
        let enums: Vec<&str> = EnumKind::ALL.iter().map(|kind| kind.name()).collect();
        let modes = KeyMode::names().join("·");
        let message = format!("unknown column type (possible: {}·{modes}·{FACTS_OPEN}enum)·closed enum {})", known.join("·"), enums.join("·"));
        return Err(error_at(shape, message));
    }
    if let Some(kind) = fact_kind {
        if let Some(after) = after {
            return Err(error_at(after, format!("`= {AFTER_CALL}(…)` is used only on {OPTIONAL_TOKEN} and closed enum columns")));
        }
        return Ok(CellShape::Facts(kind));
    }
    if squeezed != OPTIONAL_TOKEN
        && enum_kind.is_none()
        && let Some(after) = after
    {
        return Err(error_at(after, format!("`= {AFTER_CALL}(…)` is used only on {OPTIONAL_TOKEN} and closed enum columns")));
    }
    if let Some(kind) = enum_kind {
        return match after {
            Some(after) => Ok(CellShape::DerivedEnum { kind, after: parse_after(after, columns)? }),
            None => Ok(CellShape::Enum(kind)),
        };
    }
    match squeezed.as_str() {
        PREFIX_TOKENS => Ok(CellShape::PrefixTokens),
        WHOLE_TOKENS => Ok(CellShape::WholeTokens),
        SURFACE_RUN => Ok(CellShape::SurfaceRun),
        SURFACE => Ok(CellShape::Surface),
        TOKEN => Ok(CellShape::Token),
        TOKENS => Ok(CellShape::Tokens),
        FRAMES => Ok(CellShape::Frames),
        LEXEME => Ok(CellShape::Lexeme),
        _ => {
            let Some(after) = after else {
                return Err(error_at(shape, format!("a {OPTIONAL_TOKEN} column needs `= {AFTER_CALL}(key column name)`")));
            };
            Ok(CellShape::OptionalToken { after: parse_after(after, columns)? })
        }
    }
}

fn parse_after(after: Piece, columns: &[ColumnIR]) -> Result<u8, SyntaxError> {
    let name = after.text;
    match columns.iter().position(|column| column.name == name && is_run_key(column.shape)) {
        Some(index) => Ok(index as u8),
        None => Err(error_at(after, format!("`{name}` is not a {RUN_KEYS} key column declared earlier"))),
    }
}

fn is_run_key(shape: CellShape) -> bool {
    matches!(shape, CellShape::PrefixTokens | CellShape::SurfaceRun)
}

fn parse_column<'s>(
    store: Store<'s>,
    file: &str,
    declaration: &ColumnInput,
    columns: &[ColumnIR],
) -> Result<ColumnIR<'s>, SyntaxError> {
    let role = declaration.role;
    let name = Piece::of_cell(file, &declaration.name);
    rust_ident::field_name(name.text).map_err(|reason| error_at(name, format!("column name: {reason}")))?;
    rust_ident::column_const_name(name.text).map_err(|reason| error_at(name, format!("column name: {reason}")))?;
    if columns.iter().any(|column| column.name == name.text) {
        return Err(error_at(name, format!("duplicate column name: {}", name.text)));
    }
    let after = declaration.after_key.as_ref().map(|key| Piece::of_cell(file, key));
    let shape = parse_shape(Piece::of_cell(file, &declaration.shape), after, columns)?;
    match (role, shape) {
        (ColumnRole::Key, CellShape::PrefixTokens | CellShape::SurfaceRun | CellShape::Surface)
        | (ColumnRole::Key, CellShape::TextKey(_))
        | (ColumnRole::Choose, CellShape::Token | CellShape::Tokens | CellShape::WholeTokens)
        | (ColumnRole::Choose, CellShape::Frames | CellShape::Enum(_))
        | (ColumnRole::Choose, CellShape::OptionalToken { .. } | CellShape::Lexeme | CellShape::Facts(_))
        | (ColumnRole::Choose | ColumnRole::Require, CellShape::DerivedEnum { .. })
        | (ColumnRole::Require, CellShape::OptionalToken { .. } | CellShape::Facts(_)) => {}
        _ => return Err(error_at(name, format!("this type cannot be used on a {} column", role.keyword()))),
    }
    Ok(ColumnIR { name: store.text(name.text), role, shape })
}

fn parse_sections<'s>(
    store: Store<'s>,
    at: Piece,
    names: &[String],
    result_type: ResultType,
) -> Result<SelectPolicy<'s>, SyntaxError> {
    let known = result_type.sections();
    if known.is_empty() {
        return Err(error_at(at, format!("{} result type has no section", result_type.name())));
    }
    let mut order: Vec<u8> = Vec::new();
    for name in names {
        let Some(index) = known.iter().position(|section| *section == name.as_str()) else {
            return Err(error_at(at, format!("unknown section (possible: {})", known.join("·"))));
        };
        order.push(index as u8);
    }
    if order.len() != known.len() {
        return Err(error_at(at, format!("every section must be written once ({})", known.join("·"))));
    }
    Ok(SelectPolicy::Sections { order: store.slice_from_iter(order) })
}

fn parse_policy<'s>(
    store: Store<'s>,
    at: Piece,
    policy: &PolicyInput,
    columns: &[ColumnIR],
    result_type: ResultType,
) -> Result<SelectPolicy<'s>, SyntaxError> {
    match policy {
        PolicyInput::FileOrder => Ok(SelectPolicy::FileOrder),
        PolicyInput::Unique => Ok(SelectPolicy::Unique),
        PolicyInput::GroupOrder => Ok(SelectPolicy::GroupOrder),
        PolicyInput::HostOrder(name) => {
            let is_enum = |column: &ColumnIR| column.name == name && matches!(column.shape, CellShape::Enum(_));
            match columns.iter().position(is_enum) {
                Some(index) => Ok(SelectPolicy::HostOrder { column: index as u8 }),
                None => Err(error_at(at, format!("`{name}` is not a closed enum column declared earlier"))),
            }
        }
        PolicyInput::Sections(names) => parse_sections(store, at, names, result_type),
        PolicyInput::LongestTokens(name) => {
            let longest_key = |shape: CellShape| is_run_key(shape) || matches!(shape, CellShape::TextKey(_));
            match columns.iter().position(|column| column.name == *name && longest_key(column.shape)) {
                Some(index) => Ok(SelectPolicy::LongestTokens { column: index as u8 }),
                None => {
                    let message = format!("`{name}` is not a {RUN_KEYS}, Prefix, Suffix, Whole or LastWord key column");
                    Err(error_at(at, message))
                }
            }
        }
    }
}

fn check_unique_shape(at: Piece, columns: &[ColumnIR], policies: &[SelectPolicy]) -> Result<(), SyntaxError> {
    let has_surface = columns.iter().any(|column| column.shape == CellShape::Surface);
    if policies == [SelectPolicy::Unique] {
        let only_surface_key = matches!(
            columns,
            [ColumnIR { role: ColumnRole::Key, shape: CellShape::Surface | CellShape::TextKey(KeyMode::Whole), .. }]
        );
        if !only_surface_key {
            return Err(error_at(at, format!("a `{UNIQUE}` table has only one {SURFACE} key column")));
        }
        return Ok(());
    }
    if policies.contains(&SelectPolicy::Unique) {
        return Err(error_at(at, format!("`{UNIQUE}` cannot be used with other selection policies")));
    }
    if has_surface {
        return Err(error_at(at, format!("a {SURFACE} column is used only in a `select {UNIQUE}` table")));
    }
    if policies.last() != Some(&SelectPolicy::FileOrder) {
        return Err(error_at(at, format!("selection policies must end with `{FILE_ORDER}`, which breaks ties")));
    }
    Ok(())
}

pub fn resolve_shape<'s>(store: Store<'s>, file: &str, shape: &ShapeInput) -> Result<ResolvedShape<'s>, SyntaxError> {
    let mut columns: Vec<ColumnIR> = Vec::new();
    for declaration in &shape.columns {
        if columns.len() >= MAX_COLUMNS {
            let message = format!("too many columns (at most {MAX_COLUMNS})");
            return Err(error_at(Piece::of_cell(file, &declaration.name), message));
        }
        let column = parse_column(store, file, declaration, &columns)?;
        columns.push(column);
    }
    let Some(result) = &shape.result else {
        let message = format!("shape `{}` has no `-> result type`", shape.name);
        return Err(error_at(Piece::new(&shape.name, Spot::new(file, shape.line, shape.name_column)), message));
    };
    let result_word = Piece::of_cell(file, result);
    let Some(result_type) = ResultType::ALL.into_iter().find(|kind| kind.name() == result_word.text) else {
        let known: Vec<&str> = ResultType::ALL.iter().map(|kind| kind.name()).collect();
        return Err(error_at(result_word, format!("unknown result type (possible: {})", known.join("·"))));
    };
    Ok(ResolvedShape { name: store.text(&shape.name), columns: store.slice_from_iter(columns), result_type })
}

pub fn parse_header<'s>(
    store: Store<'s>,
    file: &str,
    shape: ResolvedShape<'s>,
    select: &SelectInput,
) -> Result<TableHeader<'s>, SyntaxError> {
    let ResolvedShape { columns, result_type, .. } = shape;
    let policy_at = Piece::of_cell(file, &select.text);
    let mut policies: Vec<SelectPolicy> = Vec::new();
    for policy in &select.policies {
        let parsed = parse_policy(store, policy_at, policy, columns, result_type)?;
        if policies.contains(&parsed) {
            return Err(error_at(policy_at, "same selection policy twice"));
        }
        policies.push(parsed);
    }
    check_unique_shape(policy_at, columns, &policies)?;
    Ok(TableHeader { columns, result_type, policies })
}
