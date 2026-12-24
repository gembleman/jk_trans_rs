use super::*;
use jk_trans_rules_ir::value_text::UNCLOSED_QUOTE_MESSAGE;
use crate::cond_ast::{CellExpr, CellItem, CellLayer, GroupCheck, ItemKind, TokenCheck};
use crate::cond_grammar;

pub(super) use format::LeadPick;

#[derive(Clone, PartialEq, Eq)]
enum AltPick {
    Pattern(String),
    None_,
}

#[derive(Clone, PartialEq)]
struct PatAlt {
    span: Range<usize>,
    pick: AltPick,
}

enum Layer {
    Plain { pattern_ref: Option<String> },
    PatternAlts(Vec<PatAlt>),
}

pub(super) struct CellRead {
    layer: Result<Layer, Spanned>,
    pub(super) test: cp::Parsed<cp::Test>,
    alt_mode: bool,
    lead_sigil: bool,
}

pub(super) struct BlockCells {
    slots: Vec<CellRead>,
    items: Vec<Vec<CellRead>>,
}

#[derive(Clone)]
enum Pick {
    Alt(PatAlt),
    Lead(LeadPick),
}

pub(super) struct Override {
    site: format::AltSite,
    pick: Pick,
}

struct AltGroup {
    site: format::AltSite,
    choices: Vec<Pick>,
}

impl PatAlt {
    fn shifted(self, by: usize) -> Self {
        PatAlt { span: self.span.start + by..self.span.end + by, pick: self.pick }
    }

    fn is_named(&self, name: &str) -> bool {
        matches!(&self.pick, AltPick::Pattern(own) if own == name)
    }

    fn is_none(&self) -> bool {
        self.pick == AltPick::None_
    }

    fn source<'t>(&self, own: CellSpan<'t>) -> CellSpan<'t> {
        CellSpan { cell: own.cell, start: own.start + self.span.start, end: own.start + self.span.end }
    }
}

impl Layer {
    fn shifted(self, by: usize) -> Self {
        match self {
            Layer::Plain { pattern_ref } => Layer::Plain { pattern_ref },
            Layer::PatternAlts(alts) => Layer::PatternAlts(alts.into_iter().map(|alt| alt.shifted(by)).collect()),
        }
    }
}

impl CellRead {
    fn pattern_ref(&self) -> Option<&str> {
        match &self.layer {
            Ok(Layer::Plain { pattern_ref }) => pattern_ref.as_deref(),
            _ => None,
        }
    }
}

impl BlockCells {
    fn has_alt_mode(&self) -> bool {
        self.slots.iter().chain(self.items.iter().flatten()).any(|read| read.alt_mode)
    }

    pub(super) fn slot(&self, k: usize) -> &CellRead {
        &self.slots[k]
    }

    pub(super) fn item(&self, ordinal: usize, position: usize) -> &CellRead {
        &self.items[ordinal][position]
    }
}

impl Pick {
    fn is_empty(&self) -> bool {
        matches!(self, Pick::Alt(PatAlt { pick: AltPick::None_, .. }) | Pick::Lead(LeadPick::Without))
    }

    fn row_id_part(&self) -> Option<&str> {
        match self {
            Pick::Lead(lead) => Some(<&str>::from(*lead)),
            Pick::Alt(PatAlt { pick: AltPick::Pattern(name), .. }) => Some(name.as_str()),
            Pick::Alt(_) => None,
        }
    }

    fn label(&self) -> String {
        match self {
            Pick::Lead(lead) => <&str>::from(*lead).to_string(),
            Pick::Alt(PatAlt { pick: AltPick::Pattern(name), .. }) => format!("%{name}"),
            Pick::Alt(_) => format::EMPTY_ALTERNATIVE.to_string(),
        }
    }
}

impl Override {
    pub(super) fn is_empty(&self) -> bool {
        self.pick.is_empty()
    }

    pub(super) fn lead(&self) -> Option<LeadPick> {
        match self.pick {
            Pick::Lead(lead) => Some(lead),
            Pick::Alt(_) => None,
        }
    }

