use std::collections::{HashMap, HashSet};
use std::hash::Hash;

pub fn covered_part<P, V: Eq + Hash>(parts: &[(P, Vec<V>)]) -> Option<&(P, Vec<V>)> {
    let mut owners: HashMap<&V, usize> = HashMap::new();
    for (_, values) in parts {
        for value in values.iter().collect::<HashSet<_>>() {
            *owners.entry(value).or_default() += 1;
        }
    }
    parts.iter().rev().find(|(_, values)| !values.is_empty() && values.iter().all(|value| owners[value] > 1))
}

pub fn repeated_message(value: &str) -> String {
    format!("`{value}`: the same value is already elsewhere in this list (write it once)")
}
