use super::*;

pub(super) fn expand_slots<'s>(
    lists: &Lists<'s>,
    store: Store<'s>,
    pattern: Option<&str>,
    read: &CellRead,
    text: &str,
    quant: rs::Quant,
) -> Result<Vec<rs::Slot<'s>>, cp::Failure> {
    if let Some(slots) = pattern.and_then(|name| lists.pattern_slots(name)) {
        return Ok(slots.to_vec());
    }
    let _reading = census::reading("slot", text);
    let alts = read.test.as_ref().map_err(Clone::clone)?.lower(lists, store)?;
    Ok(vec![rs::Slot::new(quant, alts)])
}

fn name_quants(slots: &[rs::Slot]) -> Vec<bool> {
    slots.iter().map(|slot| slot.quant == rs::Quant::One).collect()
}

pub(super) struct SlotLines<'s> {
    pub(super) slots: Vec<rs::Slot<'s>>,
    pub(super) per_line: Vec<Vec<rs::Slot<'s>>>,
}

impl<'t, 's> Resolver<'_, 't, 's> {
    pub(super) fn settle_expansion<'x>(
        &mut self,
        quant: rs::Quant,
        expansion: Result<Vec<rs::Slot<'x>>, cp::Failure>,
        parse_error: impl FnOnce(&Self, cp::Failure) -> SyntaxError,
    ) -> Vec<rs::Slot<'x>>
    where
        's: 'x,
    {
        match expansion {
            Ok(found) => found,
            Err(failure) => {
                let error = parse_error(self, failure);
                vec![self.defer(error, quant)]
            }
        }
    }

    pub(super) fn read_slot_lines(&mut self, slot_lines: &[&'t RewriteSlotInput], cells: &BlockCells, overrides: &[Override], names: &mut Names) -> Located<SlotLines<'s>> {
        let mut read = SlotLines { slots: Vec::new(), per_line: Vec::new() };
        for (k, line) in slot_lines.iter().enumerate() {
            let picked = override_at(overrides, format::AltSite::Slot(k));
            let cell = cells.slot(k);
            let quant = if picked.is_some() { rs::Quant::One } else { line.quant };
            let empty = picked.is_some_and(Override::is_empty);
            let pattern = pattern_name(picked, cell, quant);
            let expansion = if empty { Ok(Vec::new()) } else { expand_slots(&self.lists, self.store, pattern, cell, line.cond.span().text(), quant) };
            let parse_error = |this: &Self, failure: cp::Failure| {
                this.piece_shown(line.cond.span(), failure.range, format!("slot {k}"), failure.message)
            };
            let expanded = self.settle_expansion(quant, expansion, parse_error);
            let one = name_quants(&expanded);
            let from = names.one_token.len();
            match picked.and_then(Override::lead) {
                Some(LeadPick::With) => drop(names.lead_slots.insert(from)),
                Some(LeadPick::Without) => drop(names.absent_lines.insert(k)),
                None => {}
            }
            names.spans.push((!one.is_empty()).then(|| (from, from + one.len() - 1)));
            names.one_token.extend(one);
            read.slots.extend(expanded.iter().cloned());
            read.per_line.push(expanded);
            if let Some(name) = &line.name
                && names.lines.insert(name.text.clone(), k).is_some()
            {
                return Err(self.at(name.span(), format!("duplicate name: {}", name.text)));
            }
        }
        Ok(read)
    }

    pub(super) fn note_pattern_overflow(&mut self, slot_lines: &[&'t RewriteSlotInput], overrides: &[Override], slots: &[rs::Slot]) {
        if slots.len() > rs::MAX_SLOTS {
            let error = self.slot_cell_error(slot_lines, overrides, "too many slots");
            self.note(error);
        } else if slots.iter().filter(|slot| slot.quant.is_lazy()).count() > rs::MAX_LAZY {
            let error = self.slot_cell_error(slot_lines, overrides, "at most two lazy repeats (`*?`, `*N?`) per pattern");
            self.note(error);
        }
    }
}
