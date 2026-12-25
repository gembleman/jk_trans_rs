use std::collections::HashMap;

use super::AuxProbe;
use crate::conjugate::{LexAux, PredKind, PredOp, Stem};
use crate::data_table::{self, DataTable, Row};
use crate::layer::{Join, Layer};
use crate::semantic_class::{self, SemClass};
use crate::table_schema::COMPOUND_V2_FORM;
use crate::token::{ctype, pos, Token};
use crate::transfer::benefactive::{self, benefactive_layer};
use crate::transfer::grammar::predicate_chain::stem::compound_prefix::{already_ends_in, TokenPath};
use crate::transfer::grammar::predicate_chain::stem::{
    honorific_give_stem, itadaku_stem, potential_stem,
};
use crate::transfer::grammar::predicate_chain::tail_prep::is_kudasai_request_form;
use crate::transfer::layers::StemLayers;
use crate::dictionary::Dictionary;

const ANY_BASE: &str = "*";
const NEGATED_BASE: &str = "!";
const LAYER_ORDER: [CompoundLayer; 3] =
    [CompoundLayer::Benefactive, CompoundLayer::Prefix, CompoundLayer::Tail];

type CompoundAuxTable = HashMap<&'static str, Vec<CompoundRule>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CompoundLayer {
    Benefactive,
    Prefix,
    Tail,
}

enum BaseMatch {
    Any,
    Has(SemClass),
    Lacks(SemClass),
}

impl BaseMatch {
    fn matches(&self, base: &Token) -> bool {
        match self {
            Self::Any => true,
            Self::Has(class) => semantic_class::has_exact_lemma(base, *class),
            Self::Lacks(class) => !semantic_class::has_exact_lemma(base, *class),
        }
    }
}

