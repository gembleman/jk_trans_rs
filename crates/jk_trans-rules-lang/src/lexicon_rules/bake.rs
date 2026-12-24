use jk_trans_rules_ir::generate_schema::{CollocCond, EnumKind};
use jk_trans_rules_ir::key_mode::KeyMode;
use jk_trans_rules_ir::lexicon_rules::{
    ClassCostRow, CollocCondSet, CollocationRow, CompoundRow, LexiconRules,
};
use jk_trans_rules_ir::lexicon_table::LexiconTable;
use jk_trans_rules_ir::table_ir::{CellIR, CellShape, ColumnIR, ResultIR, TestIR};
use jk_trans_text::table_schema::{NOUN_CLASS_KEY_PREFIX, NOUN_CLASS_TAGS};

use super::{KeyClaims, columns, each_row, surface};
use crate::diag::Diagnostic;
use crate::table_rules::TableProgram;

const COLLOCATION_COLUMNS: [ColumnIR<'static>; 4] = [
    columns::key("noun", KeyMode::Whole),
    columns::key("particle", KeyMode::Whole),
    columns::key("verb", KeyMode::Whole),
    columns::choose("cond", CellShape::Facts(EnumKind::CollocCond)),
];
const COMPOUND_COLUMNS: [ColumnIR<'static>; 2] =
    [columns::key("head", KeyMode::Whole), columns::key("tail", KeyMode::Whole)];
const CLASS_COST_COLUMNS: [ColumnIR<'static>; 1] = [columns::key("pos_prefix", KeyMode::Whole)];

fn wrong_result(expected: &str) -> String {
    format!("result is {expected}")
}

fn check_noun_keys(nouns: &[&str]) -> Result<(), String> {
    for noun in nouns {
        let Some(tag) = noun.strip_prefix(NOUN_CLASS_KEY_PREFIX) else {
            continue;
        };
        if !NOUN_CLASS_TAGS.contains(&tag) {
            let known = NOUN_CLASS_TAGS.join(" ");
            return Err(format!("class key {noun} is an unknown class (possible: {known})"));
        }
    }
    Ok(())
}

fn collocation_cond(cell: CellIR<'_>) -> Result<CollocCondSet, String> {
    let reject = || "condition column is alternatives (|) of Facts(CollocCond) values".to_string();
    let cond = match cell {
        CellIR::Free => return Ok(CollocCondSet::NONE),
        CellIR::Facts(cond) => cond,
        _ => return Err(reject()),
    };
    let mut set = CollocCondSet::NONE;
    for &term in cond.terms {
        let &[atom] = term else {
            return Err(reject());
        };
        let TestIR::Fact(value) = atom.test else {
            return Err(reject());
        };
        match value.get::<CollocCond>() {
            Some(cond) if !atom.negated => set.insert(cond),
            _ => return Err(reject()),
        }
    }
    Ok(set)
}

pub(super) fn lower_collocations<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    collocations: &mut Vec<CollocationRow<'s>>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [noun_column, particle_column, verb_column, cond_column]) =
        columns::bind(program, table, COLLOCATION_COLUMNS)?;
    let mut claims = KeyClaims::new();
    each_row(&program.id_columns, table, bound.rows, |row| {
        let ResultIR::Collocation(entry) = row.result else {
            return Err(wrong_result("Entry(…)"));
        };
        let nouns = surface(row.cells[noun_column])?;
        check_noun_keys(nouns)?;
        let (particles, verbs) = (surface(row.cells[particle_column])?, surface(row.cells[verb_column])?);
        let cond = collocation_cond(row.cells[cond_column])?;
        for &noun in nouns {
            for &particle in particles {
                for &verb in verbs {
                    claims.claim(row.id, (noun, particle, verb, cond.bits()))?;
                }
            }
        }
        collocations.push(CollocationRow { nouns, particles, verbs, cond, entry });
        Ok(())
    })
}

fn single_surface(cell: CellIR<'_>) -> Result<&str, String> {
    match surface(cell)? {
        [only] => Ok(*only),
        _ => Err("a key cell is one text without alternatives".to_string()),
    }
}

pub(super) fn lower_compounds<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [head_column, tail_column]) = columns::bind(program, table, COMPOUND_COLUMNS)?;
    let mut claims = KeyClaims::new();
    each_row(&program.id_columns, table, bound.rows, |row| {
        let ResultIR::CompoundWord(word) = row.result else {
            return Err(wrong_result("Compound(…)"));
        };
        let (head, tail) = (single_surface(row.cells[head_column])?, single_surface(row.cells[tail_column])?);
        claims.claim(row.id, (head, tail, word.lemma))?;
        rules.compounds.push(CompoundRow { head, tail, word });
        Ok(())
    })
}

pub(super) fn lower_class_costs<'s>(
    program: &TableProgram<'s>,
    table: LexiconTable,
    rules: &mut LexiconRules<'s>,
) -> Result<(), Vec<Diagnostic>> {
    let (bound, [pos_prefix_column]) = columns::bind(program, table, CLASS_COST_COLUMNS)?;
    each_row(&program.id_columns, table, bound.rows, |row| {
        let ResultIR::ClassShift(shift) = row.result else {
            return Err(wrong_result("Range(…) or Listed(…)"));
        };
        let pos_prefix = single_surface(row.cells[pos_prefix_column])?;
        rules.class_costs.push(ClassCostRow { pos_prefix, shift });
        Ok(())
    })
}
