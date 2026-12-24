use std::collections::BTreeSet;

use jk_trans_rules_ir::chain_ir::{self, Body, Bool, Let, Outcome, Rest, StemOp, Stmt};
use jk_trans_rules_ir::rewrite_ir::{
    self, CommonBody, CompareMode, CondIR, EditPlanIR, PredicateIR, ReadExprIR, RuleIR, TextKey, TextValueIR,
};
use jk_trans_rules_ir::table_ir::{self, CellIR, Key, ResultIR, TestIR};

use crate::lexicon_rules::is_korean_form_table;
use crate::rule_reach;
use jk_trans_text::{nfkc, symbol_table};

const PLACEHOLDER_OPEN: char = '{';
const PLACEHOLDER_CLOSE: char = '}';

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum LiteralRole {
    Produce,
    Match,
    MatchPrefix,
    MatchSuffix,
    Template,
}

impl LiteralRole {
    pub fn name(self) -> &'static str {
        match self {
            Self::Produce => "produce",
            Self::Match => "match",
            Self::MatchPrefix => "match_prefix",
            Self::MatchSuffix => "match_suffix",
            Self::Template => "template",
        }
    }

    fn of_comparison(mode: CompareMode) -> Self {
        match mode {
            CompareMode::Equal | CompareMode::Exact => Self::Match,
            CompareMode::Prefix => Self::MatchPrefix,
            CompareMode::Suffix => Self::MatchSuffix,
        }
    }
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct LiteralSite {
    pub file: String,
    pub line: usize,
    pub role: LiteralRole,
    pub text: String,
}

#[derive(Default)]
struct SiteLog {
    file: String,
    line: usize,
    found: BTreeSet<LiteralSite>,
}

pub struct DeclSite<'a> {
    pub file: &'a str,
    pub line: usize,
    pub body: CommonBody,
}

const UNNORMALIZED_REASON: &str =
    "token text (surface, lemma) does not match normalized input (not NFKC normal form, or an old character form)";

pub fn is_normalized_text(key: TextKey) -> bool {
    matches!(key, TextKey::Surface | TextKey::Lemma | TextKey::LemmaBase)
}

pub fn unnormalized_detail(text: &str) -> Option<String> {
    let normalized = nfkc::normalize_key(text);
    (normalized != text).then(|| format!("{text:?} → {normalized:?}"))
}

pub fn unnormalized_headword_detail(text: &str) -> Option<String> {
    unnormalized_detail(symbol_table::sense_tag_base(text).unwrap_or(text))
}

pub fn literal_detail(key: TextKey, text: &str) -> Option<String> {
    match key {
        TextKey::Lemma | TextKey::LemmaBase => unnormalized_headword_detail(text),
        _ => unnormalized_detail(text),
    }
}

fn literal_fragments(template: &str) -> impl Iterator<Item = &str> {
    let mut parts = template.split(PLACEHOLDER_OPEN);
    let head = parts.next();
    let after_placeholders = parts.map(|part| part.split_once(PLACEHOLDER_CLOSE).map_or("", |(_, rest)| rest));
    head.into_iter().chain(after_placeholders).filter(|fragment| !fragment.is_empty())
}

pub fn unnormalized_set_detail(set: &str) -> Option<String> {
    set.chars().find_map(|character| unnormalized_detail(character.encode_utf8(&mut [0; 4])))
}

pub fn unnormalized_error(detail: &str) -> String {
    format!("{UNNORMALIZED_REASON}: {detail}")
}

#[derive(Default)]
struct Collector {
    symbols: BTreeSet<String>,
    sites: Option<SiteLog>,
}

impl Collector {
    fn recording() -> Self {
        Self { sites: Some(SiteLog::default()), ..Self::default() }
    }

    fn into_sites(self) -> BTreeSet<LiteralSite> {
        self.sites.map(|log| log.found).unwrap_or_default()
    }

    fn enter(&mut self, file: &str, line: usize) {
        if let Some(log) = &mut self.sites {
            if log.file != file {
                log.file = file.to_owned();
            }
            log.line = line;
        }
    }

    fn site(&mut self, role: LiteralRole, text: &str) {
        if let Some(log) = &mut self.sites {
            let (file, line) = (log.file.clone(), log.line);
            log.found.insert(LiteralSite { file, line, role, text: text.to_owned() });
        }
    }

    fn symbol(&mut self, text: &str) {
        self.symbols.insert(text.to_owned());
    }

    fn surface_characters(&mut self, set: &str) {
        for character in set.chars() {
            self.symbol(character.encode_utf8(&mut [0; 4]));
        }
    }

    fn text_test(&mut self, key: TextKey, text: &str, mode: CompareMode) {
        match key {
            TextKey::Surface | TextKey::LemmaBase => self.symbol(text),
            TextKey::Lemma => {
                self.symbol(text);
                self.site(LiteralRole::of_comparison(mode), text);
            }
            _ => {}
        }
    }

