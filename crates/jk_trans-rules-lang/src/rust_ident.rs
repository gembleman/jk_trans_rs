use std::collections::{HashMap, HashSet};

const HANDLE_SUFFIX: &str = "_REF";
const INPUT_SUFFIX: &str = "In";
const PROBE_SUFFIX: &str = "Probe";
const CHOOSE_INPUT_SUFFIX: &str = "ChooseIn";
const REQUIRE_INPUT_SUFFIX: &str = "RequireIn";
const LOWER_RULE: &str = "[a-z][a-z0-9_]*";
const TYPE_RULE: &str = "[A-Z][A-Za-z0-9]*";
const EMPTY_REASON: &str = "is empty";
pub(crate) const TAIL_PAIRS_CONST: &str = "PAIRS";
const TAIL_MODULE_CONSTS: [&str; 1] = [TAIL_PAIRS_CONST];
pub(crate) const SHAPE_COLUMN_COUNT_CONST: &str = "COLUMN_COUNT";
const SHAPE_TRAIT_CONSTS: [&str; 1] = [SHAPE_COLUMN_COUNT_CONST];

const RUST_KEYWORDS: [&str; 51] = [
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
    "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro", "override",
    "priv", "typeof", "unsized", "virtual", "yield", "try",
];
const RUST_2024_KEYWORDS: [&str; 1] = ["gen"];

fn is_lower_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_type_ident(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_uppercase()) && chars.all(|c| c.is_ascii_alphanumeric())
}

fn is_keyword(name: &str) -> bool {
    RUST_KEYWORDS.contains(&name) || RUST_2024_KEYWORDS.contains(&name)
}

fn alphabet(name: &str, rule: &str, fits: fn(&str) -> bool) -> Result<(), String> {
    if name.is_empty() {
        return Err(EMPTY_REASON.to_owned());
    }
    if !fits(name) {
        return Err(format!("`{name}` must have the form {rule}"));
    }
    Ok(())
}

fn lower_ident(name: &str) -> Result<(), String> {
    alphabet(name, LOWER_RULE, is_lower_ident)
}

fn not_keyword(name: &str, place: &str) -> Result<(), String> {
    if is_keyword(name) {
        return Err(format!("`{name}` is a Rust reserved word and cannot be a {place} name"));
    }
    Ok(())
}

pub(crate) fn const_name(name: &str) -> Result<String, String> {
    lower_ident(name)?;
    Ok(name.to_ascii_uppercase())
}

pub(crate) fn tail_row_const_name(row: &str) -> Result<String, String> {
    let name = const_name(row)?;
    if TAIL_MODULE_CONSTS.contains(&name.as_str()) {
        return Err(format!("`{row}` has the same name as the generated constant {name} of the tail row module"));
    }
    Ok(name)
}

pub(crate) fn column_const_name(column: &str) -> Result<String, String> {
    let name = const_name(column)?;
    if SHAPE_TRAIT_CONSTS.contains(&name.as_str()) {
        return Err(format!("`{column}` has the same name as the constant {name} of the Shape trait that shape types implement"));
    }
    Ok(name)
}

pub(crate) fn family_const_name(family: &str) -> Result<String, String> {
    alphabet(family, TYPE_RULE, is_type_ident)?;
    Ok(family.to_ascii_uppercase())
}

pub(crate) fn handle_name(table: &str) -> Result<String, String> {
    Ok(format!("{}{HANDLE_SUFFIX}", const_name(table)?))
}

pub(crate) fn type_name(name: &str) -> Result<String, String> {
    alphabet(name, TYPE_RULE, is_type_ident)?;
    not_keyword(name, "type")?;
    Ok(name.to_owned())
}

pub(crate) fn field_name(name: &str) -> Result<String, String> {
    lower_ident(name)?;
    not_keyword(name, "field")?;
    Ok(name.to_owned())
}

pub(crate) fn module_name(name: &str) -> Result<String, String> {
    lower_ident(name)?;
    not_keyword(name, "module")?;
    Ok(name.to_owned())
}

pub(crate) struct ShapeTypes {
    pub shape: String,
    pub input: String,
    pub probe: String,
    pub choose_input: String,
    pub require_input: String,
}

pub(crate) fn shape_types(shape: &str) -> Result<ShapeTypes, String> {
    let shape = type_name(shape)?;
    Ok(ShapeTypes {
        input: format!("{shape}{INPUT_SUFFIX}"),
        probe: format!("{shape}{PROBE_SUFFIX}"),
        choose_input: format!("{shape}{CHOOSE_INPUT_SUFFIX}"),
        require_input: format!("{shape}{REQUIRE_INPUT_SUFFIX}"),
        shape,
    })
}

impl ShapeTypes {
    fn named(&self) -> [(&str, &'static str); 5] {
        [
            (&self.shape, "shape type"),
            (&self.input, "input type"),
            (&self.probe, "probe type"),
            (&self.choose_input, "choose input type"),
            (&self.require_input, "require input type"),
        ]
    }
}

pub(crate) struct EmittedNames {
    origins: HashMap<String, String>,
    shapes: HashSet<String>,
}

impl EmittedNames {
    pub(crate) fn new() -> EmittedNames {
        EmittedNames { origins: HashMap::new(), shapes: HashSet::new() }
    }

    pub(crate) fn reserve(&mut self, names: &[&str], origin: &str) {
        for name in names {
            self.origins.insert((*name).to_owned(), origin.to_owned());
        }
    }

    pub(crate) fn claim(&mut self, name: &str, origin: String) -> Result<(), String> {
        match self.origins.get(name) {
            Some(first) => Err(format!("duplicate generated code name `{name}`: {first} / {origin}")),
            None => {
                self.origins.insert(name.to_owned(), origin);
                Ok(())
            }
        }
    }

    pub(crate) fn claim_table(&mut self, id: &str, shape: &str, has_tail_rows: bool) -> Result<(), String> {
        let handle = handle_name(id).map_err(|reason| format!("table name: {reason}"))?;
        self.claim(&handle, format!("handle of table `{id}`"))?;
        if has_tail_rows {
            let module = module_name(id).map_err(|reason| format!("table name: {reason}"))?;
            self.claim(&module, format!("tail row module of table `{id}`"))?;
        }
        let types = shape_types(shape).map_err(|reason| format!("shape name: {reason}"))?;
        if self.shapes.insert(types.shape.clone()) {
            for (name, role) in types.named() {
                self.claim(name, format!("{role} of shape `{shape}` (first used by table `{id}`)"))?;
            }
        }
        Ok(())
    }
}
