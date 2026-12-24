use std::collections::BTreeSet;

use super::rules_loaded::{common_view, stage_view};
use crate::rewrite_ir::{PredicateIR, ReadExprIR, RewriteIR, StageKind, TextKey, TextValueIR};

const COMPOSITE_SEPARATOR: char = '_';
const TEMPLATE_MARK: char = '$';
const STAGES: [StageKind; 4] = [StageKind::Lexical, StageKind::Analysis, StageKind::Grammar, StageKind::Branch];

fn is_composite_lemma(lemma: &str) -> bool {
    !lemma.starts_with(COMPOSITE_SEPARATOR)
        && lemma.contains(COMPOSITE_SEPARATOR)
        && !lemma.contains(TEMPLATE_MARK)
}

fn collect_into(ir: &RewriteIR<'static>, lemmas: &mut BTreeSet<&'static str>) {
    for edit in ir.edits {
        if let TextValueIR::Literal(text) = edit.lemma {
            let lemma = ir.text(text);
            if is_composite_lemma(lemma) {
                lemmas.insert(lemma);
            }
        }
    }
}

fn collect_tested_into(ir: &RewriteIR<'static>, lemmas: &mut BTreeSet<&'static str>) {
    for cond in ir.conds {
        if let PredicateIR::Compare { key: TextKey::Lemma | TextKey::LemmaBase, values } = cond.pred {
            lemmas.extend(ir.slice(values).iter().map(|value| ir.text(value.text)));
        }
    }
}

pub(crate) fn rule_tested_lemmas() -> BTreeSet<&'static str> {
    let mut lemmas = BTreeSet::new();
    for stage in STAGES {
        collect_tested_into(stage_view(stage), &mut lemmas);
    }
    collect_tested_into(&common_view().ir, &mut lemmas);
    lemmas
}

fn template_suffix(ir: &RewriteIR<'static>, parts: &[ReadExprIR]) -> Option<&'static str> {
    let ReadExprIR::Literal(text) = parts.last()? else {
        return None;
    };
    let literal = ir.text(*text);
    literal.contains(COMPOSITE_SEPARATOR).then_some(literal)
}

fn collect_suffixes_into(ir: &RewriteIR<'static>, suffixes: &mut BTreeSet<&'static str>) {
    for edit in ir.edits {
        if let TextValueIR::Template(parts) = edit.lemma {
            suffixes.extend(template_suffix(ir, ir.slice(parts)));
        }
    }
}

pub(crate) fn produced_composite_suffixes() -> BTreeSet<&'static str> {
    let mut suffixes = BTreeSet::new();
    for stage in STAGES {
        collect_suffixes_into(stage_view(stage), &mut suffixes);
    }
    collect_suffixes_into(&common_view().ir, &mut suffixes);
    suffixes
}

pub(crate) fn produced_composite_lemmas() -> BTreeSet<&'static str> {
    let mut lemmas = BTreeSet::new();
    for stage in STAGES {
        collect_into(stage_view(stage), &mut lemmas);
    }
    collect_into(&common_view().ir, &mut lemmas);
    lemmas
}