    fn rewrite_conds(&mut self, ir: &rewrite_ir::RewriteIR<'_>, conds: &[CondIR]) {
        for cond in conds {
            match cond.pred {
                PredicateIR::Compare { key, values } => {
                    for value in ir.slice(values) {
                        self.text_test(key, ir.text(value.text), value.mode);
                    }
                }
                PredicateIR::Contains { key: TextKey::Surface, needles } => {
                    ir.slice(needles).iter().for_each(|needle| self.symbol(ir.text(*needle)));
                }
                PredicateIR::Class { key: TextKey::Surface, set, .. } => self.surface_characters(ir.text(set)),
                _ => {}
            }
        }
    }

    fn rewrite_edit(&mut self, ir: &rewrite_ir::RewriteIR<'_>, edit: &EditPlanIR) {
        if let TextValueIR::Literal(text) = edit.surface {
            self.symbol(ir.text(text));
        }
        match edit.lemma {
            TextValueIR::Literal(text) => {
                let text = ir.text(text);
                self.symbol(text);
                self.site(LiteralRole::Produce, text);
            }
            TextValueIR::Template(parts) => {
                for part in ir.slice(parts) {
                    if let ReadExprIR::Literal(text) = part {
                        self.site(LiteralRole::Template, ir.text(*text));
                    }
                }
            }
            TextValueIR::Keep => {}
        }
    }

    fn rewrite(&mut self, ir: &rewrite_ir::RewriteIR<'_>) {
        self.rewrite_conds(ir, ir.conds);
        for edit in ir.edits {
            self.rewrite_edit(ir, edit);
        }
    }

    fn reached(&mut self, ir: &rewrite_ir::RewriteIR<'_>, reached: rule_reach::Reached<'_>) {
        for conds in reached.conds {
            self.rewrite_conds(ir, conds);
        }
        for edit in reached.edits {
            self.rewrite_edit(ir, edit);
        }
    }

    fn rule(&mut self, ir: &rewrite_ir::RewriteIR<'_>, rule: &RuleIR, file: &str) {
        let origin = ir.origins[rule.origin.0 as usize];
        self.enter(file, origin.line as usize);
        self.reached(ir, rule_reach::of_rule(ir, rule));
    }

    fn table_cond(&mut self, cond: &table_ir::CondIR<'_>) {
        for atom in cond.terms.iter().flat_map(|term| term.iter()) {
            match atom.test {
                TestIR::Field { key: Key::Text(key), patterns } => {
                    for pattern in patterns {
                        self.text_test(key, pattern.text, pattern.mode);
                    }
                }
                TestIR::Contains { key: TextKey::Surface, texts } => texts.iter().for_each(|text| self.symbol(text)),
                TestIR::Class { key: TextKey::Surface, set, .. } => self.surface_characters(set),
                _ => {}
            }
        }
    }

    fn table_result(&mut self, result: ResultIR<'_>) {
        let ResultIR::CompoundWord(word) = result else {
            return;
        };
        if word.lemma.contains(PLACEHOLDER_OPEN) {
            literal_fragments(word.lemma).for_each(|fragment| self.site(LiteralRole::Template, fragment));
        } else {
            self.site(LiteralRole::Produce, word.lemma);
        }
    }

