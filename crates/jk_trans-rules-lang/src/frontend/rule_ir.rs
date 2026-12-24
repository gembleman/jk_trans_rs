use super::*;

fn rebased(part: ir::TextPartIR, base: u32) -> ir::TextPartIR {
    match part {
        ir::TextPartIR::Slots { from, to } => ir::TextPartIR::Slots { from: ir::SlotId(base + from.0), to: ir::SlotId(base + to.0) },
        context => context,
    }
}

impl<'t, 's> Resolver<'_, 't, 's> {
    pub(super) fn build_rule(&mut self, node: &'t RewriteRuleInput, id: &str, block_id: &str, draft: RuleDraft) -> Located<ir::RuleIR> {
        let RuleDraft { slots, left, right, rejects, acts, anchor, texts, ctx } = draft;
        let slots_id = self.builder.slots(&slots);
        let slots_id = self.convert(node.id.span(), slots_id)?;
        let base = slots_id.start;
        let anchor = self.anchor_ir(anchor, base);
        let terms = self.builder.terms(&left.alts);
        let left = self.convert(node.id.span(), terms)?;
        let right = self.builder.terms(&right);
        let right = self.convert(node.id.span(), right)?;
        let rejects = self.reject_irs(node, &rejects)?;
        let ctx = self.context_ir(ctx)?;
        let texts = self.text_irs(&texts, base)?;
        let (actions, order) = self.act_ir(node, slots_id, acts)?;
        let origin_line = u32::try_from(node.line).unwrap_or(u32::MAX);
        let origin = ir::OriginId(self.builder.ir.push(ir::OriginIR { line: origin_line }));
        Ok(ir::RuleIR {
            stage: self.stage,
            id: self.builder.text(id),
            block_id: Some(self.builder.text(block_id)),
            band: 0,
            join: false,
            pass: 0,
            source_order: 0,
            origin,
            anchor,
            left,
            slots: slots_id,
            right,
            rejects,
            ctx,
            texts,
            actions,
            order,
        })
    }

    fn anchor_ir(&mut self, anchor: AnchorRead, base: u32) -> ir::AnchorIR {
        let AnchorRead::Indexed { key, slot, values } = anchor else { return ir::AnchorIR::Scan };
        let field = if key == rs::Col::Surface { ir::AnchorField::Surface } else { ir::AnchorField::Lemma };
        let members: Vec<ir::StrId> = values.into_iter().map(|value| self.builder.text(value)).collect();
        ir::AnchorIR::Indexed { field, slot: ir::SlotId(base + slot as u32), members: self.builder.ir.alloc(members) }
    }

    fn reject_irs(&mut self, node: &'t RewriteRuleInput, reject_items: &[Vec<LocatedRejectAtom>]) -> Located<SliceId<ir::RejectIR>> {
        let mut rejects = Vec::with_capacity(reject_items.len());
        for item in reject_items {
            let mut atoms = Vec::with_capacity(item.len());
            for LocatedRejectAtom { relative, conds, .. } in item {
                let conds = self.builder.conds(conds);
                atoms.push(ir::RejectAtomIR { at: ir::RelativeToken(*relative), conds: self.convert(node.id.span(), conds)? });
            }
            rejects.push(ir::RejectIR { atoms: self.builder.ir.alloc(atoms) });
        }
        Ok(self.builder.ir.alloc(rejects))
    }

    fn context_ir(&mut self, ctx: &ContextBlocks) -> Located<Option<ir::ContextIR>> {
        if ctx.used().next().is_none() {
            return Ok(None);
        }
        let mut columns = Vec::new();
        let mut lazy = false;
        let used: Vec<_> = ctx.used().collect();
        let column_of = |ordinal: usize| used.iter().position(|block| block.ordinal == ordinal).map(|column| column as u32);
        for block in &used {
            let flat = block.flat();
            lazy |= has_lazy(&flat);
            let side = column_side(block.kind);
            let items = self.builder.slots(&flat);
            let (reject, next, repeat) = (block.kind.is_reject(), block.next.and_then(column_of), block.repeat);
            columns.push(ir::ContextColumnIR { side, reject, items: self.convert(block.kw, items)?, next, repeat });
        }
        Ok(Some(ir::ContextIR { columns: self.builder.ir.alloc(columns), lazy }))
    }

    fn text_irs(&mut self, read_texts: &[ReadText], base: u32) -> Located<SliceId<ir::TextCondIR>> {
        let mut texts = Vec::with_capacity(read_texts.len());
        for read in read_texts {
            let terms = self.builder.terms(&read.alts);
            let terms = self.convert(read.cond, terms)?;
            let parts: Vec<ir::TextPartIR> = read.parts.iter().map(|&part| rebased(part, base)).collect();
            texts.push(ir::TextCondIR { parts: self.builder.ir.alloc(parts), trim: self.builder.text(&read.trim), strip: self.builder.text(&read.strip), terms });
        }
        Ok(self.builder.ir.alloc(texts))
    }

    fn act_ir(&mut self, node: &'t RewriteRuleInput, slots_id: SliceId<SlotIR>, (entries, order): ActEntries) -> Located<(SliceId<Option<ir::SlotActionIR>>, Option<ir::OrderIR>)> {
        let mut actions = Vec::with_capacity(entries.len());
        for cases in &entries {
            let mut built = Vec::with_capacity(cases.len());
            for case in cases {
                let action = self.builder.direct_action(slots_id, &case.act, &case.marks, case.guard.as_ref());
                built.push(self.convert(node.id.span(), action)?);
            }
            let mut rest = built.into_iter();
            actions.push(rest.next().map(|mut head| {
                head.later = self.builder.ir.alloc(rest.collect());
                head
            }));
        }
        let actions = self.builder.ir.alloc(actions);
        let order = match order {
            None => None,
            Some((from, to, perm)) => {
                let built = self.builder.direct_order(slots_id, from, to, &perm);
                Some(self.convert(node.id.span(), built)?)
            }
        };
        Ok((actions, order))
    }
}
