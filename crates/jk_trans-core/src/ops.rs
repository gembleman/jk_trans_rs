pub const CORE_OPS: [&str; 11] = [
    "NEG", "PERMIT", "OBLIGE", "PROHIBIT", "NEG_IMP", "POT", "PASS", "CAUS", "Q", "QUOTE_Q", "COND",
];

pub fn ops_count(notations: &str, name: &str) -> usize {
    notations
        .split(' ')
        .map(|notation| {
            let mut parts: Vec<&str> = notation.split('(').collect();
            parts.pop();
            parts.iter().filter(|part| **part == name).count()
        })
        .sum()
}
