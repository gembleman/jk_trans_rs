use super::*;

#[derive(Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub(super) enum SideKind {
    Left,
    Right,
}

impl SideKind {
    pub(super) fn ctx_kind(self) -> CtxKind {
        match self {
            SideKind::Left => CtxKind::Left,
            SideKind::Right => CtxKind::Right,
        }
    }
}

pub(super) fn last_side_value(node: &RewriteRuleInput, side: SideKind) -> Option<CellSpan<'_>> {
    node.lines.iter().rev().find_map(|line| match (line, side) {
        (RewriteLineInput::Left { value }, SideKind::Left) => Some(value.span()),
        (RewriteLineInput::Right { value }, SideKind::Right) => Some(value.span()),
        _ => None,
    })
}

pub(super) fn last_anchor(node: &RewriteRuleInput) -> Option<(CellSpan<'_>, Option<CellSpan<'_>>)> {
    node.lines.iter().rev().find_map(|line| match line {
        RewriteLineInput::Anchor { refs, over } => Some((refs.span(), over.as_ref().map(AsSpan::span))),
        _ => None,
    })
}

pub(super) struct CtxItem<'t, 's> {
    pub(super) name: Option<CellSpan<'t>>,
    pub(super) slots: Vec<rs::Slot<'s>>,
    all_one: bool,
}

impl CtxItem<'_, '_> {
    pub(super) fn width(&self) -> usize {
        self.slots.len()
    }
}

pub(super) struct CtxBlock<'t, 's> {
    pub(super) kind: CtxKind,
    pub(super) kw: CellSpan<'t>,
    pub(super) items: Vec<CtxItem<'t, 's>>,
    pub(super) repeat: bool,
    pub(super) inner: bool,
    pub(super) ordinal: usize,
    pub(super) next: Option<usize>,
}

impl<'s> CtxBlock<'_, 's> {
    pub(super) fn flat(&self) -> Vec<rs::Slot<'s>> {
        self.items.iter().flat_map(|item| item.slots.iter().cloned()).collect()
    }
}

pub(super) struct ContextBlocks<'t, 's>(pub(super) Vec<CtxBlock<'t, 's>>);

impl<'t, 's> ContextBlocks<'t, 's> {
    pub(super) fn first(&self, kind: CtxKind) -> Option<&CtxBlock<'t, 's>> {
        self.0.iter().find(|block| block.kind == kind)
    }

    pub(super) fn sides(&self) -> [Option<&CtxBlock<'t, 's>>; 2] {
        [self.first(CtxKind::Left), self.first(CtxKind::Right)]
    }

    pub(super) fn extra_sides(&self) -> impl Iterator<Item = &CtxBlock<'t, 's>> {
        let mains = self.sides();
        self.0.iter().filter(move |block| {
            matches!(block.kind, CtxKind::Left | CtxKind::Right)
                && !mains.iter().flatten().any(|main| std::ptr::eq(*main, *block))
        })
    }

    pub(super) fn trees(&self) -> impl Iterator<Item = &CtxBlock<'t, 's>> {
        self.0.iter().filter(|block| matches!(block.kind, CtxKind::Head | CtxKind::Dep) && !block.inner)
    }

    pub(super) fn inners(&self) -> impl Iterator<Item = &CtxBlock<'t, 's>> {
        self.0.iter().filter(|block| block.inner)
    }

    pub(super) fn rejects(&self) -> impl Iterator<Item = &CtxBlock<'t, 's>> {
        self.0.iter().filter(|block| block.kind.is_reject())
    }

    pub(super) fn used(&self) -> impl Iterator<Item = &CtxBlock<'t, 's>> {
        self.sides().into_iter().flatten().chain(self.extra_sides()).chain(self.trees()).chain(self.rejects()).chain(self.inners())
    }
}

