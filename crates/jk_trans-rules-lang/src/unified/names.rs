use heck::ToUpperCamelCase;

use crate::chain_rules::is_word;
use crate::uses::is_name_char;

const CHAIN_RULE_PREFIX: &str = "chain.";

pub fn is_declaration_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(is_name_char)
}

pub fn is_column_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && !name.ends_with('_')
        && !name.contains("__")
}

pub fn is_chain_rule_name(name: &str) -> bool {
    name.strip_prefix(CHAIN_RULE_PREFIX)
        .is_some_and(|word| word.starts_with(|c: char| c.is_ascii_lowercase()) && is_word(word))
}

pub fn chain_rule_name_message(name: &str) -> String {
    format!("a rule name is an [a-z0-9_] word starting with [a-z] after `chain.` (edit `rule` also accepts a RULE_ constant): {name}")
}

pub fn is_trace_label(label: &str) -> bool {
    label.starts_with(|c: char| c.is_ascii_uppercase()) && label.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn trace_label_message(label: &str) -> String {
    format!("a trace label is ASCII letters and digits starting with a capital: {label}")
}

pub fn camel_case(name: &str) -> String {
    name.to_upper_camel_case()
}
