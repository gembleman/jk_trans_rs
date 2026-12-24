use super::*;
use crate::act_grammar::{
    INDEX_SHAPE, IndexReading, TargetIndex, TargetItem, TargetList, target_list,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AbsentItems {
    Resolve,
    Skip,
}

#[derive(Default)]
pub(super) struct Names {
    pub(super) lines: HashMap<String, usize>,
    pub(super) spans: Vec<Option<(usize, usize)>>,
    pub(super) one_token: Vec<bool>,
    pub(super) ctx_pos: HashMap<String, Result<i64, String>>,
    pub(super) ctx_items: HashMap<String, (ir::Side, usize)>,
    pub(super) absent_lines: HashSet<usize>,
    pub(super) lead_slots: HashSet<usize>,
}

impl Names {
    pub(super) fn is_absent(&self, name: &str) -> bool {
        self.lines.get(name).is_some_and(|line| self.absent_lines.contains(line))
    }

    fn item_absent(&self, text: &str, item: &TargetItem) -> bool {
        match item {
            TargetItem::Ref(target) => self.is_absent(&text[target.name.clone()]),
            TargetItem::Malformed(_) => false,
        }
    }

    pub(super) fn all_absent(&self, text: &str, list: &TargetList) -> bool {
        list.items.iter().all(|item| self.item_absent(text, item))
    }

    pub(super) fn resolve(&self, text: &str) -> Result<Vec<(usize, usize)>, Spanned> {
        self.resolve_refs(text, &target_list(text), AbsentItems::Resolve)
    }

    pub(super) fn resolve_refs(&self, text: &str, list: &TargetList, absent: AbsentItems) -> Result<Vec<(usize, usize)>, Spanned> {
        let mut out = Vec::new();
        for item in &list.items {
            census::act(census::ACT_NAMES, "listed_item");
            if absent == AbsentItems::Skip && self.item_absent(text, item) {
                census::act(census::ACT_NAMES, "listed_absent_skipped");
                continue;
            }
            out.push(self.resolve_item(text, item)?);
        }
        Ok(out)
    }

    fn resolve_item(&self, text: &str, item: &TargetItem) -> Result<(usize, usize), Spanned> {
        let range = item.trimmed();
        let trimmed = &text[range.clone()];
        let resolved = match item {
            TargetItem::Ref(target) => self.resolve_ref(
                &text[target.name.clone()],
                target.index.as_ref().map(|index| (&text[index.span.clone()], &index.reading)),
                trimmed.len(),
            ),
            TargetItem::Malformed(_) => fail(0, trimmed.len(), MALFORMED_REFERENCE),
        };
        resolved.map_err(|error| error.respanned(range.start, trimmed.len().max(1)))
    }

    pub(super) fn resolve_parts(
        &self,
        text: &str,
        list: &TargetList,
    ) -> Result<Vec<ir::TextPartIR>, Spanned> {
        list.items.iter().map(|item| self.text_part(text, item)).collect()
    }

    fn text_part(&self, text: &str, item: &TargetItem) -> Result<ir::TextPartIR, Spanned> {
        if let TargetItem::Ref(target) = item
            && target.index.is_none()
            && let Some(&(side, index)) = self.ctx_items.get(&text[target.name.clone()])
        {
            return Ok(ir::TextPartIR::Context { side, item: index as u32 });
        }
        let (from, to) = self.resolve_item(text, item)?;
        Ok(ir::TextPartIR::Slots { from: ir::SlotId(from as u32), to: ir::SlotId(to as u32) })
    }

    fn resolve_ref(&self, name: &str, index: Option<(&str, &IndexReading)>, item_len: usize) -> Result<(usize, usize), Spanned> {
        if self.ctx_pos.contains_key(name) {
            return fail(0, item_len, format!("{name} is a preceding or following context item (context items cannot be pointed to by actions, copy, mark or anchor; only `$name.s` (columns s l lb k), `text` and `reject {name}:` use them)"));
        }
        let Some(&line) = self.lines.get(name) else { return fail(0, item_len, format!("unknown name: {name}")) };
        let Some((from, to)) = self.spans[line] else { return fail(0, item_len, format::empty_line_message(Some(name))) };
        let width = to - from + 1;
        let Some((inner, reading)) = index else {
            census::act(census::ACT_NAMES, "ref_whole");
            return Ok((from, to));
        };
        let bad = || -> Result<(usize, usize), Spanned> { fail(0, item_len, format!("bracket position is outside the slot count ({width}) of {name}")) };
        census::act(census::ACT_NAMES, if inner.contains(':') { "ref_range" } else { "ref_index" });
        match reading {
            Err(_) => fail(0, item_len, INDEX_SHAPE),
            Ok(TargetIndex::One(i)) if *i < width => Ok((from + *i, from + *i)),
            Ok(TargetIndex::One(_)) => bad(),
            Ok(TargetIndex::Range(lower, upper)) => {
                let lower = lower.unwrap_or(0);
                let upper = upper.unwrap_or(width);
                if lower < upper && upper <= width {
                    Ok((from + lower, from + upper - 1))
                } else {
                    bad()
                }
            }
        }
    }

    pub(super) fn single(&self, text: &str) -> Result<usize, Spanned> {
        match self.resolve(text.trim())?[..] {
            [(from, to)] if from == to => Ok(from),
            _ => fail(0, text.len(), "must point to a single slot"),
        }
    }
}

const MALFORMED_REFERENCE: &str = "a reference takes the form `name`, `name[i]` or `name[a:b]`";

pub(super) struct ActScope<'n> {
    pub(super) names: &'n Names,
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) merge: bool,
    pub(super) consumed: Option<usize>,
}

impl act_resolve::RefScope for ActScope<'_> {
    fn first(&self) -> usize {
        self.first
    }

    fn last(&self) -> usize {
        self.last
    }

    fn merge(&self) -> bool {
        self.merge
    }

    fn single(&self, text: &str) -> Result<usize, Spanned> {
        self.names.single(text)
    }

    fn is_one_token(&self, slot: usize) -> bool {
        self.names.one_token[slot] || self.consumed == Some(slot)
    }

    fn has_slot_name(&self, name: &str) -> bool {
        self.names.lines.contains_key(name)
    }

    fn context_item(&self, name: &str) -> Option<(bool, usize)> {
        self.names.ctx_items.get(name).map(|&(side, index)| (side == ir::Side::Left, index))
    }

    fn is_reject_context(&self, name: &str) -> bool {
        self.names.ctx_pos.contains_key(name)
    }
}