pub(super) fn column_side(kind: CtxKind) -> ir::ColumnSide {
    match kind {
        CtxKind::Left | CtxKind::RejectLeft => ir::ColumnSide::Left,
        CtxKind::Right | CtxKind::RejectRight => ir::ColumnSide::Right,
        CtxKind::Head | CtxKind::RejectHead => ir::ColumnSide::Head,
        CtxKind::Dep | CtxKind::RejectDep => ir::ColumnSide::Dep,
    }
}

pub(super) fn has_lazy(slots: &[rs::Slot]) -> bool {
    slots.iter().any(|slot| slot.quant.is_lazy())
}

fn ctx_positions<'t>(block: &CtxBlock<'t, '_>, width: usize, pattern_fixed: bool) -> Vec<(CellSpan<'t>, Result<i64, String>)> {
    if block.kind.is_reject() {
        return Vec::new();
    }
    let left = block.kind.is_left();
    let order: Vec<usize> = if left { (0..block.items.len()).rev().collect() } else { (0..block.items.len()).collect() };
    let mut out = Vec::new();
    let mut distance = 0i64;
    let mut distance_fixed = left || pattern_fixed;
    for index in order {
        let item = &block.items[index];
        if let Some(name) = item.name {
            let position = if !item.all_one {
                Err("an optional or repeat item cannot be referenced (its position is not fixed)".to_string())
            } else if !distance_fixed {
                Err(if left { "the distance is unknown because a pattern side item is optional or repeat".to_string() } else { "the distance is unknown because the pattern or an earlier item is optional or repeat".to_string() })
            } else if left {
                Ok(-(distance + 1))
            } else {
                Ok(width as i64 + distance)
            };
            out.push((name, position));
        }
        distance += item.width() as i64;
        distance_fixed &= item.all_one;
    }
    out
}