enum Guard {
    Any,
    AuxPotential,
    AuxShimoIchidan,
    SurfaceNotYu,
    GiveVerb,
    GiveVerbRequest,
    GoPrefix,
    KudasaiRequest,
    StemPrefix(&'static str),
}

impl Guard {
    fn holds(&self, p: &AuxProbe, base_stem: &Stem) -> bool {
        match self {
            Self::Any => true,
            Self::AuxPotential => p.aux_potential(),
            Self::AuxShimoIchidan => p.aux.conjugation_type.is(ctype::SHIMO_ICHIDAN),
            Self::SurfaceNotYu => !p.aux.surface.starts_with('ゆ'),
            Self::GiveVerb => {
                semantic_class::has_sym(p.base.lemma.sym(), SemClass::KudasaiGiveVerb)
            }
            Self::GiveVerbRequest => {
                Self::GiveVerb.holds(p, base_stem) && Self::KudasaiRequest.holds(p, base_stem)
            }
            Self::GoPrefix => matches!(p.base_tokens, [.., prefix, _] if prefix.is_go_prefix()),
            Self::KudasaiRequest => is_kudasai_request_form(p.aux, p.function),
            Self::StemPrefix(prefix) => base_stem.text.starts_with(&format!("{prefix} ")),
        }
    }
}

#[derive(Clone, Copy)]
enum Op {
    Keep,
    Prefix(&'static str),
    PotentialPrefix(&'static str),
    Potential,
    Itadaku,
    BenefactiveGive,
    BenefactiveGiveHonorific,
    Phrase(Join, PredKind, &'static str),
    PrefixPhrase(&'static str, &'static str),
}

impl Op {
    fn apply(self, p: &AuxProbe, base: &Stem) -> Stem {
        match self {
            Self::Keep => base.clone(),
            Self::Prefix(text) => base.with_prefix(&format!("{text} ")),
            Self::PotentialPrefix(text) => potential_stem(&base.with_prefix(&format!("{text} "))),
            Self::Potential => potential_stem(base),
            Self::Itadaku => itadaku_stem(p.aux, base),
            Self::BenefactiveGive => {
                let given = benefactive_layer(benefactive::named::GIVE_TE);
                Stem::layered(base, given).inherit_source(base)
            }
            Self::BenefactiveGiveHonorific => honorific_give_stem(base),
            Self::Phrase(Join::A, _, tail) if already_ends_in(base, tail) => base.clone(),
            Self::Phrase(join, kind, tail) => {
                Stem::layered_regular(base, Layer::phrase(join, tail, kind))
            }
            Self::PrefixPhrase(prefix, tail) => Stem::layered_regular(
                &base.with_prefix(&format!("{prefix} ")),
                Layer::phrase(Join::A, tail, PredKind::Action),
            ),
        }
    }
}

impl Op {
    fn wraps_voiced_verb(self) -> bool {
        matches!(self, Self::Prefix(_) | Self::Phrase(Join::Go | Join::Eu | Join::Gi { .. }, ..))
    }
}

struct CompoundRule {
    layer: CompoundLayer,
    base: BaseMatch,
    guard: Guard,
    op: Op,
}

fn optional_cell(row: &Row<'static>, index: usize) -> &'static str {
    row.optional(index).unwrap_or("")
}

fn layer_named(row: &Row<'static>) -> Result<CompoundLayer, String> {
    match row.cell(4) {
        "benefactive" => Ok(CompoundLayer::Benefactive),
        "prefix" => Ok(CompoundLayer::Prefix),
        "tail" => Ok(CompoundLayer::Tail),
        _ => Err(row.cell_error(4, "must be one of benefactive·prefix·tail")),
    }
}

fn class_named(row: &Row<'static>, name: &str) -> Result<SemClass, String> {
    SemClass::from_name(name).ok_or_else(|| row.cell_error(1, "must be a semantic class name"))
}

fn base_named(row: &Row<'static>) -> Result<BaseMatch, String> {
    let cell = row.cell(1);
    if cell == ANY_BASE {
        return Ok(BaseMatch::Any);
    }
    match cell.strip_prefix(NEGATED_BASE) {
        Some(name) => Ok(BaseMatch::Lacks(class_named(row, name)?)),
        None => Ok(BaseMatch::Has(class_named(row, cell)?)),
    }
}

fn no_arg(row: &Row<'static>) -> Result<(), String> {
    if optional_cell(row, 6).is_empty() {
        Ok(())
    } else {
        Err(row.cell_error(6, "arg must be empty for this operation"))
    }
}

fn bare(row: &Row<'static>) -> Result<(), String> {
    no_arg(row)?;
    if optional_cell(row, 7).is_empty() {
        Ok(())
    } else {
        Err(row.cell_error(7, "text must be empty for this operation"))
    }
}

fn text_cell(row: &Row<'static>) -> Result<&'static str, String> {
    let text = optional_cell(row, 7);
    if text.is_empty() { Err(row.cell_error(7, "text is required")) } else { Ok(text) }
}

fn arg_cell(row: &Row<'static>) -> Result<&'static str, String> {
    let arg = optional_cell(row, 6);
    if arg.is_empty() { Err(row.cell_error(6, "arg is required")) } else { Ok(arg) }
}

fn kind_arg(row: &Row<'static>) -> Result<PredKind, String> {
    match optional_cell(row, 6) {
        "descriptive" => Ok(PredKind::Descriptive),
        "action" => Ok(PredKind::Action),
        "existence" => Ok(PredKind::Existence),
        _ => Err(row.cell_error(6, "must be one of descriptive·action·existence")),
    }
}

fn guard_named(row: &Row<'static>) -> Result<Guard, String> {
    match row.cell(2) {
        "*" => Ok(Guard::Any),
        "aux_potential" => Ok(Guard::AuxPotential),
        "aux_shimo_ichidan" => Ok(Guard::AuxShimoIchidan),
        "surface_not_yu" => Ok(Guard::SurfaceNotYu),
        "give_verb" => Ok(Guard::GiveVerb),
        "give_verb_request" => Ok(Guard::GiveVerbRequest),
        "go_prefix" => Ok(Guard::GoPrefix),
        "kudasai_request" => Ok(Guard::KudasaiRequest),
        "stem_prefix" => text_cell(row).map(Guard::StemPrefix),
        _ => Err(row.cell_error(2, "unknown condition")),
    }
}

fn phrase_op(row: &Row<'static>, join: Join) -> Result<Op, String> {
    Ok(Op::Phrase(join, kind_arg(row)?, text_cell(row)?))
}

fn op_named(row: &Row<'static>) -> Result<Op, String> {
    match row.cell(5) {
        "keep" => no_arg(row).map(|()| Op::Keep),
        "potential" => bare(row).map(|()| Op::Potential),
        "itadaku" => bare(row).map(|()| Op::Itadaku),
        "benefactive_give" => bare(row).map(|()| Op::BenefactiveGive),
        "benefactive_give_honorific" => bare(row).map(|()| Op::BenefactiveGiveHonorific),
        "prefix" => no_arg(row).and_then(|()| text_cell(row)).map(Op::Prefix),
        "potential_prefix" => no_arg(row).and_then(|()| text_cell(row)).map(Op::PotentialPrefix),
        "layer_a" => phrase_op(row, Join::A),
        "layer_go" => phrase_op(row, Join::Go),
        "layer_eu" => phrase_op(row, Join::Eu),
        "layer_gi" => phrase_op(row, Join::Gi { past: false }),
        "prefix_layer_a" => arg_cell(row)
            .and_then(|prefix| text_cell(row).map(|tail| Op::PrefixPhrase(prefix, tail))),
        _ => Err(row.cell_error(5, "unknown operation")),
    }
}

fn rule_of(row: &Row<'static>) -> Result<CompoundRule, String> {
    let guard = guard_named(row)?;
    let op = op_named(row)?;
    if matches!(op, Op::Keep)
        && !matches!(guard, Guard::StemPrefix(_))
        && !optional_cell(row, 7).is_empty()
    {
        return Err(row.cell_error(7, "text of a keep row is used only with the stem_prefix condition"));
    }
    Ok(CompoundRule { layer: layer_named(row)?, base: base_named(row)?, guard, op })
}

fn load_table() -> Result<CompoundAuxTable, String> {
    let mut table = CompoundAuxTable::new();
    for row in data_table::load_rows(&COMPOUND_V2_FORM)? {
        if !TokenPath::parse(&row)?.reaches_two_tokens() {
            continue;
        }
        let rule = rule_of(&row)?;
        table.entry(row.cell(0)).or_default().push(rule);
    }
    Ok(table)
}

static COMPOUND_AUX: DataTable<CompoundAuxTable> = DataTable::new(load_table);

pub fn check() -> Result<(), String> {
    COMPOUND_AUX.check()
}

pub(super) fn compound_layer_stem(p: &AuxProbe, base_stem: &Stem) -> Option<Stem> {
    let rules = COMPOUND_AUX.get().get(p.aux_lemma)?;
    LAYER_ORDER.iter().find_map(|layer| {
        rules
            .iter()
            .filter(|rule| rule.layer == *layer)
            .find(|rule| rule.base.matches(p.base) && rule.guard.holds(p, base_stem))
            .map(|rule| rule.op.apply(p, base_stem))
    })
}

fn unguarded_rules(v2: &Token, main: &Token) -> impl Iterator<Item = &'static CompoundRule> {
    let rules = COMPOUND_AUX.get().get(v2.lemma_before_choice()).map_or(&[][..], Vec::as_slice);
    rules.iter().filter(|rule| matches!(rule.guard, Guard::Any) && rule.base.matches(main))
}

pub fn is_v2_after_voice(main: &Token, voice: &Token, v2: &Token) -> bool {
    (voice.is_passive_aux() || voice.is_causative_aux())
        && voice.form.is_stem_continuative()
        && v2.is(pos::VERB_NON_INDEPENDENT)
        && unguarded_rules(v2, main).any(|rule| rule.op.wraps_voiced_verb())
}

pub fn v2_after_voice_stem(
    dictionary: &Dictionary,
    content: &[Token],
    function: &[Token],
    at: usize,
    voiced: &Stem,
) -> Option<Stem> {
    let base = content.last()?;
    let voice = function.get(at.checked_sub(1)?)?;
    let aux = function.get(at)?;
    if !is_v2_after_voice(base, voice, aux) {
        return None;
    }
    let aux_lemma = aux.lemma_before_choice();
    let function = &function[at + 1..];
    let probe = AuxProbe { dictionary, aux, aux_lemma, base_tokens: content, base, function };
    let rules = COMPOUND_AUX.get().get(aux_lemma)?;
    LAYER_ORDER.iter().find_map(|layer| {
        rules
            .iter()
            .filter(|rule| rule.layer == *layer && rule.op.wraps_voiced_verb())
            .find(|rule| rule.base.matches(base) && rule.guard.holds(&probe, voiced))
            .map(|rule| rule.op.apply(&probe, voiced))
    })
}

pub fn v2_prefix_of(content: &[Token]) -> Option<&'static str> {
    let [.., main, v2] = content else {
        return None;
    };
    if !v2.is(pos::VERB_NON_INDEPENDENT) {
        return None;
    }
    unguarded_rules(v2, main).find_map(|rule| match rule.op {
        Op::Prefix(text) => Some(text),
        _ => None,
    })
}

fn potential_row_holds(p: &AuxProbe, base_stem: &Stem) -> bool {
    COMPOUND_AUX.get().get(p.aux_lemma).is_some_and(|rules| {
        rules.iter().any(|rule| {
            matches!(rule.op, Op::Potential)
                && rule.base.matches(p.base)
                && rule.guard.holds(p, base_stem)
        })
    })
}

pub(super) fn mark_lexical_potential(p: &AuxProbe, stem: Stem) -> Stem {
    match stem.outer_op() {
        Some(PredOp::Lexical(LexAux::Potential)) if potential_row_holds(p, &stem) => {
            stem.marked(PredOp::Potential { sahen: false })
        }
        _ => stem,
    }
}
