use std::borrow::Cow;

use super::shape_read;
use crate::transfer::rewrite_syntax::token_cond::{CharSlice, Operand};
use crate::transfer::rewrite_syntax::{Col, Filter, Place, TextPart};

#[derive(Debug)]
pub enum ReadExpr {
    Literal(&'static str),
    ActionSurface,
    ActionKana,
    Capture { place: Place, col: Col },
    Join { parts: Box<[TextPart]>, col: Col },
    Shape { input: Box<ReadExpr>, span: Option<CharSlice>, filters: Box<[Filter]> },
    Strip { input: Box<ReadExpr>, chars: &'static str },
    TrimEnd { input: Box<ReadExpr>, chars: &'static str },
    Concat(Box<[ReadExpr]>),
}

pub trait ReadBindings<'a> {
    fn action_surface(&self) -> &'a str {
        unreachable!("this read has no action target")
    }

    fn action_kana(&self) -> &'a str {
        unreachable!("this read has no action target")
    }

    fn capture(&self, _: Place, _: Col) -> Cow<'a, str> {
        unreachable!("this read has no capture")
    }

    fn token_field(&self, _: Col) -> Cow<'a, str> {
        unreachable!("this read has no condition token cell")
    }

    fn join(&self, _: &[TextPart], _: Col) -> Cow<'a, str> {
        unreachable!("this read has no text range")
    }
}

impl ReadExpr {
    pub fn text_join(parts: &[TextPart], col: Col, strip: &'static str, trim: &'static str) -> Self {
        let mut expr = Self::Join { parts: parts.into(), col };
        if !strip.is_empty() {
            expr = Self::Strip { input: Box::new(expr), chars: strip };
        }
        if !trim.is_empty() {
            expr = Self::TrimEnd { input: Box::new(expr), chars: trim };
        }
        expr
    }

    fn visit_leaves(&self, visit: &mut impl FnMut(&ReadExpr)) {
        match self {
            Self::Shape { input, .. } | Self::Strip { input, .. } | Self::TrimEnd { input, .. } => input.visit_leaves(visit),
            Self::Concat(parts) => parts.iter().for_each(|part| part.visit_leaves(visit)),
            leaf => visit(leaf),
        }
    }

    pub fn reads_kana(&self) -> bool {
        let mut found = false;
        self.visit_leaves(&mut |leaf| found |= matches!(leaf, Self::ActionKana));
        found
    }

    pub fn capture_places(&self, out: &mut Vec<Place>) {
        self.visit_leaves(&mut |leaf| {
            if let Self::Capture { place, .. } = leaf {
                out.push(*place);
            }
        });
    }
}

#[derive(Clone, Copy)]
pub enum ReadView<'e> {
    Expr(&'e ReadExpr),
    Operand(&'e Operand),
}

impl<'e> From<&'e ReadExpr> for ReadView<'e> {
    fn from(expr: &'e ReadExpr) -> Self {
        Self::Expr(expr)
    }
}

impl<'e> From<&'e Operand> for ReadView<'e> {
    fn from(operand: &'e Operand) -> Self {
        Self::Operand(operand)
    }
}

#[derive(Clone, Copy)]
pub enum ReadMeasure {
    Text,
    CharCount,
}

impl ReadMeasure {
    pub fn of(operand: &Operand) -> Self {
        if operand.len { Self::CharCount } else { Self::Text }
    }

    pub fn equal(self, left: &str, right: &str) -> bool {
        match self {
            Self::Text => left == right,
            Self::CharCount => left.chars().count() == right.chars().count(),
        }
    }
}

pub fn eval_read<'a, 'e, B: ReadBindings<'a> + ?Sized>(view: impl Into<ReadView<'e>>, bindings: &B) -> Cow<'a, str> {
    match view.into() {
        ReadView::Operand(operand) => {
            shape_read(bindings.token_field(operand.key), operand.span, &operand.filters)
        }
        ReadView::Expr(expr) => match expr {
            ReadExpr::Literal(text) => Cow::Borrowed(text),
            ReadExpr::ActionSurface => Cow::Borrowed(bindings.action_surface()),
            ReadExpr::ActionKana => Cow::Borrowed(bindings.action_kana()),
            ReadExpr::Capture { place, col } => bindings.capture(*place, *col),
            ReadExpr::Join { parts, col } => bindings.join(parts, *col),
            ReadExpr::Shape { input, span, filters } => shape_read(eval_read(&**input, bindings), *span, filters),
            ReadExpr::Strip { input, chars } => Cow::Owned(eval_read(&**input, bindings).chars().filter(|c| !chars.contains(*c)).collect()),
            ReadExpr::TrimEnd { input, chars } => match eval_read(&**input, bindings) {
                Cow::Borrowed(text) => Cow::Borrowed(text.trim_end_matches(|c| chars.contains(c))),
                Cow::Owned(mut text) => {
                    let kept = text.trim_end_matches(|c| chars.contains(c)).len();
                    text.truncate(kept);
                    Cow::Owned(text)
                }
            },
            ReadExpr::Concat(parts) => {
                let mut out = String::new();
                parts.iter().for_each(|part| push_read(&mut out, part, bindings));
                Cow::Owned(out)
            }
        },
    }
}

fn push_read<'a, B: ReadBindings<'a> + ?Sized>(out: &mut String, expr: &ReadExpr, bindings: &B) {
    match expr {
        ReadExpr::Concat(parts) => parts.iter().for_each(|part| push_read(out, part, bindings)),
        other => out.push_str(&eval_read(other, bindings)),
    }
}