    fn source<'t>(&self, own: CellSpan<'t>) -> CellSpan<'t> {
        match &self.pick {
            Pick::Alt(alt) => alt.source(own),
            Pick::Lead(_) => own,
        }
    }
}

fn cell_items(expr: &CellExpr) -> impl Iterator<Item = &CellItem> {
    expr.arms.iter().flat_map(|arm| arm.items.iter())
}

fn head_error(item: &CellItem, message: &str) -> Spanned {
    Spanned::new(item.head.start as usize, (item.head.end - item.head.start) as usize, message)
}

fn group_has_bar(check: &TokenCheck) -> bool {
    match check {
        TokenCheck::Group(group) => {
            group.alts.len() > 1 || group.alts.iter().flat_map(|alt| &alt.tests).any(group_has_bar)
        }
        _ => false,
    }
}

fn group_names_pattern(group: &GroupCheck, names_pattern: &dyn Fn(&str) -> bool) -> bool {
    let last_alt = group.alts.len().saturating_sub(1);
    group.alts.iter().enumerate().any(|(alt_index, alt)| {
        let last_test = alt.tests.len().saturating_sub(1);
        alt.tests.iter().enumerate().any(|(test_index, test)| match test {
            TokenCheck::Macro(found) if !found.negated => {
                let left_alone = test_index > 0 || alt_index > 0 || group.open_gap;
                let right_alone = test_index < last_test || alt_index < last_alt || group.close_gap;
                left_alone && right_alone && names_pattern(&found.name)
            }
            TokenCheck::Group(inner) => group_names_pattern(inner, names_pattern),
            _ => false,
        })
    })
}

fn item_names_pattern(item: &CellItem, names_pattern: &dyn Fn(&str) -> bool) -> bool {
    match &item.kind {
        ItemKind::Check(TokenCheck::Group(group)) => group_names_pattern(group, names_pattern),
        _ => item.reference.as_deref().is_some_and(names_pattern),
    }
}

fn lone_pattern_ref(expr: &CellExpr, names_pattern: &dyn Fn(&str) -> bool) -> Option<String> {
    let [arm] = expr.arms.as_slice() else { return None };
    let [item] = arm.items.as_slice() else { return None };
    let named = matches!(item.kind, ItemKind::Check(TokenCheck::Macro(_)));
    item.reference.clone().filter(|name| named && names_pattern(name))
}

fn plain_layer(expr: &CellExpr, names_pattern: &dyn Fn(&str) -> bool) -> Result<Layer, Spanned> {
    match cell_items(expr).find(|item| matches!(item.kind, ItemKind::None_)) {
        Some(item) => Err(head_error(item, format::LONE_NONE_MESSAGE)),
        None => Ok(Layer::Plain { pattern_ref: lone_pattern_ref(expr, names_pattern) }),
    }
}

fn unread_reference_error(item: &CellItem) -> Option<Spanned> {
    let ItemKind::Unread(unread) = &item.kind else { return None };
    item.reference.as_ref()?;
    let fault = &unread.fault;
    Some(Spanned::new(fault.span.start as usize, (fault.span.end - fault.span.start) as usize, fault.message.clone()))
}

fn bar_error(bar: Option<SourceSpan>, message: &str) -> Spanned {
    let bar = bar.unwrap_or_default();
    Spanned::new(bar.start as usize, (bar.end - bar.start) as usize, message)
}

