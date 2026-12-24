use super::*;

fn cond_culprit(cond_span: CellSpan<'_>, range: Option<(usize, usize)>) -> CellSpan<'_> {
    match range {
        Some((start, len)) => CellSpan { start: cond_span.start + start, end: cond_span.start + start + len, ..cond_span },
        None => cond_span,
    }
}

struct SplitRejectAtom<'t> {
    lhs: CellSpan<'t>,
    cond_span: CellSpan<'t>,
    relative: i64,
}

pub(super) struct LocatedRejectAtom<'s> {
    pub(super) relative: i32,
    pub(super) conds: Vec<tc::Cond<'s>>,
}

pub(super) enum RejectFail<'t> {
    Format(Spanned),
    Parse { at: CellSpan<'t>, message: String },
}

impl From<Spanned> for RejectFail<'_> {
    fn from(error: Spanned) -> Self {
        RejectFail::Format(error)
    }
}

impl<'t, 's> Resolver<'_, 't, 's> {
    fn reject_separator(&self, value: CellSpan<'t>) -> Option<SyntaxError> {
        let text = self.text(value);
        let at = text.find(CELL_SEPARATOR)?;
        let start = value.start + at;
        let span = CellSpan { start, end: start + CELL_SEPARATOR.len(), ..value };
        let message = format!("{}: {text:?}", format::CELL_SEPARATOR_MESSAGE);
        Some(self.span_piece(span, "reject", message).in_phase(Phase::TextCheck))
    }

    pub(super) fn read_rejects(&mut self, node: &'t RewriteRuleInput, names: &Names) -> Located<Vec<Vec<LocatedRejectAtom<'s>>>> {
        let mut items = Vec::new();
        for line in &node.lines {
            let RewriteLineInput::Reject { value } = line else { continue };
            let value = value.span();
            let atoms = match self.reject_atoms(value, names) {
                Err(RejectFail::Format(error)) => return Err(self.inside(value, error)),
                Err(RejectFail::Parse { at, message }) => {
                    let error = self.reject_separator(value).unwrap_or_else(|| self.span_piece(at, "reject", message).in_phase(Phase::Not));
                    self.note(error);
                    Vec::new()
                }
                Ok(atoms) => {
                    if let Some(error) = self.reject_separator(value) {
                        self.note(error);
                    }
                    atoms
                }
            };
            items.push(atoms);
        }
        Ok(items)
    }

    fn reject_atoms(&self, value: CellSpan<'t>, names: &Names) -> Result<Vec<LocatedRejectAtom<'s>>, RejectFail<'t>> {
        let mut atoms: Vec<LocatedRejectAtom<'s>> = Vec::new();
        let mut failure: Option<(CellSpan<'t>, String)> = None;
        for atom in jk_trans_rules_ir::value_text::split_outside_quotes(self.text(value), " & ") {
            let SplitRejectAtom { lhs, cond_span, relative } = self.split_reject_atom(value, atom, names)?;
            if failure.is_some() {
                continue;
            }
            let Ok(distance) = i32::try_from(relative) else {
                failure = Some((lhs, "not position is not an integer".to_string()));
                continue;
            };
            let _reading = census::reading("reject", self.text(cond_span));
            match cp::read_conjunction(self.text(cond_span), REWRITE, &self.lists, self.store) {
                Ok(conds) => {
                    atoms.push(LocatedRejectAtom { relative: distance, conds });
                }
                Err(error) => failure = Some((cond_culprit(cond_span, error.range), error.message)),
            }
        }
        match failure {
            Some((at, message)) => Err(RejectFail::Parse { at, message }),
            None => Ok(atoms),
        }
    }

    fn split_reject_atom(&self, value: CellSpan<'t>, atom: &'t str, names: &Names) -> Result<SplitRejectAtom<'t>, Spanned> {
        let text = self.text(value);
        let base = column(text, atom);
        let Some((lhs, cond)) = split_atom(atom) else { return Err(Spanned::new(base, atom.len(), "a reject atom is `ref: condition`, `+k: condition` or `-k: condition`")) };
        let lhs = lhs.trim();
        let relative: i64 = if lhs.starts_with(['+', '-']) && lhs.len() > 1 && lhs[1..].bytes().all(|b| b.is_ascii_digit()) {
            lhs.parse::<i64>().map_err(|_| Spanned::new(base, lhs.len(), "distance is not an integer"))?
        } else if let Some(position) = names.ctx_pos.get(lhs) {
            position.clone().map_err(|message| Spanned::new(base, lhs.len().max(1), format!("{lhs}: {message}")))?
        } else {
            let slot = names.single(lhs).map_err(|error| error.respanned(base, lhs.len().max(1)))?;
            if names.one_token[..=slot].iter().any(|&one| !one) {
                let message = "a reject reference points only to a slot whose earlier slots are all one token each (otherwise use a distance counted with `+k:`)";
                return Err(Spanned::new(base, lhs.len().max(1), message));
            }
            slot as i64
        };
        Ok(SplitRejectAtom { lhs: value.part(lhs), cond_span: value.part(cond), relative })
    }
}