    fn tables(&mut self, tables: &[table_ir::TableIR<'_>]) {
        for row in japanese_rows(tables) {
            self.enter(row.origin.file, row.origin.line as usize);
            for cell in row.cells {
                match cell {
                    CellIR::Surface(texts) => texts.iter().for_each(|text| self.symbol(text)),
                    CellIR::Sequence(positions) => {
                        positions.iter().for_each(|position| self.table_cond(&position.cond));
                    }
                    CellIR::Window(steps) => steps.iter().for_each(|step| self.table_cond(&step.cond)),
                    CellIR::Token(cond) | CellIR::Chain(_, cond) | CellIR::Facts(cond) => self.table_cond(cond),
                    CellIR::Free | CellIR::Frames(_) | CellIR::Enum(_) => {}
                }
            }
            self.table_result(row.result);
        }
    }

    fn chain_bool(&mut self, test: &Bool<'_>) {
        match test {
            Bool::Or(tests) | Bool::And(tests) => tests.iter().for_each(|test| self.chain_bool(test)),
            Bool::Not(test) => self.chain_bool(test),
            Bool::Token(token) => self.table_cond(&token.cond),
            _ => {}
        }
    }

    fn chain_stem(&mut self, stem: &StemOp<'_>) {
        if let StemOp::Select { when, then, otherwise } = stem {
            self.chain_bool(when);
            self.chain_stem(then);
            self.chain_stem(otherwise);
        }
    }

    fn chain_lets(&mut self, lets: &[Let<'_>]) {
        for statement in lets {
            match statement {
                Let::Stem(stem) => self.chain_stem(stem),
                Let::Bool(test) => self.chain_bool(test),
                Let::CompoundTail | Let::Hook(_) => {}
            }
        }
    }

    fn chain_outcome(&mut self, outcome: &Outcome<'_>) {
        if let Outcome::If(branch) = outcome {
            self.chain_bool(&branch.cond);
            for region in [&branch.then, &branch.otherwise] {
                self.chain_lets(region.lets);
                self.chain_outcome(&region.result);
            }
        }
    }

    fn chain_arm(&mut self, arm: &chain_ir::Arm<'_>) {
        arm.guards.iter().for_each(|test| self.chain_bool(test));
        self.chain_lets(arm.lets);
        self.chain_outcome(&arm.result);
    }

    fn chain_body(&mut self, body: Body<'_>) {
        for statement in body.pre {
            match statement {
                Stmt::When(test) => self.chain_bool(test),
                Stmt::Let(statement) => self.chain_lets(std::slice::from_ref(statement)),
                Stmt::Bind(_) => {}
            }
        }
        match body.rest {
            Rest::Direct(outcome) => self.chain_outcome(&outcome),
            Rest::Cases(arms) => {
                for arm in arms {
                    self.chain_arm(arm);
                }
            }
            Rest::Stages(stages) => {
                for stage in stages {
                    for statement in stage.steps {
                        match statement {
                            Stmt::When(test) => self.chain_bool(test),
                            Stmt::Let(statement) => self.chain_lets(std::slice::from_ref(statement)),
                            Stmt::Bind(_) => {}
                        }
                    }
                    self.chain_outcome(&stage.result);
                }
            }
        }
    }

    fn chain(&mut self, groups: &[chain_ir::ChainGroup<'_>]) {
        for group in groups {
            self.chain_body(group.body);
        }
    }
}

fn japanese_rows<'t, 'a>(tables: &'t [table_ir::TableIR<'a>]) -> impl Iterator<Item = &'a table_ir::RowIR<'a>> + 't {
    tables.iter().filter(|table| !is_korean_form_table(table.id)).flat_map(|table| table.rows)
}

pub fn unnormalized_surface_cells(tables: &[table_ir::TableIR<'_>]) -> Vec<String> {
    let mut errors = Vec::new();
    for row in japanese_rows(tables) {
        let surfaces = row.cells.iter().filter_map(|cell| match cell {
            CellIR::Surface(texts) => Some(*texts),
            _ => None,
        });
        let details = surfaces.flatten().filter_map(|text| unnormalized_detail(text));
        errors.extend(details.map(|detail| {
            format!("{}:{}: {}", row.origin.file, row.origin.line, unnormalized_error(&detail))
        }));
    }
    errors
}

pub fn rewrite_symbols(ir: &rewrite_ir::RewriteIR<'_>) -> BTreeSet<String> {
    let mut collector = Collector::default();
    collector.rewrite(ir);
    collector.symbols
}

pub fn table_symbols(tables: &[table_ir::TableIR<'_>]) -> BTreeSet<String> {
    let mut collector = Collector::default();
    collector.tables(tables);
    collector.symbols
}

pub fn chain_symbols(groups: &[chain_ir::ChainGroup<'_>]) -> BTreeSet<String> {
    let mut collector = Collector::default();
    collector.chain(groups);
    collector.symbols
}

pub fn rewrite_literal_sites(
    ir: &rewrite_ir::RewriteIR<'_>,
    rule_files: &[&str],
) -> BTreeSet<LiteralSite> {
    let mut collector = Collector::recording();
    for (rule, file) in ir.rules.iter().zip(rule_files) {
        collector.rule(ir, rule, file);
    }
    collector.into_sites()
}

pub fn common_literal_sites(
    ir: &rewrite_ir::RewriteIR<'_>,
    decls: &[DeclSite<'_>],
) -> BTreeSet<LiteralSite> {
    let mut collector = Collector::recording();
    for decl in decls {
        collector.enter(decl.file, decl.line);
        collector.reached(ir, rule_reach::of_common_body(ir, decl.body));
    }
    collector.into_sites()
}

pub fn table_literal_sites(tables: &[table_ir::TableIR<'_>]) -> BTreeSet<LiteralSite> {
    let mut collector = Collector::recording();
    collector.tables(tables);
    collector.into_sites()
}

pub fn chain_literal_sites(
    file: &str,
    groups: &[chain_ir::ChainGroup<'_>],
    line_of: &dyn Fn(&str) -> usize,
) -> BTreeSet<LiteralSite> {
    let mut collector = Collector::recording();
    for group in groups {
        collector.enter(file, line_of(group.id));
        collector.chain_body(group.body);
    }
    collector.into_sites()
}