fn alternatives_layer(expr: &CellExpr, names_pattern: &dyn Fn(&str) -> bool) -> Result<Layer, Spanned> {
    census::form("pattern_alternatives");
    let mut alts: Vec<PatAlt> = Vec::new();
    for (index, arm) in expr.arms.iter().enumerate() {
        let Some((first, others)) = arm.items.split_first() else {
            return Err(match expr.arms.get(index + 1) {
                Some(next) => bar_error(next.bar, format::MIXED_ALTERNATIVE_MESSAGE),
                None => bar_error(arm.bar, format::DANGLING_BAR_MESSAGE),
            });
        };
        let span = first.head.start as usize..first.head.end as usize;
        match first.reference.as_deref().filter(|name| names_pattern(name)) {
            _ if matches!(first.kind, ItemKind::None_) => {
                census::form("alternative_none");
                if alts.iter().any(PatAlt::is_none) {
                    return Err(head_error(first, format::DUPLICATE_NONE_MESSAGE));
                }
                alts.push(PatAlt { span, pick: AltPick::None_ });
            }
            Some(name) if matches!(first.kind, ItemKind::Check(TokenCheck::Macro(_))) => {
                if alts.iter().any(|alt| alt.is_named(name)) {
                    return Err(head_error(first, format::DUPLICATE_ALTERNATIVE_MESSAGE));
                }
                alts.push(PatAlt { span, pick: AltPick::Pattern(name.to_string()) });
            }
            _ => return Err(unread_reference_error(first).unwrap_or_else(|| head_error(first, format::MIXED_ALTERNATIVE_MESSAGE))),
        }
        if let Some(extra) = others.first() {
            return Err(head_error(extra, format::ALTERNATIVE_SHAPE_MESSAGE));
        }
    }
    Ok(Layer::PatternAlts(alts))
}

fn has_lone_bar(expr: &CellExpr) -> bool {
    expr.arms.len() > 1
        || cell_items(expr).any(|item| matches!(&item.kind, ItemKind::Check(check) if group_has_bar(check)))
}

fn open_quote_error(expr: &CellExpr) -> Option<Spanned> {
    let quote = cell_items(expr).find_map(|item| match &item.kind {
        ItemKind::Unread(unread) => unread.open_quote,
        _ => None,
    })?;
    Some(Spanned::new(quote.start as usize, 1, UNCLOSED_QUOTE_MESSAGE))
}

fn classify_layer(expr: &CellExpr, alt_mode: bool, names_pattern: &dyn Fn(&str) -> bool) -> Result<Layer, Spanned> {
    if let Some(error) = open_quote_error(expr) {
        return Err(error);
    }
    if alt_mode { alternatives_layer(expr, names_pattern) } else { plain_layer(expr, names_pattern) }
}

fn classify(expr: CellExpr, text: &str, names_pattern: &dyn Fn(&str) -> bool) -> CellRead {
    let lead = cp::test_lead(text);
    let alt_mode = has_lone_bar(&expr) && cell_items(&expr).any(|item| item_names_pattern(item, names_pattern));
    let layer = classify_layer(&expr, alt_mode, names_pattern)
        .map(|layer| layer.shifted(lead))
        .map_err(|error| error.shifted(lead));
    let lead_sigil = expr.lead_sigil;
    CellRead { layer, test: cp::Test::from_expr(expr.into_test(), text), alt_mode, lead_sigil }
}

fn classify_plain(expr: CellExpr, text: &str, names_pattern: &dyn Fn(&str) -> bool) -> CellRead {
    let layer = Ok(Layer::Plain { pattern_ref: lone_pattern_ref(&expr, names_pattern) });
    let lead_sigil = expr.lead_sigil;
    CellRead { layer, test: cp::Test::from_expr(expr.into_test(), text), alt_mode: false, lead_sigil }
}

fn is_lead_optional(quant: rs::Quant, read: &CellRead) -> bool {
    quant == rs::Quant::Opt && !read.lead_sigil
}

pub(super) fn override_at(overrides: &[Override], site: format::AltSite) -> Option<&Override> {
    overrides.iter().find(|item| item.site == site)
}

pub(super) fn picked_source<'t>(picked: Option<&Override>, own: CellSpan<'t>) -> CellSpan<'t> {
    picked.map_or(own, |item| item.source(own))
}

pub(super) fn pattern_name<'r>(
    picked: Option<&'r Override>,
    read: &'r CellRead,
    quant: rs::Quant,
) -> Option<&'r str> {
    match picked.map(|item| &item.pick) {
        Some(Pick::Alt(PatAlt { pick: AltPick::Pattern(name), .. })) => Some(name),
        _ if quant == rs::Quant::One => read.pattern_ref(),
        _ => None,
    }
}