impl<'t, 's> Resolver<'_, 't, 's> {
    fn read_side(&mut self, node: &'t RewriteRuleInput, side: SideKind, has_block: bool) -> Option<Vec<Vec<tc::Cond<'s>>>> {
        let value = last_side_value(node, side)?;
        let text = self.text(value);
        let _reading = census::reading("context", text);
        let no_test = text.trim() == cp::NO_TEST;
        let read = if no_test { Ok(Vec::new()) } else { cp::read_alts(text, REWRITE, &self.lists, self.store) };
        match read {
            Ok(parsed) => {
                (!has_block).then_some(parsed)
            }
            Err(failure) => {
                let error = self.side_failure(value, failure, <&str>::from(side));
                self.note(error);
                None
            }
        }
    }

    pub(super) fn read_context_blocks(&mut self, node: &'t RewriteRuleInput, cells: &BlockCells, overrides: &[Override]) -> Located<ContextBlocks<'t, 's>> {
        let mut blocks: Vec<CtxBlock<'t, 's>> = Vec::new();
        for (ordinal, block) in ctx_blocks_of(node).into_iter().enumerate() {
            let items = self.read_context_items(block, ordinal, cells, overrides)?;
            self.check_block_size(block, &items)?;
            blocks.push(CtxBlock { kind: block.kind, kw: block.kw.span(), items, repeat: block.repeat, inner: block.inner, ordinal, next: None });
        }
        for ordinal in 1..blocks.len() {
            if blocks[ordinal].inner {
                blocks[ordinal - 1].next = Some(ordinal);
            }
        }
        Ok(ContextBlocks(blocks))
    }

    fn read_context_items(&mut self, block: &'t RewriteCtxInput, ordinal: usize, cells: &BlockCells, overrides: &[Override]) -> Located<Vec<CtxItem<'t, 's>>> {
        let mut items = Vec::with_capacity(block.items.len());
        for (position, item) in block.items.iter().enumerate() {
            let picked = override_at(overrides, format::AltSite::Item(ordinal, position));
            if picked.is_some_and(Override::is_empty) {
                continue;
            }
            let read = cells.item(ordinal, position);
            let quant = if picked.is_some() { rs::Quant::One } else { item.quant };
            let pattern = pattern_name(picked, read, quant);
            let is_pattern = pattern.is_some();
            let name = item.name.as_ref().map(AsSpan::span);
            if let Some(name) = name.filter(|_| is_pattern) {
                return Err(self.at(name, "a pattern line cannot be named (a context item name refers to one item)"));
            }
            let expansion = expand_slots(&self.lists, self.store, pattern, read, item.cond.span().text(), quant);
            let parse_error = |this: &Self, failure: cp::Failure| {
                this.ctx_item_piece(item.cond.span(), block.kind, failure.range, failure.message)
            };
            let expanded = self.settle_expansion(quant, expansion, parse_error);
            let all_one = if is_pattern { expanded.iter().all(|slot| slot.quant == rs::Quant::One) } else { quant == rs::Quant::One };
            items.push(CtxItem { name, slots: expanded, all_one });
        }
        Ok(items)
    }

    fn check_block_size(&self, block: &'t RewriteCtxInput, items: &[CtxItem<'t, 's>]) -> Located<()> {
        let head = <&str>::from(block.kind);
        let (file, line, range) = (self.names.file_name(SourceId(block.kw.file)), block.kw.line, (block.kw.column, head.len()));
        if items.is_empty() && !block.items.is_empty() {
            return Err(lower_error(file, line, range, format::empty_block_message(head)));
        }
        let width: usize = items.iter().map(CtxItem::width).sum();
        if width > rs::MAX_SLOTS {
            let message = format!("too many items in the {head} block ({width} expanded items > {})", rs::MAX_SLOTS);
            return Err(lower_error(file, line, range, message));
        }
        Ok(())
    }

    pub(super) fn name_context_items(&self, ctx: &ContextBlocks<'t, 's>, names: &mut Names) -> Located<()> {
        let pattern_fixed = names.one_token.iter().all(|&one| one);
        for block in ctx.extra_sides() {
            if let Some(name) = block.items.iter().find_map(|item| item.name) {
                return Err(self.at(name, "items of the second and later `(<` or `(>` blocks on the same side cannot be named (names are used only in the first block)"));
            }
        }
        for block in &ctx.0 {
            for (name, position) in ctx_positions(block, names.one_token.len(), pattern_fixed) {
                let key = self.text(name).to_string();
                if names.lines.contains_key(&key) || names.ctx_pos.insert(key, position).is_some() {
                    return Err(self.at(name, format!("duplicate name: {}", self.text(name))));
                }
            }
            if !block.kind.is_reject() {
                let side = if block.kind.is_left() { ir::Side::Left } else { ir::Side::Right };
                let mut index = 0;
                for item in &block.items {
                    if let Some(name) = item.name {
                        names.ctx_items.insert(self.text(name).to_string(), (side, index));
                    }
                    index += item.width();
                }
            }
        }
        Ok(())
    }

    pub(super) fn note_context_column_errors(&mut self, ctx: &ContextBlocks) {
        for block in ctx.used() {
            let flat = block.flat();
            let check = if flat.is_empty() && block.next.is_none() {
                Some("context column is empty")
            } else if flat.len() > rs::MAX_SLOTS {
                Some("too many items in the context column")
            } else if flat.iter().filter(|slot| slot.quant.is_lazy()).count() > rs::MAX_LAZY {
                Some("at most two lazy repeats (`*?`, `*N?`) per context column")
            } else {
                None
            };
            if let Some(message) = check {
                let error = self.block_piece(block.kw, block.kind, message);
                self.note(error);
            }
        }
    }

    pub(super) fn read_sides(&mut self, node: &'t RewriteRuleInput, ctx: &ContextBlocks) -> (rs::Side<'s>, Vec<Vec<tc::Cond<'s>>>) {
        let [left_block, right_block] = ctx.sides();
        let left = self.read_side(node, SideKind::Left, left_block.is_some()).map(rs::Side::new);
        let right = self.read_side(node, SideKind::Right, right_block.is_some());
        (left.unwrap_or(rs::Side::new(Vec::new())), right.unwrap_or_default())
    }
}
