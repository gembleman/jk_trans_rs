use jk_trans_text::symbol_table::{TAG_SEPARATOR, sense_tag_base, untagged_of};

use super::*;

pub(super) struct RuleDraft<'a, 't, 's> {
    pub(super) slots: Vec<rs::Slot<'s>>,
    pub(super) left: rs::Side<'s>,
    pub(super) right: Vec<Vec<tc::Cond<'s>>>,
    pub(super) rejects: Vec<Vec<LocatedRejectAtom<'s>>>,
    pub(super) acts: ActEntries<'s>,
    pub(super) anchor: AnchorRead<'s>,
    pub(super) texts: Vec<ReadText<'a, 's>>,
    pub(super) ctx: &'a ContextBlocks<'t, 's>,
}

fn stage_condition_error(stage: rs::Stage, conds: &[&tc::Cond]) -> Option<&'static str> {
    let used = |test: &dyn Fn(&tc::Cond) -> bool| conds.iter().any(|cond| test(cond));
    if stage == rs::Stage::Analysis && used(&|cond| matches!(&cond.kind, tc::Kind::Field(key, _) if tc::is_dict_key(*key))) {
        return Some("dictionary conditions (d, dx) are used only in lexical and grammar tables (the analysis stage has no dictionary)");
    }
    if stage == rs::Stage::Analysis && used(&|cond| matches!(&cond.kind, tc::Kind::Field(tc::Key::Extern, _))) {
        return Some("the external check condition (ex) is used only in lexical and grammar tables (the analysis stage has no dictionary)");
    }
    if stage != rs::Stage::Lexical && used(&|cond| matches!(cond.kind, tc::Kind::Stretch)) {
        return Some("the elongation condition (el) is used only in local retagging tables (lexical) (elongation marks are precomputed only in that stage)");
    }
    None
}

struct HeadwordTest<'c, 'a> {
    range: tc::SrcRange,
    values: Vec<&'c tc::Pat<'a>>,
}

fn edits_of<'a, 'x>(act: &'a cp::ActSpec<'x>) -> Vec<&'a cp::EditSpec<'x>> {
    match act {
        cp::ActSpec::Keep | cp::ActSpec::Blank { .. } => Vec::new(),
        cp::ActSpec::Edit(edit) | cp::ActSpec::Merge { edit, .. } => vec![&**edit],
        cp::ActSpec::Copy { edit, .. } => edit.iter().map(|edit| &**edit).collect(),
        cp::ActSpec::Split { pieces, .. } => pieces.iter().collect(),
    }
}

fn sense_bases<'x>(cases: &[CaseSpec<'x>]) -> Vec<&'x str> {
    if cases.iter().any(|case| case.guard.is_some()) {
        return Vec::new();
    }
    let literal_lemma = |edit: &cp::EditSpec<'x>| match edit.lemma {
        cp::Text::Lit(lemma) => sense_tag_base(lemma),
        _ => None,
    };
    cases.iter().flat_map(|case| edits_of(&case.act)).filter_map(literal_lemma).collect()
}

fn lemma_pats<'c, 'a>(cond: &'c tc::Cond<'a>) -> Option<&'c [tc::Pat<'a>]> {
    match &cond.kind {
        tc::Kind::Field(tc::Key::Text(rs::Col::Lemma), pats) => Some(pats),
        _ => None,
    }
}

fn required_lemma_conds<'c, 'a>(alt: &'c [tc::Cond<'a>]) -> impl Iterator<Item = (&'c tc::Cond<'a>, &'c [tc::Pat<'a>])> {
    alt.iter().filter(|cond| !cond.neg).filter_map(|cond| Some((cond, lemma_pats(cond)?)))
}

fn rejected_lemma_pats<'c, 'a>(alt: &'c [tc::Cond<'a>]) -> impl Iterator<Item = &'c tc::Pat<'a>> {
    alt.iter().filter(|cond| cond.neg).filter_map(lemma_pats).flatten()
}

fn names_tail(alt: &[tc::Cond]) -> bool {
    let tagged = |pat: &tc::Pat| untagged_of(pat.text).len() != pat.text.len();
    required_lemma_conds(alt).flat_map(|(_, pats)| pats).any(tagged)
}

fn headword_test<'c, 'a>(alt: &'c [tc::Cond<'a>]) -> Option<HeadwordTest<'c, 'a>> {
    let mut required = required_lemma_conds(alt).peekable();
    let range = required.peek()?.0.range;
    let mut values: Vec<&'c tc::Pat<'a>> = Vec::new();
    for pat in required.flat_map(|(_, pats)| pats).filter(|pat| pat.mode == rs::PatMode::Equal) {
        if !values.iter().any(|seen| seen.text == pat.text) {
            values.push(pat);
        }
    }
    (!values.is_empty()).then_some(HeadwordTest { range, values })
}

fn rejects_tail_of(alt: &[tc::Cond], headword: &str) -> bool {
    let prefix_of_headword = |pat: &tc::Pat| pat.mode == rs::PatMode::Prefix && pat.text.strip_suffix(TAG_SEPARATOR) == Some(headword);
    rejected_lemma_pats(alt).any(prefix_of_headword)
}

