use crate::token::pos;
use std::cmp::Ordering;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use crate::control::VALUE_POS;
use crate::mecab::repair::is_de_wa_half;
use crate::nfkc::normalize_key;
use crate::quote_mark::{QuoteSites, SourceMark};
use crate::rewrite::{Rewrite, original_range};
use crate::semantic_class::{self, SemClass};
use crate::sense_choice::SensePrediction;
use crate::token::Token;

const HOST_CONTROL: &str = "#N";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NormalizedSpan {
    pub start: usize,
    pub end: usize,
}

impl NormalizedSpan {
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub const fn is_empty(&self) -> bool {
        self.start == self.end
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NormalizedToken {
    pub token: Token,
    pub source_range: Range<usize>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SourceJoin {
    Overlapping,
    Touching,
    Separated,
}

impl SourceJoin {
    pub fn between(previous_end: usize, next_start: usize) -> Self {
        match next_start.cmp(&previous_end) {
            Ordering::Less => Self::Overlapping,
            Ordering::Equal => Self::Touching,
            Ordering::Greater => Self::Separated,
        }
    }
}

impl NormalizedToken {
    pub fn touches(&self, next: &NormalizedToken) -> bool {
        SourceJoin::between(self.source_range.end, next.source_range.start) == SourceJoin::Touching
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NormalizeError {
    message: String,
}

impl NormalizeError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for NormalizeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(formatter)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NormalizedDocument {
    pub source: Arc<str>,
    pub tokens: Vec<NormalizedToken>,
    pub residuals: Vec<Range<usize>>,
    pub rewrites: Vec<Rewrite>,
    pub original: Option<Arc<str>>,
    pub quote_sites: QuoteSites,
    pub sense_predictions: Vec<SensePrediction>,
}

impl NormalizedDocument {
    pub fn try_new(
        source: &str,
        tokens: Vec<NormalizedToken>,
        residuals: Vec<Range<usize>>,
    ) -> Result<Self, String> {
        let document = Self {
            source: Arc::from(source),
            tokens,
            residuals,
            rewrites: Vec::new(),
            original: None,
            quote_sites: QuoteSites::default(),
            sense_predictions: Vec::new(),
        };
        document.validate().map_err(|error| error.to_string())?;
        Ok(document)
    }

    pub fn original_source(&self) -> &str {
        self.original.as_deref().unwrap_or(&self.source)
    }

    pub fn quote_marks(&self) -> Vec<SourceMark> {
        self.quote_sites.marks_of(&self.source)
    }

    pub fn original_tail_after(&self, analysis_end: usize) -> &str {
        let end = original_range(&self.rewrites, analysis_end..analysis_end).end;
        self.original_source().get(end..).unwrap_or_default()
    }

    pub fn written_slice(&self, range: Range<usize>) -> Option<&str> {
        self.original_source().get(original_range(&self.rewrites, range))
    }

    pub fn source_slice(&self, range: Range<usize>) -> Option<&str> {
        self.source.get(range)
    }

    pub fn collapse_controls(
        &mut self,
        controls: &[(Range<usize>, &'static str)],
    ) -> Result<(), String> {
        let mut tokens = Vec::with_capacity(self.tokens.len());
        let mut residuals = Vec::with_capacity(self.residuals.len());
        let mut token_cursor = 0;
        let mut residual_cursor = 0;
        for (range, pos) in controls {
            let inside = |start: usize, end: usize| range.start <= start && end <= range.end;
            let straddles = |start: usize, end: usize| {
                start < range.end && range.start < end && !inside(start, end)
            };
            if self
                .tokens
                .iter()
                .any(|token| straddles(token.source_range.start, token.source_range.end))
                || self
                    .residuals
                    .iter()
                    .any(|gap| straddles(gap.start, gap.end))
            {
                continue;
            }
            while let Some(token) = self.tokens.get(token_cursor)
                && token.source_range.end <= range.start
            {
                tokens.push(token.clone());
                token_cursor += 1;
            }
            while let Some(gap) = self.residuals.get(residual_cursor)
                && gap.end <= range.start
            {
                residuals.push(gap.clone());
                residual_cursor += 1;
            }
            while self
                .tokens
                .get(token_cursor)
                .is_some_and(|token| token.source_range.end <= range.end)
            {
                token_cursor += 1;
            }
            while self
                .residuals
                .get(residual_cursor)
                .is_some_and(|gap| gap.end <= range.end)
            {
                residual_cursor += 1;
            }
            let raw = self
                .source
                .get(range.clone())
                .ok_or_else(|| format!("control syntax range is not on a UTF-8 boundary: {range:?}"))?;
            tokens.push(NormalizedToken {
                token: Token::new(raw, pos, raw),
                source_range: range.clone(),
            });
        }
        tokens.extend(self.tokens[token_cursor..].iter().cloned());
        residuals.extend(self.residuals[residual_cursor..].iter().cloned());
        let backup = (std::mem::replace(&mut self.tokens, tokens), std::mem::replace(&mut self.residuals, residuals));
        if let Err(error) = self.validate() {
            (self.tokens, self.residuals) = backup;
            return Err(error.to_string());
        }
        Ok(())
    }

    pub fn mark_control_hosts(&mut self, controls: &[(Range<usize>, &'static str)]) {
        for (range, _) in controls {
            if self.source.get(range.clone()) != Some(HOST_CONTROL) {
                continue;
            }
            let is_control_token = |item: &NormalizedToken| item.source_range == *range;
            let Some(at) = self.tokens.iter().position(is_control_token) else {
                continue;
            };
            if self.is_nominal_host_at(at) {
                self.tokens[at].token = Token::new(HOST_CONTROL, VALUE_POS, HOST_CONTROL);
            }
        }
    }

    fn is_nominal_host_at(&self, control: usize) -> bool {
        let control_end = self.tokens[control].source_range.end;
        let touches_control = |item: &&NormalizedToken| item.source_range.start == control_end;
        let Some(next) = self.tokens.get(control + 1).filter(touches_control) else {
            return false;
        };
        let stutter = self
            .tokens
            .get(control + 2)
            .is_some_and(|after| after.token.surface.as_ref() == "、");
        let is_host_particle = next.token.is(pos::PARTICLE)
            && !stutter
            && semantic_class::has_sym(
                next.token.surface.sym(),
                SemClass::ControlHostParticleSurface,
            );
        let is_host_copula =
            next.token.is_da_or_desu_aux() && next.token.surface.starts_with(['で', 'だ']);
        is_host_particle || is_host_copula
    }

    fn validate(&self) -> Result<(), NormalizeError> {
        let mut next_byte = 0;
        for (index, token) in self.tokens.iter().enumerate() {
            let start = token.source_range.start;
            let end = token.source_range.end;
            if start < next_byte {
                return Err(NormalizeError::new(format!(
                    "token {index} byte range overlaps the previous token: previous end {next_byte}, current {start}..{end}"
                )));
            }
            if start >= end {
                return Err(NormalizeError::new(format!(
                    "token {index} byte range is empty: {start}..{end}"
                )));
            }
            let source_surface = self.source.get(start..end).ok_or_else(|| {
                NormalizeError::new(format!(
                    "token {index} byte range is not on a UTF-8 boundary: {start}..{end}"
                ))
            })?;
            let surface = token.token.surface.as_ref();
            if source_surface != surface
                && !is_de_wa_half(source_surface, surface)
                && normalize_key(source_surface) != normalize_key(surface)
            {
                return Err(NormalizeError::new(format!(
                    "token {index} surface differs from the source: {source_surface:?} != {:?}",
                    token.token.surface
                )));
            }
            next_byte = end;
        }
        let mut previous_gap_end = 0;
        for (index, gap) in self.residuals.iter().enumerate() {
            if gap.start >= gap.end {
                return Err(NormalizeError::new(format!(
                    "source gap {index} is empty: {}..{}",
                    gap.start, gap.end
                )));
            }
            if gap.start < previous_gap_end {
                return Err(NormalizeError::new(format!(
                    "source gap {index} overlaps the previous gap or is out of order: previous end {previous_gap_end}, current {}..{}",
                    gap.start, gap.end
                )));
            }
            previous_gap_end = gap.end;
            self.source.get(gap.clone()).ok_or_else(|| {
                NormalizeError::new(format!(
                    "source gap {index} is off a UTF-8 boundary or outside the source range: {}..{}",
                    gap.start, gap.end
                ))
            })?;
        }

        let mut next_byte = 0;
        let (mut token_cursor, mut residual_cursor) = (0, 0);
        loop {
            let token_range = self.tokens.get(token_cursor).map(|t| &t.source_range);
            let residual_range = self.residuals.get(residual_cursor);
            let range = match (token_range, residual_range) {
                (Some(token), Some(residual)) if residual.start < token.start => {
                    residual_cursor += 1;
                    residual
                }
                (Some(token), _) => {
                    token_cursor += 1;
                    token
                }
                (None, Some(residual)) => {
                    residual_cursor += 1;
                    residual
                }
                (None, None) => break,
            };
            if range.start != next_byte {
                let relation = if range.start < next_byte {
                    "overlap이 있습니다"
                } else {
                    "gap이 있습니다"
                };
                return Err(NormalizeError::new(format!(
                    "source ranges are not covered contiguously: previous end {next_byte}, current {}..{} ({relation})",
                    range.start, range.end
                )));
            }
            next_byte = range.end;
        }
        if next_byte != self.source.len() {
            return Err(NormalizeError::new(format!(
                "token and source residual ranges do not cover the whole source: {next_byte} != {}",
                self.source.len()
            )));
        }
        Ok(())
    }
}
