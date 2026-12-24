use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use jk_trans_rules_ir::class_ir::ClassProgram;
use jk_trans_rules_ir::nominal_guard::{
    Clause, Cmp, CopulaTail, ExplanationNoArm, FunctionScan, GuardAtom, GuardContext, NegativeArm, Particle, Polarity,
};

use super::admit::Admitted;
use super::admit_guards::{GuardItem, admit_guards};
use super::error::{FileError, Span, UnifiedError};
use super::hir::{File, GuardClauseDecl, GuardRowDecl, GuardsDecl};
use super::names::{camel_case, is_identifier};
use crate::class_emit::variant_name;
use crate::rust_ident::module_name;

const GUARD_MEMBERSHIP: &str = " in ";
const GUARD_NEGATION: &str = "not ";
const SEM_CLASS_PATH: &str = "SemClass";
const NAME_MESSAGE: &str = "the name must be lower-case letters, digits and underscores";

pub(super) struct LoweredRow {
    pub name: String,
    pub label: String,
    pub atoms: Vec<String>,
}

pub(super) struct LoweredBlock {
    pub name: String,
    pub context: &'static str,
    pub rows: Vec<LoweredRow>,
}

struct RowSite<'a> {
    label: &'a str,
    block: &'a str,
    row: &'a str,
    name_at: Span,
}

type AtomLowering = fn(&mut Lowering<'_>, &RowSite<'_>, &[GuardClauseDecl]) -> Option<Vec<String>>;

struct Context {
    name: &'static str,
    atoms: AtomLowering,
}

static CONTEXTS: [Context; 5] = [
    Context { name: CopulaTail::NAME, atoms: lower_atoms::<CopulaTail> },
    Context { name: ExplanationNoArm::NAME, atoms: lower_atoms::<ExplanationNoArm> },
    Context { name: FunctionScan::NAME, atoms: lower_atoms::<FunctionScan> },
    Context { name: NegativeArm::NAME, atoms: lower_atoms::<NegativeArm> },
    Context { name: Particle::NAME, atoms: lower_atoms::<Particle> },
];

struct Lowering<'a> {
    classes: &'a ClassProgram,
    errors: Vec<FileError>,
    blocks: Vec<LoweredBlock>,
    blocks_seen: HashSet<String>,
    labels: HashMap<String, String>,
}

fn malformed_when(part: &str) -> String {
    format!("a when clause must have the form `field in class`, `number comparison value` or `[not ]flag`: `{part}`")
}

fn parse_clause(part: &str) -> Option<Clause<'_, &str>> {
    if let Some((field, class)) = part.split_once(GUARD_MEMBERSHIP) {
        let (field, class) = (field.trim(), class.trim());
        return is_identifier(class).then_some(Clause::In(field, class));
    }
    for cmp in Cmp::ALL {
        if let Some((name, value)) = part.split_once(format!(" {} ", cmp.name()).as_str()) {
            return Some(Clause::Count(name.trim(), cmp, value.trim().parse().ok()?));
        }
    }
    Some(match part.strip_prefix(GUARD_NEGATION) {
        Some(name) => Clause::Flag(name.trim(), Polarity::Negated),
        None => Clause::Flag(part, Polarity::Asserted),
    })
}

fn class_index(classes: &ClassProgram, name: &str) -> Option<usize> {
    classes.classes.iter().position(|class| class.name == name)
}

fn lower_atoms<X: GuardContext>(
    lowering: &mut Lowering<'_>,
    site: &RowSite<'_>,
    clauses: &[GuardClauseDecl],
) -> Option<Vec<String>>
where
    X::Atom<usize>: GuardAtom<usize>,
{
    let classes = lowering.classes;
    let class_source = |index: usize| format!("{SEM_CLASS_PATH}::{}", variant_name(&classes.classes[index].name));
    let mut atoms = Vec::new();
    for decl in clauses {
        let part = decl.text.as_str();
        let Some(clause) = parse_clause(part).filter(Clause::is_known_name) else {
            lowering.clause_error(site, decl, malformed_when(part));
            return None;
        };
        let clause = match clause {
            Clause::In(name, class) => {
                let Some(index) = class_index(classes, class) else {
                    lowering.clause_error(site, decl, format!("undeclared class `{class}`"));
                    return None;
                };
                Clause::In(name, index)
            }
            Clause::Flag(name, polarity) => Clause::Flag(name, polarity),
            Clause::Count(name, cmp, value) => Clause::Count(name, cmp, value),
        };
        let name = clause.name().to_string();
        let Some(atom) = <X::Atom<usize> as GuardAtom<usize>>::from_clause(clause) else {
            let message = format!("context `{}` cannot evaluate the when condition `{name}`", X::NAME);
            lowering.clause_error(site, decl, message);
            return None;
        };
        atoms.push(atom.rust_source(&class_source));
    }
    Some(atoms)
}

