use std::collections::HashMap;

use super::potential_stem;
use crate::conjugate::{PredKind, PredOp, Stem};
use crate::data_table::{self, DataTable, Row};
use crate::layer::{Join, Layer};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::COMPOUND_V2_FORM;
use crate::transfer::layers::StemLayers;

const ANY_V1: &str = "*";
const ANY_GUARD: &str = "*";
const NEGATED_V1: &str = "!";
const SLOT: &str = "{}";

type CompoundTable = HashMap<&'static str, Vec<CompoundRule>>;

enum V1Match {
    Any,
    InClass(SemClass),
    NotInClass(SemClass),
}

impl V1Match {
    fn matches(&self, v1: &str) -> bool {
        match self {
            Self::Any => true,
            Self::InClass(class) => semantic_class::has(v1, *class),
            Self::NotInClass(class) => !semantic_class::has(v1, *class),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TokenPath {
    One,
    Two,
    Both,
}

impl TokenPath {
    pub fn parse(row: &Row<'static>) -> Result<Self, String> {
        match row.cell(3) {
            "one" => Ok(Self::One),
            "two" => Ok(Self::Two),
            "both" => Ok(Self::Both),
            _ => Err(row.cell_error(3, "must be one of one·two·both")),
        }
    }

    pub fn reaches_one_token(self) -> bool {
        self != Self::Two
    }

    pub fn reaches_two_tokens(self) -> bool {
        self != Self::One
    }
}

#[derive(Clone, Copy)]
enum CompoundOp {
    Prefix(&'static str),
    PotentialPrefix(&'static str),
    Tail(&'static str),
    Attach(&'static str, &'static str),
    AttachEu(&'static str, &'static str),
    Phrase(Join, PredKind, &'static str),
    Benefactive(&'static str),
}

impl CompoundOp {
    fn is_shared(self) -> bool {
        matches!(
            self,
            Self::Prefix(_) | Self::PotentialPrefix(_) | Self::Phrase(Join::Go | Join::Eu, _, _)
        )
    }

    fn apply(self, base: &Stem) -> Stem {
        match self {
            Self::Prefix(text) => base.with_prefix(&format!("{text} ")),
            Self::PotentialPrefix(text) => potential_stem(&base.with_prefix(&format!("{text} "))),
            Self::Tail(template) => {
                if already_ends_in(base, template.trim_start_matches(SLOT)) {
                    return base.clone();
                }
                filled(template, &base.a_form())
            }
            Self::Attach(ending, template) => filled(template, &base.attach(ending)),
            Self::AttachEu(ending, template) => filled(template, &base.attach_eu(ending)),
            Self::Phrase(join, kind, tail) => {
                Stem::layered_regular(base, Layer::phrase(join, tail, kind))
            }
            Self::Benefactive(template) => filled(template, &base.a_form())
                .inherit_source(base)
                .marked_on(base, PredOp::Benefactive),
        }
    }
}

pub fn already_ends_in(base: &Stem, second_verb: &str) -> bool {
    base.text.ends_with(second_verb.trim_start())
}

fn filled(template: &str, form: &str) -> Stem {
    Stem::regular(template.replacen(SLOT, form, 1), PredKind::Action)
}

struct CompoundRule {
    v1: V1Match,
    op: CompoundOp,
}

fn v1_match(row: &Row<'static>) -> Result<V1Match, String> {
    let cell = row.cell(1);
    if cell == ANY_V1 {
        return Ok(V1Match::Any);
    }
    match cell.strip_prefix(NEGATED_V1) {
        Some(name) => Ok(V1Match::NotInClass(class_named(row, name)?)),
        None => Ok(V1Match::InClass(class_named(row, cell)?)),
    }
}

fn class_named(row: &Row<'static>, name: &str) -> Result<SemClass, String> {
    SemClass::from_name(name).ok_or_else(|| row.cell_error(1, "must be a semantic class name"))
}

fn no_arg(row: &Row<'static>) -> Result<(), String> {
    if row.cell(6).is_empty() {
        Ok(())
    } else {
        Err(row.cell_error(6, "arg must be empty for this operation"))
    }
}

fn ending_arg(row: &Row<'static>) -> Result<&'static str, String> {
    let arg = row.cell(6);
    if arg.is_empty() { Err(row.cell_error(6, "ending arg is required")) } else { Ok(arg) }
}

fn slot_text(row: &Row<'static>) -> Result<&'static str, String> {
    let text = row.cell(7);
    if text.matches(SLOT).count() == 1 {
        Ok(text)
    } else {
        Err(row.cell_error(7, "there must be exactly one {} slot"))
    }
}

fn phrase_kind(row: &Row<'static>) -> Result<PredKind, String> {
    match row.cell(6) {
        "descriptive" => Ok(PredKind::Descriptive),
        "action" => Ok(PredKind::Action),
        "existence" => Ok(PredKind::Existence),
        _ => Err(row.cell_error(6, "must be one of descriptive·action·existence")),
    }
}

fn compound_op(row: &Row<'static>) -> Result<CompoundOp, String> {
    let text = row.cell(7);
    match row.cell(5) {
        "prefix" => no_arg(row).map(|()| CompoundOp::Prefix(text)),
        "potential_prefix" => no_arg(row).map(|()| CompoundOp::PotentialPrefix(text)),
        "tail" => no_arg(row).and_then(|()| slot_text(row)).map(CompoundOp::Tail),
        "benefactive" => no_arg(row).and_then(|()| slot_text(row)).map(CompoundOp::Benefactive),
        "attach" => Ok(CompoundOp::Attach(ending_arg(row)?, slot_text(row)?)),
        "attach_eu" => Ok(CompoundOp::AttachEu(ending_arg(row)?, slot_text(row)?)),
        "layer_go" => Ok(CompoundOp::Phrase(Join::Go, phrase_kind(row)?, text)),
        "layer_eu" => Ok(CompoundOp::Phrase(Join::Eu, phrase_kind(row)?, text)),
        _ => Err(row.cell_error(5, "unknown operation")),
    }
}

fn load_table() -> Result<CompoundTable, String> {
    let mut table = CompoundTable::new();
    for row in data_table::load_rows(&COMPOUND_V2_FORM)? {
        let path = TokenPath::parse(&row)?;
        if !path.reaches_one_token() {
            continue;
        }
        if row.cell(2) != ANY_GUARD {
            return Err(row.cell_error(2, "guard of a single token path row must be *"));
        }
        let rule = CompoundRule { v1: v1_match(&row)?, op: compound_op(&row)? };
        if path == TokenPath::Both && !rule.op.is_shared() {
            return Err(row.cell_error(5, "both rows allow only prefix·potential_prefix·layer_go·layer_eu"));
        }
        table.entry(row.cell(0)).or_default().push(rule);
    }
    Ok(table)
}

static COMPOUND_PREFIX: DataTable<CompoundTable> = DataTable::new(load_table);

pub fn check() -> Result<(), String> {
    COMPOUND_PREFIX.check()
}

pub fn compound_prefix_stem(v2: &str, v1: &str, base: &Stem) -> Option<Stem> {
    COMPOUND_PREFIX
        .get()
        .get(v2)?
        .iter()
        .find(|rule| rule.v1.matches(v1))
        .map(|rule| rule.op.apply(base))
}
