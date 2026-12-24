use jk_trans_rules_ir::fork_ir::{
    AfterTerm, ForkFault, LemmaTerm, SurfaceTerm, TokenCells, after_sequences, exempt_ops, negates, token_sequence,
};
use jk_trans_rules_ir::op_names::OP_NAMES;
use jk_trans_rules_ir::pos_classes::names_one_pos_class;

use super::declared::{Declared, Site};
use super::error::{Result, Span, UnifiedError};
use super::hir::{ForkDecl, ForkField};
use crate::rule_literals::{unnormalized_detail, unnormalized_error, unnormalized_headword_detail};

pub(super) const TRIGGER: &str = "trigger";
pub(super) const AFTER: &str = "after";
pub(super) const ALT: &str = "alt";
pub(super) const EXEMPT_OPS: &str = "exempt_ops";
pub(super) const BEFORE: &str = "before";
pub(super) const NEGATES: &str = "negates";

struct FieldText<'d> {
    fork: &'d str,
    field: &'d ForkField,
}

impl<'d> FieldText<'d> {
    fn span(&self, part: &str) -> Span {
        let at = part.as_ptr() as usize - self.field.value.as_ptr() as usize;
        Span { column: self.field.value_at.column + at, len: part.len().max(1), ..self.field.value_at }
    }

    fn error(&self, at: &str, message: &str) -> UnifiedError {
        UnifiedError::at(self.span(at), format!("fork {} ({}): {message}", self.fork, self.field.key))
    }

    fn read<T>(&self, parsed: std::result::Result<T, ForkFault<'d>>) -> Result<T> {
        parsed.map_err(|fault| self.error(fault.at, &fault.message))
    }

    fn normalized(&self, text: &str, detail: Option<String>) -> Result<()> {
        detail.map_or(Ok(()), |detail| Err(self.error(text, &unnormalized_error(&detail))))
    }

    fn tokens(&self) -> Result<Vec<TokenCells<'d>>> {
        self.read(token_sequence(&self.field.value))
    }

    fn check(&self, cells: &TokenCells<'d>, trigger_length: usize) -> Result<()> {
        if let Some(unknown) = cells.pos.alternatives.iter().find(|pos| !names_one_pos_class(pos)) {
            return Err(self.error(unknown, &format!("unknown part-of-speech class `{unknown}`")));
        }
        for term in &cells.surface.alternatives {
            let (SurfaceTerm::Whole(word) | SurfaceTerm::Suffix(word)) = term;
            self.normalized(word.at, unnormalized_detail(&word.text))?;
        }
        for term in &cells.lemma.alternatives {
            match term {
                LemmaTerm::Word(word) => self.normalized(word.at, unnormalized_headword_detail(&word.text))?,
                LemmaTerm::Trigger { index, .. } if *index < trigger_length => {}
                LemmaTerm::Trigger { at, .. } => {
                    let message = format!("`{at}` points to no trigger token (counted from 0, used only in the `{ALT}` cell)");
                    return Err(self.error(at, &message));
                }
            }
        }
        Ok(())
    }
}

pub(super) fn checked_classes(decl: &ForkDecl) -> Result<Vec<Declared<String>>> {
    let trigger_length = match decl.fields.iter().find(|field| field.key == TRIGGER) {
        Some(field) => FieldText { fork: &decl.name, field }.tokens()?.len(),
        None => 0,
    };
    let mut classes = Vec::new();
    for field in &decl.fields {
        let text = FieldText { fork: &decl.name, field };
        let cells = match field.key.as_str() {
            TRIGGER | BEFORE | ALT => text.tokens()?,
            AFTER => {
                let terms = text.read(after_sequences(&field.value))?.into_iter().flatten();
                terms
                    .filter_map(|term| match term {
                        AfterTerm::Token(cells) => Some(cells),
                        AfterTerm::LineEnd => None,
                    })
                    .collect()
            }
            EXEMPT_OPS => {
                if let Some(unknown) = text.read(exempt_ops(&field.value))?.into_iter().find(|name| !OP_NAMES.contains(name)) {
                    return Err(text.error(unknown, &format!("unknown operator `{unknown}`")));
                }
                Vec::new()
            }
            _ => {
                text.read(negates(&field.value))?;
                Vec::new()
            }
        };
        let known_triggers = if field.key == ALT { trigger_length } else { 0 };
        for token in &cells {
            text.check(token, known_triggers)?;
            classes.extend(token.sem_class.alternatives.iter().map(|name| Declared {
                def: (*name).to_string(),
                name: Site::at(text.span(name), name.len()),
                parts: Vec::new(),
            }));
        }
    }
    Ok(classes)
}