impl Lowering<'_> {
    fn row_error(&mut self, site: &RowSite<'_>, message: String) {
        let text = format!("guards {}.{}: {message}", site.block, site.row);
        self.errors.push(UnifiedError::at(site.name_at, text).in_file(site.label));
    }

    fn clause_error(&mut self, site: &RowSite<'_>, clause: &GuardClauseDecl, message: String) {
        let text = format!("guards {}.{}: {message}", site.block, site.row);
        self.errors.push(UnifiedError::at(clause.span, text).in_file(site.label));
    }

    fn block_error(&mut self, label: &str, decl: &GuardsDecl, at: Span, message: String) {
        let text = format!("guards {}: {message}", decl.name);
        self.errors.push(UnifiedError::at(at, text).in_file(label));
    }

    fn lower_block(&mut self, label: &str, decl: &GuardsDecl) {
        if !is_identifier(&decl.name) {
            return self.block_error(label, decl, decl.at, NAME_MESSAGE.to_string());
        }
        if let Err(reason) = module_name(&decl.name) {
            return self.block_error(label, decl, decl.at, reason);
        }
        if !self.blocks_seen.insert(decl.name.clone()) {
            return self.block_error(label, decl, decl.at, "declared twice".to_string());
        }
        let Some(context) = CONTEXTS.iter().find(|context| context.name == decl.context) else {
            let known: Vec<&str> = CONTEXTS.iter().map(|context| context.name).collect();
            let message = format!("unknown context `{}` ({})", decl.context, known.join("|"));
            return self.block_error(label, decl, decl.context_at, message);
        };
        if decl.rows.is_empty() {
            return self.block_error(label, decl, decl.head, "no rows".to_string());
        }
        let rows = decl.rows.iter().filter_map(|row| self.lower_row(label, decl, context, row)).collect();
        self.blocks.push(LoweredBlock { name: decl.name.clone(), context: context.name, rows });
    }

    fn claim_label(&mut self, site: &RowSite<'_>, label: &str) -> bool {
        let path = format!("{}.{}", site.block, site.row);
        let first = match self.labels.entry(label.to_string()) {
            Entry::Vacant(slot) => {
                slot.insert(path);
                return true;
            }
            Entry::Occupied(slot) => slot.get().clone(),
        };
        if first == path {
            let text = format!("guards {}: row `{}` appears twice", site.block, site.row);
            self.errors.push(UnifiedError::at(site.name_at, text).in_file(site.label));
        } else {
            let message = format!("label `{label}` overlaps `{first}` (same enum variant name)");
            self.row_error(site, message);
        }
        false
    }

    fn lower_row(
        &mut self,
        label: &str,
        decl: &GuardsDecl,
        context: &Context,
        row: &GuardRowDecl,
    ) -> Option<LoweredRow> {
        let name_at = Span { len: row.name.len().max(1), ..row.head };
        let site = RowSite { label, block: &decl.name, row: &row.name, name_at };
        if !is_identifier(&row.name) {
            self.row_error(&site, NAME_MESSAGE.to_string());
            return None;
        }
        if row.clauses.is_empty() {
            self.row_error(&site, malformed_when(&row.name));
            return None;
        }
        let row_label = camel_case(&row.name);
        if !self.claim_label(&site, &row_label) {
            return None;
        }
        let atoms = (context.atoms)(self, &site, &row.clauses)?;
        Some(LoweredRow { name: row.name.clone(), label: row_label, atoms })
    }
}

pub(super) fn lower_guards(
    files: &[(String, Rc<File>)],
    classes: &ClassProgram,
) -> Result<Vec<LoweredBlock>, Vec<FileError>> {
    let mut lowering = Lowering {
        classes,
        errors: Vec::new(),
        blocks: Vec::new(),
        blocks_seen: HashSet::new(),
        labels: HashMap::new(),
    };
    for (label, file) in files {
        let Admitted { items, errors } = admit_guards(file);
        lowering.errors.extend(errors.into_iter().map(|error| error.in_file(label)));
        for item in items {
            match item {
                GuardItem::Guards(decl) => lowering.lower_block(label, decl),
                GuardItem::Module => {}
            }
        }
    }
    if lowering.errors.is_empty() { Ok(lowering.blocks) } else { Err(lowering.errors) }
}