impl<'t, 's> Resolver<'_, 't, 's> {
    fn tail_rejection(&self, test: &HeadwordTest<'_, 's>) -> tc::Cond<'s> {
        let tail_prefix = |pat: &&tc::Pat| tc::Pat::new(self.store.text(&format!("{}{TAG_SEPARATOR}", pat.text)), rs::PatMode::Prefix);
        let prefixes = test.values.iter().map(tail_prefix).collect();
        tc::Cond { kind: tc::Kind::Field(tc::Key::Text(rs::Col::Lemma), prefixes), neg: true, range: test.range }
    }

    fn sense_rejection(&self, alt: &[tc::Cond<'s>], bases: &[&str]) -> Option<tc::Cond<'s>> {
        let test = headword_test(alt)?;
        let exposed = test.values.iter().any(|pat| bases.contains(&pat.text));
        let rejected = test.values.iter().all(|pat| rejects_tail_of(alt, pat.text));
        (exposed && !rejected).then(|| self.tail_rejection(&test))
    }

    pub(super) fn sense_guarded(&self, slots: Vec<rs::Slot<'s>>, entries: &[SlotCases<'s>]) -> Vec<rs::Slot<'s>> {
        let guard = |(at, mut slot): (usize, rs::Slot<'s>)| {
            let bases = entries.get(at).map(|cases| sense_bases(cases)).unwrap_or_default();
            if !bases.is_empty() && !slot.alts.iter().any(|alt| names_tail(alt)) {
                for alt in &mut slot.alts {
                    let rejection = self.sense_rejection(alt, &bases);
                    alt.extend(rejection);
                }
            }
            slot
        };
        slots.into_iter().enumerate().map(guard).collect()
    }

    pub(super) fn row(&mut self, node: &'t RewriteRuleInput, id: &str, block_id: &str, slot_lines: &[&'t RewriteSlotInput], cells: &BlockCells, overrides: &[Override]) -> Located<ir::RuleIR> {
        self.pending = None;
        let result = self.row_inner(node, id, block_id, slot_lines, cells, overrides);
        match (self.pending.take(), result) {
            (Some(pending), Err(error)) if error.phase < pending.phase => Err(error),
            (Some(pending), _) => Err(pending),
            (None, result) => result,
        }
    }

    fn row_inner(&mut self, node: &'t RewriteRuleInput, id: &str, block_id: &str, slot_lines: &[&'t RewriteSlotInput], cells: &BlockCells, overrides: &[Override]) -> Located<ir::RuleIR> {
        self.require_fields(node, id, slot_lines, overrides)?;
        let mut names = Names::default();
        let lines = self.read_slot_lines(slot_lines, cells, overrides, &mut names)?;
        let ctx = self.read_context_blocks(node, cells, overrides)?;
        self.note_pattern_overflow(slot_lines, overrides, &lines.slots);
        self.name_context_items(&ctx, &mut names)?;
        self.note_context_column_errors(&ctx);
        let (left, right) = self.read_sides(node, &ctx);
        let rejects = self.read_rejects(node, &names)?;
        let (acts, act_spans) = self.read_actions(node, &names, &lines.slots, &ctx);
        let anchor = self.read_anchor(node, &names, &lines.slots, &lines.per_line)?;
        let texts = self.read_texts(node, &names, &ctx)?;
        let slots = self.sense_guarded(lines.slots, &acts.0);
        let draft = RuleDraft { slots, left, right, rejects, acts, anchor, texts, ctx: &ctx };
        if let Some(error) = self.pending.take() {
            return Err(error);
        }
        self.check_stage_conditions(node, &draft)?;
        let rule = self.build_rule(node, id, block_id, draft)?;
        if self.want_prov == ProvenanceMode::Collect {
            let prov = self.provenance(node, slot_lines, cells, overrides, &act_spans);
            self.block_prov.push(prov);
        }
        Ok(rule)
    }

    fn require_fields(&self, node: &'t RewriteRuleInput, id: &str, slot_lines: &[&'t RewriteSlotInput], overrides: &[Override]) -> Located<()> {
        let has_act = node.lines.iter().any(|line| matches!(line, RewriteLineInput::Act { .. }) || matches!(line, RewriteLineInput::Slot(slot) if slot.act.is_some()));
        for (missing, name) in [(slot_lines.len() == empty_lines(overrides), "slot"), (!has_act, "action")] {
            if missing {
                let range = (0, node.id.column + id.len());
                return Err(lower_error(self.names.file_name(SourceId(node.id.file)), node.line, range, format!("missing required field: {name}")));
            }
        }
        Ok(())
    }

    fn check_stage_conditions(&self, node: &'t RewriteRuleInput, draft: &RuleDraft<'_, 't, 's>) -> Located<()> {
        let mut conds: Vec<&tc::Cond> = Vec::new();
        for slot in &draft.slots {
            conds.extend(slot.alts.iter().flatten());
        }
        conds.extend(draft.left.alts.iter().flatten());
        conds.extend(draft.right.iter().flatten());
        for block in draft.ctx.used() {
            conds.extend(block.items.iter().flat_map(|item| item.slots.iter()).flat_map(|slot| slot.alts.iter().flatten()));
        }
        conds.extend(draft.rejects.iter().flatten().flat_map(|atom| atom.conds.iter()));
        for entry in &draft.acts.0 {
            for guard in entry.iter().filter_map(|case| case.guard.as_ref()) {
                if let GuardTest::Alts(alts) = &guard.test {
                    conds.extend(alts.iter().flatten());
                }
            }
        }
        match stage_condition_error(self.stage, &conds) {
            Some(message) => Err(self.head_line(node, message)),
            None => Ok(()),
        }
    }
}
