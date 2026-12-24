use super::*;

const EMPTY_CHAR_SET_MESSAGE: &str = "the trim/strip character set is empty";

pub(super) type AnchorRead<'s> = crate::anchor::RuleAnchor<'s, rs::Col>;

pub(super) struct ReadText<'a, 's> {
    pub(super) parts: Vec<ir::TextPartIR>,
    pub(super) trim: Cow<'a, str>,
    pub(super) strip: Cow<'a, str>,
    pub(super) cond: CellSpan<'a>,
    pub(super) alts: Vec<Vec<tc::Cond<'s>>>,
}

impl<'t, 's> Resolver<'_, 't, 's> {
    pub(super) fn read_texts(&mut self, node: &'t RewriteRuleInput, names: &Names, ctx: &ContextBlocks) -> Located<Vec<ReadText<'t, 's>>> {
        let mut read_texts = Vec::new();
        for line in node.lines.iter().filter(|line| matches!(line, RewriteLineInput::Text { .. })) {
            if let Some(read) = self.read_text(names, ctx.sides(), line)? {
                read_texts.push(read);
            }
        }
        Ok(read_texts)
    }

    pub(super) fn read_anchor(&mut self, node: &'t RewriteRuleInput, names: &Names, slots: &[rs::Slot<'s>], line_slots: &[Vec<rs::Slot<'s>>]) -> Located<AnchorRead<'s>> {
        const BLOCKED: AnchorRead<'static> = AnchorRead::Scan;
        let Some((refs, over)) = last_anchor(node) else {
            return Ok(match crate::anchor::derive_anchor(slots) {
                Some(anchor) => anchor,
                None => {
                    let error = self.head_line(node, "the anchor cannot be extracted, please write it (`slot_number:key=value|value`)").in_phase(Phase::Anchor);
                    self.note(error);
                    BLOCKED
                }
            });
        };
        let slot = names.single(self.text(refs)).map_err(|error| self.inside(refs, error))?;
        let anchor = match over {
            Some(over) => match cp::parse_anchor(slot, self.text(over), self.store) {
                Ok(anchor) => anchor,
                Err(failure) => {
                    let error = match failure.range {
                        Some((start, len)) => self.inside(over, Spanned::new(start, len, &failure.message)).in_phase(Phase::TextCheck),
                        None => self.anchor_failure(refs, failure),
                    };
                    self.note(error);
                    return Ok(BLOCKED);
                }
            },
            None => {
                let line = names.spans.iter().position(|span| span.is_some_and(|(from, to)| (from..=to).contains(&slot))).unwrap_or(0);
                let first = names.spans[line].map_or(0, |(from, _)| from);
                let entry = slot.checked_sub(first).and_then(|index| line_slots[line].get(index));
                match entry.and_then(crate::anchor::slot_anchor) {
                    Some((key, values)) => AnchorRead::Indexed { key, slot, values },
                    None => {
                        let message = "the anchor value cannot be extracted from that slot condition (write `anchor ref: s=value`)";
                        let error = self.at(refs, message).in_phase(Phase::TextCheck);
                        self.note(error);
                        return Ok(BLOCKED);
                    }
                }
            }
        };
        if let Some(error) = self.anchor_unwritable(over.unwrap_or(refs), &anchor) {
            self.note(error);
            return Ok(BLOCKED);
        }
        Ok(match cp::check_anchor(&anchor, slots) {
            Ok(()) => anchor,
            Err(failure) => {
                let error = self.anchor_failure(refs, failure);
                self.note(error);
                BLOCKED
            }
        })
    }

    fn anchor_failure(&self, refs: CellSpan<'t>, failure: cp::Failure) -> SyntaxError {
        SyntaxError::new(self.names.file_name(refs.file()), refs.line(), (refs.column(), refs.len()), failure.message).in_field("anchor").in_phase(Phase::Anchor)
    }

    fn anchor_unwritable(&self, span: CellSpan<'t>, anchor: &AnchorRead) -> Option<SyntaxError> {
        let AnchorRead::Indexed { values, .. } = anchor else { return None };
        let separator = values.iter().any(|value| value.contains(CELL_SEPARATOR));
        if !separator && !values.iter().any(|value| value.contains(CELL_CONTROLS)) {
            return None;
        }
        let raw = self.text(span);
        let (what, found) = if separator {
            (format::CELL_SEPARATOR_MESSAGE, raw.find(CELL_SEPARATOR).map(|at| (at, CELL_SEPARATOR.len())))
        } else {
            ("a value cannot contain tabs or line breaks", raw.find(CELL_CONTROLS).map(|at| (at, 1)))
        };
        let (at, len) = found.unwrap_or((0, raw.len()));
        let start = span.start + at;
        let culprit = CellSpan { start, end: start + len, ..span };
        Some(self.span_piece(culprit, "anchor", format!("{what}: {:?}", raw.trim())).in_phase(Phase::TextCheck))
    }

    fn text_cond_error(&self, cond: CellSpan<'t>, found: Option<(usize, usize)>, message: impl Into<String>) -> SyntaxError {
        let span = found.map_or(cond, |(start, len)| CellSpan { start: cond.start + start, end: cond.start + start + len, ..cond });
        self.span_piece(span, "text", message).in_phase(Phase::Text)
    }

    fn char_set(&self, cell: Option<&'t RuleCell>) -> Located<Cow<'t, str>> {
        let Some(cell) = cell else { return Ok(Cow::Borrowed("")) };
        let span = cell.span();
        let chars = match written_value(&cell.text) {
            Ok(read) => read.text,
            Err(error) if error.fault == ValueFault::Empty => Cow::Borrowed(""),
            Err(error) => {
                let found = Some((error.range.start, error.range.len()));
                return Err(self.text_cond_error(span, found, error.fault.message()));
            }
        };
        let refused = |message: String| Err(self.text_cond_error(span, None, message));
        if chars.is_empty() {
            return refused(EMPTY_CHAR_SET_MESSAGE.to_string());
        }
        if chars.contains(char::is_control) {
            return refused("control characters cannot be used in trim/strip characters".to_string());
        }
        let repeated = chars.char_indices().find(|&(at, c)| chars[..at].contains(c));
        match repeated {
            Some((_, c)) => refused(repeated_message(c.encode_utf8(&mut [0; 4]))),
            None => Ok(chars),
        }
    }

    fn read_text(&mut self, names: &Names, blocks: [Option<&CtxBlock>; 2], line: &'t RewriteLineInput) -> Located<Option<ReadText<'t, 's>>> {
        let RewriteLineInput::Text { refs, list, trim, strip, cond } = line else { return Ok(None) };
        let cond = cond.span();
        let refs = refs.span();
        let parts = names
            .resolve_parts(self.text(refs), list)
            .map_err(|error| self.inside(refs, error))?;
        let mut readable = true;
        for part in &parts {
            let ir::TextPartIR::Context { side, item } = *part else { continue };
            let (block, label) = if side == ir::Side::Left { (blocks[0], "left") } else { (blocks[1], "right") };
            let outside = item as usize >= block.map_or(0, |block| block.flat().len());
            let message = if outside {
                format!("the text reference is outside the {label} column items")
            } else if block.is_some_and(|block| has_lazy(&block.flat())) {
                "a context column with a lazy repeat (`*?`, `*N?`) cannot be read by text".to_string()
            } else {
                continue;
            };
            let error = self.text_piece(cond, message);
            self.note(error);
            readable = false;
            break;
        }
        let text = self.text(cond);
        let _reading = census::reading("anchor_text", text);
        let trim_text = self.char_set(trim.as_ref())?;
        let strip_text = self.char_set(strip.as_ref())?;
        let alts = match cp::read_alts(text, REWRITE, &self.lists, self.store) {
            Ok(alts) => alts,
            Err(failure) => {
                let error = self.text_cond_error(cond, failure.range, failure.message);
                self.note(error);
                return Ok(None);
            }
        };
        let lead = text.len() - text.trim_start().len();
        for item in alts.iter().flatten() {
            let key_ok = match &item.kind {
                tc::Kind::Field(tc::Key::Text(key), _)
                | tc::Kind::Contains(key, _)
                | tc::Kind::Class { key, .. } => {
                    matches!(key, rs::Col::Surface | rs::Col::Lemma | rs::Col::LemmaBase | rs::Col::Kana)
                }
                tc::Kind::Field(..)
                | tc::Kind::Adjacent
                | tc::Kind::Stretch
                | tc::Kind::Edge
                | tc::Kind::Vacant
                | tc::Kind::Same(..)
                | tc::Kind::Form(_)
                | tc::Kind::NounFacet(_)
                | tc::Kind::Lemma(_)
                | tc::Kind::SemClassIds(..)
                | tc::Kind::Extern(_) => false,
            };
            if !key_ok {
                let message = "a text condition uses only s, l, lb and k column conditions on the joined text (no part of speech, inflection, adj, BOS, EOS, VACANT or column comparison)";
                let error = self.text_cond_error(cond, Some((lead + item.range.start, item.range.end - item.range.start)), message);
                self.note(error);
                readable = false;
                break;
            }
        }
        Ok(readable.then_some(ReadText { parts, trim: trim_text, strip: strip_text, cond, alts }))
    }
}
