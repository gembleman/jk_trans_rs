use super::*;

pub(super) struct Resolver<'r, 't, 's> {
    pub(super) file: &'r str,
    pub(super) names: &'r SourceNames<'t>,
    pub(super) store: Store<'s>,
    pub(super) lists: Lists<'s>,
    pub(super) stage: rs::Stage,
    pub(super) builder: Builder,
    pub(super) pending: Option<SyntaxError>,
    pub(super) block_prov: Vec<RuleProv>,
    pub(super) want_prov: ProvenanceMode,
    pub(super) fail_id: Option<String>,
}

impl<'t, 's> Resolver<'_, 't, 's> {
    pub(super) fn text(&self, span: CellSpan<'t>) -> &'t str {
        span.text()
    }

    pub(super) fn at(&self, span: CellSpan<'t>, message: impl Into<String>) -> SyntaxError {
        cell_error(self.names, span, message)
    }

    pub(super) fn inside(&self, span: CellSpan<'t>, error: Spanned) -> SyntaxError {
        inside_cell_error(self.names, span, error)
    }

    pub(super) fn convert<T>(&self, span: CellSpan<'t>, result: Result<T, String>) -> Located<T> {
        result.map_err(|message| self.at(span, message).in_phase(Phase::Row))
    }

    pub(super) fn piece_shown(&self, src: CellSpan<'t>, shown: Option<(usize, usize)>, field: impl Into<String>, message: impl Into<String>) -> SyntaxError {
        let (offset, len) = shown.unwrap_or((0, src.len()));
        let (line, column) = src.position(offset);
        spot(self.names.file_name(src.file()), line, column, len, message).in_field(field).in_phase(Phase::Parse)
    }

    pub(super) fn whole_piece(&self, src: CellSpan<'t>, field: impl Into<String>, message: impl Into<String>) -> SyntaxError {
        self.piece_shown(src, None, field, message)
    }

    pub(super) fn side_failure(&self, value: CellSpan<'t>, failure: cp::Failure, field: &str) -> SyntaxError {
        let phase = if field == "left" { Phase::Left } else { Phase::Right };
        if self.text(value).trim_start().starts_with(rs::CTX_PREFIX) {
            let message = format!("`{}` is not used in .rules (unsupported prefix; use the context block `{field} {{ … }}`)", rs::CTX_PREFIX);
            return self.at(value, message).in_phase(phase);
        }
        self.piece_shown(value, failure.range, field, failure.message).in_phase(phase)
    }

    pub(super) fn act_piece(&self, span: CellSpan<'t>, field: impl Into<String>, message: impl Into<String>) -> SyntaxError {
        self.whole_piece(span, field, message).in_phase(Phase::Act)
    }

    pub(super) fn text_piece(&self, cond: CellSpan<'t>, message: impl Into<String>) -> SyntaxError {
        self.whole_piece(cond, "text", message).in_phase(Phase::Text)
    }

    pub(super) fn head_line(&self, node: &'t RewriteRuleInput, message: impl Into<String>) -> SyntaxError {
        SyntaxError::new(self.names.file_name(SourceId(node.id.file)), node.id.line, (node.id.column, node.id.text.len()), message).in_phase(Phase::Row)
    }

    pub(super) fn block_piece(&self, kw: CellSpan<'t>, kind: CtxKind, message: impl Into<String>) -> SyntaxError {
        SyntaxError::new(self.names.file_name(kw.file()), kw.line(), (kw.column(), kw.len()), message).in_field(<&str>::from(kind)).in_phase(ctx_phase(kind))
    }

    pub(super) fn ctx_item_piece(&self, item: CellSpan<'t>, kind: CtxKind, range: Option<(usize, usize)>, message: impl Into<String>) -> SyntaxError {
        self.piece_shown(item, range, <&str>::from(kind), message).in_phase(ctx_phase(kind))
    }

    pub(super) fn slot_cell_error(&self, slot_lines: &[&'t RewriteSlotInput], overrides: &[Override], message: impl Into<String>) -> SyntaxError {
        let source = |k: usize| picked_source(override_at(overrides, format::AltSite::Slot(k)), CellSpan::from(&slot_lines[k].cond));
        let k = (0..slot_lines.len()).find(|&k| source(k).text().contains('%')).unwrap_or(0);
        let at = source(k);
        spot(self.names.file_name(at.file()), at.line(), at.column(), at.len(), message).in_field(format!("slot {k}")).in_phase(Phase::Parse)
    }

    pub(super) fn defer(&mut self, error: SyntaxError, quant: rs::Quant) -> rs::Slot<'s> {
        self.note(error);
        rs::Slot::new(quant, Vec::new())
    }

    pub(super) fn note(&mut self, error: SyntaxError) {
        keep_earlier_phase(&mut self.pending, error);
    }

    pub(super) fn span_piece(&self, span: CellSpan<'t>, field: &str, message: impl Into<String>) -> SyntaxError {
        spot(self.names.file_name(span.file()), span.line(), span.column(), span.len(), message).in_field(field)
    }
}

pub(super) fn keep_earlier_phase(kept: &mut Option<SyntaxError>, error: SyntaxError) {
    if kept.as_ref().is_none_or(|first| error.phase < first.phase) {
        *kept = Some(error);
    }
}
