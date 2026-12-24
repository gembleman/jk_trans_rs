use super::chain_hir::{ApplyCall, ApplyEdit, ChainSpan, ColumnSpan, DoneCall, TraceArg, WithArg};
use super::chain_stmt_hir::Word;
use super::error::{Result, Span, UnifiedError};
use super::names::{chain_rule_name_message, is_chain_rule_name, is_trace_label, trace_label_message};
use crate::syntax::split_words_out;

const PLAIN_INFLECTION: &str = "plain";
const TRACE_KEY: &str = "trace";
const TRACE_OMITTED: &str = "none";
const TRACE_WORD_MESSAGE: &str = "trace=label is a single word without spaces";
const TRACE_SHAPE_MESSAGE: &str = "must have the form trace=(start, end) or trace=(start, end, label)";
const RULE_WORD_MESSAGE: &str = "rule takes one value without spaces, only once";

pub(super) enum RawValue {
    Word(Word),
    Tuple(Vec<Word>),
}

impl RawValue {
    fn words(&self) -> Vec<Word> {
        match self {
            RawValue::Word(word) => split_words_out(&word.text)
                .into_iter()
                .map(|(offset, text)| Word {
                    text: text.to_string(),
                    span: ColumnSpan {
                        column: word.span.column + offset,
                        len: text.len(),
                    },
                })
                .collect(),
            RawValue::Tuple(parts) => parts.clone(),
        }
    }

    fn single(&self) -> Option<&Word> {
        let word = match self {
            RawValue::Word(word) => word,
            RawValue::Tuple(parts) => match parts.as_slice() {
                [word] => word,
                _ => return None,
            },
        };
        is_single_word(&word.text).then_some(word)
    }

    fn is_empty(&self) -> bool {
        match self {
            RawValue::Word(word) => word.text.is_empty(),
            RawValue::Tuple(parts) => parts.iter().all(|part| part.text.is_empty()),
        }
    }
}

pub(super) struct RawArg {
    pub key: Word,
    pub value: RawValue,
}

pub(super) struct RawCall {
    pub first: Word,
    pub args: Vec<RawArg>,
}

fn arg_error(span: ChainSpan, arg: &RawArg, message: impl Into<String>) -> UnifiedError {
    let key = Span { line: span.line, column: arg.key.span.column, len: arg.key.span.len };
    UnifiedError::at(key, message)
}

fn set_once<T>(
    span: ChainSpan,
    arg: &RawArg,
    slot: &mut Option<T>,
    value: T,
) -> Result<()> {
    match slot.replace(value) {
        Some(_) => Err(arg_error(
            span,
            arg,
            format!("argument `{}` appears twice", arg.key.text),
        )),
        None => Ok(()),
    }
}

fn is_single_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace)
}

fn single_word(span: ChainSpan, arg: &RawArg, message: &str) -> Result<Word> {
    match arg.value.single() {
        Some(word) => Ok(word.clone()),
        None => Err(arg_error(span, arg, message)),
    }
}

fn word_error(span: ChainSpan, word: &Word, message: String) -> UnifiedError {
    let at = Span { line: span.line, column: word.span.column, len: word.span.len };
    UnifiedError::at(at, message)
}

fn checked_label(span: ChainSpan, label: Word) -> Result<Word> {
    match is_trace_label(&label.text) {
        true => Ok(label),
        false => Err(word_error(span, &label, trace_label_message(&label.text))),
    }
}

fn is_plain_inflection(arg: &RawArg) -> bool {
    arg.value.words().iter().map(|word| word.text.as_str()).eq([PLAIN_INFLECTION])
}

fn trace_arg(span: ChainSpan, arg: &RawArg) -> Result<TraceArg> {
    match &arg.value {
        RawValue::Word(word) if word.text == TRACE_OMITTED => Ok(TraceArg::Omitted),
        RawValue::Word(_) => {
            let word = single_word(span, arg, TRACE_WORD_MESSAGE)?;
            Ok(TraceArg::Name(checked_label(span, word)?))
        }
        RawValue::Tuple(parts) => match parts.as_slice() {
            [start, end] => Ok(TraceArg::Span(start.clone(), end.clone())),
            [start, end, label] if is_single_word(&label.text) => {
                Ok(TraceArg::Full(start.clone(), end.clone(), checked_label(span, label.clone())?))
            }
            [_, _, _] => Err(arg_error(span, arg, TRACE_WORD_MESSAGE)),
            _ => Err(arg_error(span, arg, TRACE_SHAPE_MESSAGE)),
        },
    }
}

pub(super) fn done_from_raw(span: ChainSpan, raw: RawCall) -> Result<DoneCall> {
    if raw.first.text.is_empty() {
        return Err(UnifiedError::at(span, "the first argument of done (stem expression) is missing"));
    }
    let mut call = DoneCall {
        span,
        stem: raw.first,
        plain: None,
        ending: None,
        rule: None,
        withs: Vec::new(),
        trace: None,
    };
    for arg in &raw.args {
        match arg.key.text.as_str() {
            "ending" => set_once(span, arg, &mut call.ending, arg.value.words())?,
            "as" => {
                let rule = single_word(span, arg, RULE_WORD_MESSAGE)?;
                if !is_chain_rule_name(&rule.text) {
                    return Err(word_error(span, &rule, chain_rule_name_message(&rule.text)));
                }
                set_once(span, arg, &mut call.rule, rule)?;
            }
            "with" => call.withs.push(WithArg { key: arg.key.clone(), value: arg.value.words() }),
            "inflection" if is_plain_inflection(arg) => {
                set_once(span, arg, &mut call.plain, arg.key.clone())?;
            }
            "inflection" => {
                return Err(arg_error(span, arg, "the only done argument is `inflection=plain`"));
            }
            TRACE_KEY if call.trace.is_some() => {
                return Err(arg_error(span, arg, "done argument `trace` appears twice"));
            }
            TRACE_KEY => call.trace = Some(trace_arg(span, arg)?),
            other => {
                let message =
                    format!("unknown done argument `{other}` (ending|as|with|inflection|trace)");
                return Err(arg_error(span, arg, message));
            }
        }
    }
    Ok(call)
}

pub(super) fn apply_from_raw(span: ChainSpan, raw: RawCall) -> Result<ApplyCall> {
    if raw.first.text.is_empty() {
        return Err(UnifiedError::at(span, "the first argument of apply (consumed length) is missing"));
    }
    let mut edits = Vec::new();
    let mut label = None;
    for arg in &raw.args {
        if arg.value.is_empty() {
            return Err(arg_error(
                span,
                arg,
                format!("an apply argument is `key=value`: {}", arg.key.text),
            ));
        }
        if arg.key.text != TRACE_KEY {
            edits.push(ApplyEdit {
                key: arg.key.clone(),
                value: arg.value.words(),
            });
        } else {
            let word = single_word(span, arg, TRACE_WORD_MESSAGE)?;
            set_once(span, arg, &mut label, checked_label(span, word)?)?;
        }
    }
    let Some(label) = label else {
        return Err(UnifiedError::at(span, "apply has no `trace=label`"));
    };
    Ok(ApplyCall {
        span,
        consumed: raw.first,
        edits,
        label,
    })
}