pub(super) fn empty_lines(overrides: &[Override]) -> usize {
    overrides.iter().filter(|item| item.is_empty() && matches!(item.site, format::AltSite::Slot(_))).count()
}

pub(super) fn ctx_blocks_of(node: &RewriteRuleInput) -> Vec<&RewriteCtxInput> {
    node.lines.iter().filter_map(|line| if let RewriteLineInput::Ctx(block) = line { Some(block) } else { None }).collect()
}

fn slot_lines_of(node: &RewriteRuleInput) -> Vec<&RewriteSlotInput> {
    node.lines.iter().filter_map(|line| if let RewriteLineInput::Slot(slot) = line { Some(slot) } else { None }).collect()
}

fn picks_for(groups: &[AltGroup], n: usize) -> Vec<usize> {
    let mut picks = vec![0; groups.len()];
    let mut rest = n;
    for (pick, group) in picks.iter_mut().zip(groups).rev() {
        *pick = rest % group.choices.len();
        rest /= group.choices.len();
    }
    picks
}

impl<'t, 's> Resolver<'_, 't, 's> {
    fn block_cells(&self, slot_lines: &[&'t RewriteSlotInput], ctx_blocks: &[&'t RewriteCtxInput]) -> BlockCells {
        let _reading = census::continuing("cell_layer");
        let items_of = |block: &&'t RewriteCtxInput| -> Vec<CellRead> {
            let read = |cond: CellSpan<'t>| {
                if block.kind.is_reject() { self.read_plain(self.text(cond), REWRITE) } else { self.read_cell(cond) }
            };
            block.items.iter().map(|item| read(item.cond.span())).collect()
        };
        BlockCells {
            slots: slot_lines.iter().map(|line| self.read_cell(line.cond.span())).collect(),
            items: ctx_blocks.iter().map(items_of).collect(),
        }
    }

    fn alt_groups(&self, cells: &BlockCells, slot_lines: &[&'t RewriteSlotInput], ctx_blocks: &[&'t RewriteCtxInput]) -> Located<Vec<AltGroup>> {
        let _reading = census::continuing("cell_layer");
        let mut groups: Vec<AltGroup> = Vec::new();
        let mut leading = true;
        for (k, (line, read)) in slot_lines.iter().zip(&cells.slots).enumerate() {
            let site = format::AltSite::Slot(k);
            if let Layer::PatternAlts(alts) = self.layer_of(line.cond.span(), read)? {
                self.plain_alternative(line.cond.span(), line.quant)?;
                leading = false;
                groups.push(AltGroup { site, choices: alts.iter().cloned().map(Pick::Alt).collect() });
            } else if leading && is_lead_optional(line.quant, read) {
                census::form("lead_optional");
                groups.push(AltGroup { site, choices: LeadPick::ALL.into_iter().map(Pick::Lead).collect() });
            } else {
                leading = false;
            }
        }
        let item_blocks = ctx_blocks.iter().zip(&cells.items).enumerate();
        for (b, (block, reads)) in item_blocks.filter(|(_, (block, _))| !block.kind.is_reject()) {
            for (i, (item, read)) in block.items.iter().zip(reads).enumerate() {
                let Layer::PatternAlts(alts) = self.layer_of(item.cond.span(), read)? else { continue };
                self.plain_alternative(item.cond.span(), item.quant)?;
                if let Some(name) = &item.name {
                    return Err(self.at(name.span(), format::NAMED_ALTERNATIVE_MESSAGE));
                }
                let choices = alts.iter().cloned().map(Pick::Alt).collect();
                groups.push(AltGroup { site: format::AltSite::Item(b, i), choices });
            }
        }
        Ok(groups)
    }

    fn names_pattern(&self, name: &str) -> bool {
        self.lists.pattern_slots(name).is_some()
    }

    fn read_cell(&self, cond: CellSpan<'t>) -> CellRead {
        let text = self.text(cond);
        classify(cond_grammar::slot_cell(text.trim(), REWRITE), text, &|name: &str| self.names_pattern(name))
    }

    pub(super) fn read_plain(&self, text: &str, profile: Profile) -> CellRead {
        let expr = cond_grammar::cell_expr(text.trim(), profile, CellLayer::Off);
        classify_plain(expr, text, &|name: &str| self.names_pattern(name))
    }

    fn layer_of<'c>(&self, cond: CellSpan<'t>, read: &'c CellRead) -> Located<&'c Layer> {
        read.layer.as_ref().map_err(|error| self.inside(cond, error.clone()))
    }

    fn plain_alternative(&self, cond: CellSpan<'t>, quant: rs::Quant) -> Located<()> {
        match quant {
            rs::Quant::One => Ok(()),
            _ => Err(self.inside(cond, Spanned::new(0, cond.len(), format::QUANTIFIED_ALTERNATIVE_MESSAGE))),
        }
    }

    fn expansion_total(&self, groups: &[AltGroup]) -> Located<usize> {
        let mut total = Some(1usize);
        if groups.iter().any(|group| group.choices.is_empty()) {
            return Ok(0);
        }
        for group in groups {
            total = total.and_then(|so_far| so_far.checked_mul(group.choices.len()));
        }
        let rows = self.builder.ir.rules.len();
        match total {
            Some(total) if rows.saturating_add(total) <= usize::from(u16::MAX) => Ok(total),
            _ => {
                let shown = total.map_or(usize::MAX, |total| rows.saturating_add(total));
                Err(SyntaxError::file_wide(self.file, format!("number of rows exceeds u16: {shown}")))
            }
        }
    }

    pub(super) fn block_rows(&mut self, node: &'t RewriteRuleInput) -> Located<Vec<ir::RuleIR>> {
        self.block_prov.clear();
        act_census::new_block();
        let id = node.id.text.clone();
        self.fail_id = Some(id.clone());
        let slot_lines = slot_lines_of(node);
        let ctx_blocks = ctx_blocks_of(node);
        let cells = self.block_cells(&slot_lines, &ctx_blocks);
        let groups = match self.alt_groups(&cells, &slot_lines, &ctx_blocks) {
            Ok(groups) => groups,
            Err(error) => {
                if cells.has_alt_mode() {
                    self.fail_id = None;
                }
                return Err(error);
            }
        };
        if groups.is_empty() {
            return Ok(vec![self.row(node, &id, &id, &slot_lines, &cells, &[])?]);
        }
        self.fail_id = None;
        let total = self.expansion_total(&groups)?;
        let picks_of = |n: usize| picks_for(&groups, n);
        let mut rows = Vec::with_capacity(total);
        let mut best: Option<SyntaxError> = None;
        for n in 0..total {
            let picks = picks_of(n);
            let mut labels: Vec<String> = Vec::new();
            let mut overrides: Vec<Override> = Vec::new();
            let mut variant = id.clone();
            for (&pick, group) in picks.iter().zip(&groups) {
                let chosen = group.choices[pick].clone();
                if let Some(part) = chosen.row_id_part() {
                    variant = format!("{variant}/{part}");
                }
                labels.push(chosen.label());
                overrides.push(Override { site: group.site, pick: chosen });
            }
            let which = format!(" (alternative {})", labels.join(" "));
            match self.row(node, &variant, &id, &slot_lines, &cells, &overrides) {
                Ok(row) => rows.push(row),
                Err(error) => {
                    let (error, lowest) = settle_alternative(error, &which);
                    keep_earlier_phase(&mut best, error);
                    if lowest {
                        break;
                    }
                }
            }
        }
        match best {
            Some(error) => Err(error),
            None => Ok(rows),
        }
    }
}

pub(super) fn settle_alternative(mut error: SyntaxError, which: &str) -> (SyntaxError, bool) {
    let lowest = error.phase == Phase::Lower;
    if lowest {
        error.message.push_str(which);
    }
    (error, lowest)
}
