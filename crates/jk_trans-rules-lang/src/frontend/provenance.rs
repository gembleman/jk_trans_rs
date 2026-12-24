use super::*;

#[derive(Clone)]
pub struct ProvPlace {
    pub text: String,
    pub line: usize,
    pub col: usize,
    pub field: String,
}

#[derive(Clone)]
pub struct ProvItem {
    pub line: usize,
    pub col: usize,
    pub field: String,
    pub start: usize,
    pub len: usize,
    pub whole: bool,
    pub conds: bool,
    pub text: String,
    pub test_start: usize,
}

#[derive(Clone)]
pub struct RuleProv {
    pub file: String,
    pub whole: ProvPlace,
    pub anchor: Option<ProvPlace>,
    pub lines: usize,
    pub slots: Vec<ProvItem>,
    pub left: Option<ProvItem>,
    pub right: Option<ProvItem>,
    pub rejects: Vec<ProvItem>,
    pub acts: Vec<(usize, usize, ProvPlace)>,
}

pub struct Provenance {
    pub rules: Vec<RuleProv>,
}

#[derive(Clone, Copy)]
pub enum Expansion {
    Tests { conds: bool },
    Pattern { slots: usize },
}

pub fn prov_items(place: &ProvPlace, expansion: Expansion) -> Vec<ProvItem> {
    let item = |start: usize, text: &str, whole: bool, conds: bool, test_start: usize| ProvItem {
        line: place.line,
        col: place.col,
        field: place.field.clone(),
        start,
        len: text.len(),
        whole,
        conds,
        text: text.to_string(),
        test_start,
    };
    match expansion {
        Expansion::Pattern { slots } => {
            (0..slots).map(|_| item(0, &place.text, true, false, 0)).collect()
        }
        Expansion::Tests { conds } => {
            let mut out = Vec::new();
            let mut offset = 0;
            for body in place.text.split(" ; ") {
                out.push(item(offset, body, false, conds, cp::test_lead(body)));
                offset += body.len() + 3;
            }
            out
        }
    }
}

fn block_expansion(pattern: Option<usize>, items: usize) -> Expansion {
    match pattern {
        Some(slots) if items == 1 => Expansion::Pattern { slots },
        Some(_) => Expansion::Pattern { slots: 1 },
        None => Expansion::Tests { conds: items == 1 },
    }
}

impl<'t, 's> Resolver<'_, 't, 's> {
    pub(super) fn provenance(&self, node: &'t RewriteRuleInput, slot_lines: &[&'t RewriteSlotInput], cells: &BlockCells, overrides: &[Override], act_spans: &[(usize, usize, CellSpan<'t>)]) -> RuleProv {
        let place = |span: CellSpan<'t>, text: String, field: &str| {
            ProvPlace { text, line: span.line(), col: span.column(), field: field.to_string() }
        };
        let block_place = |ordinal: usize, block: &'t RewriteCtxInput| {
            let mut texts: Vec<&str> = Vec::new();
            let mut pattern = None;
            for (position, item) in block.items.iter().enumerate() {
                let picked = override_at(overrides, format::AltSite::Item(ordinal, position));
                if picked.is_some_and(Override::is_empty) {
                    continue;
                }
                let source = picked_source(picked, item.cond.span());
                let quant = if picked.is_some() { rs::Quant::One } else { item.quant };
                let found = pattern_name(picked, cells.item(ordinal, position), quant);
                let width = || found.and_then(|name| self.lists.pattern_slots(name)).map(<[_]>::len);
                pattern = pattern.or_else(width);
                texts.push(source.text());
            }
            let at = place(block.kw.span(), texts.join(rs::CTX_SEP), <&str>::from(block.kind));
            (at, block_expansion(pattern, texts.len()))
        };
        let blocks = || ctx_blocks_of(node).into_iter().enumerate();
        let mut slots = Vec::new();
        for (k, line) in slot_lines.iter().enumerate() {
            let picked = override_at(overrides, format::AltSite::Slot(k));
            if picked.is_some_and(Override::is_empty) {
                continue;
            }
            let source = picked_source(picked, line.cond.span());
            let at = place(source, self.text(source).to_string(), &format!("slot {k}"));
            let quant = if picked.is_some() { rs::Quant::One } else { line.quant };
            let found = pattern_name(picked, cells.slot(k), quant).and_then(|name| self.lists.pattern_slots(name));
            let expansion = match found {
                Some(found) => Expansion::Pattern { slots: found.len() },
                None => Expansion::Tests { conds: true },
            };
            slots.extend(prov_items(&at, expansion));
        }
        let side = |side: SideKind| {
            let (at, expansion) = match last_side_value(node, side) {
                Some(value) => {
                    let at = place(value, self.text(value).to_string(), <&str>::from(side));
                    (at, Expansion::Tests { conds: true })
                }
                None => blocks().find(|(_, block)| block.kind == side.ctx_kind()).map(|(ordinal, block)| block_place(ordinal, block))?,
            };
            prov_items(&at, expansion).into_iter().next()
        };
        let mut rejects = Vec::new();
        for line in &node.lines {
            if let RewriteLineInput::Reject { value } = line {
                let at = place(value.span(), value.text.clone(), "reject");
                rejects.extend(prov_items(&at, Expansion::Tests { conds: false }));
            }
        }
        for (ordinal, block) in blocks().filter(|(_, block)| block.kind.is_reject()) {
            let (at, expansion) = block_place(ordinal, block);
            rejects.extend(prov_items(&at, expansion));
        }
        let anchor = last_anchor(node).map(|(refs, over)| {
            let text = match over {
                Some(over) => format!("{}: {}", self.text(refs), self.text(over)),
                None => self.text(refs).to_string(),
            };
            place(refs, text, "anchor")
        });
        let acts = act_spans.iter().map(|&(from, to, span)| (from, to, place(span, self.text(span).to_string(), &act_field(from, to)))).collect();
        let whole = ProvPlace { text: String::new(), line: node.line, col: 0, field: "rewrite".to_string() };
        RuleProv { file: self.names.file_name(SourceId(node.id.file)).to_string(), whole, anchor, lines: slot_lines.len() - empty_lines(overrides), slots, left: side(SideKind::Left), right: side(SideKind::Right), rejects, acts }
    }
}
