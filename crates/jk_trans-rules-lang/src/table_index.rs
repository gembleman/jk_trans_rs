use std::collections::BTreeMap;

use jk_trans_rules_ir::store::Store;
use jk_trans_rules_ir::table_index_ir::{
    KeyBucketIR, KeySourceIR, RowIndexIR, SecondIndexIR, TableIndexIR, TextKey,
};
use jk_trans_rules_ir::table_ir::{
    AtomIR, CellIR, CellShape, ColumnRole, JoinMode, Key, KeyMode, Pat, PatMode, RowIR, SelectPolicy,
    StepIR, TableIR, TestIR,
};

pub const KEY_SOURCES: [KeySourceIR; 6] = [
    KeySourceIR::SurfaceRun,
    KeySourceIR::Token(TextKey::Surface),
    KeySourceIR::Token(TextKey::Lemma),
    KeySourceIR::FirstToken(TextKey::Surface),
    KeySourceIR::FirstToken(TextKey::Lemma),
    KeySourceIR::FactsLemma,
];

fn sources_of(shape: CellShape) -> Vec<KeySourceIR> {
    match shape {
        CellShape::TextKey(mode) => vec![KeySourceIR::Text(mode)],
        CellShape::Facts(_) => Vec::new(),
        _ => KEY_SOURCES.to_vec(),
    }
}

fn text_buckets<'a>(texts: &[&'a str], mode: KeyMode) -> Vec<&'a str> {
    let buckets: Option<Vec<&'a str>> = texts.iter().map(|text| mode.key_bucket(text)).collect();
    buckets.unwrap_or_default()
}

const UNIQUE_COLUMN: usize = 0;

pub struct SecondIndexPlan<'a> {
    pub key: TextKey,
    pub buckets: Vec<(&'a str, Vec<usize>)>,
}

pub struct RowIndexPlan<'a> {
    pub column: usize,
    pub source: KeySourceIR,
    pub buckets: Vec<(&'a str, Vec<usize>)>,
    pub always: Vec<usize>,
    pub second: Option<SecondIndexPlan<'a>>,
}

pub struct TableIndexPlan<'a> {
    pub rows: Option<RowIndexPlan<'a>>,
    pub unique: Vec<(&'a str, usize)>,
}

type Term<'a> = &'a [AtomIR<'a>];

fn term_patterns<'a>(term: Term<'a>, key: TextKey) -> Option<&'a [Pat<'a>]> {
    term.iter().find_map(|atom: &AtomIR<'a>| match atom.test {
        TestIR::Field { key: Key::Text(found), patterns }
            if !atom.negated
                && found == key
                && !patterns.is_empty()
                && patterns.iter().all(|pattern| matches!(pattern.mode, PatMode::Equal | PatMode::Exact)) =>
        {
            Some(patterns)
        }
        _ => None,
    })
}

fn term_keys<'a>(term: Term<'a>, key: TextKey) -> Vec<&'a str> {
    term_patterns(term, key).into_iter().flatten().map(|pattern| pattern.text).collect()
}

fn terms_keys<'a>(terms: &[Term<'a>], key: TextKey) -> Vec<&'a str> {
    let per_term: Vec<Vec<&'a str>> = terms.iter().map(|&term| term_keys(term, key)).collect();
    if per_term.iter().any(Vec::is_empty) { Vec::new() } else { per_term.concat() }
}

fn gates_first_token(step: &StepIR) -> bool {
    let until = step.join.is_some_and(|join| join.mode == JoinMode::Until);
    step.mark.is_none() && !until
}

fn window_terms<'a>(steps: &[StepIR<'a>]) -> Vec<Term<'a>> {
    let mut terms = Vec::new();
    for step in steps {
        if !gates_first_token(step) {
            return Vec::new();
        }
        terms.extend_from_slice(step.cond.terms);
        if step.token_required() {
            return terms;
        }
    }
    Vec::new()
}

fn first_terms<'a>(cell: &CellIR<'a>, source: KeySourceIR) -> Vec<Term<'a>> {
    match (cell, source) {
        (CellIR::Token(cond), KeySourceIR::Token(_)) => cond.terms.to_vec(),
        (CellIR::Sequence(positions), KeySourceIR::FirstToken(_)) => {
            positions.first().map(|position| position.cond.terms.to_vec()).unwrap_or_default()
        }
        (CellIR::Window(steps), KeySourceIR::FirstToken(_)) => window_terms(steps),
        (CellIR::Facts(cond), KeySourceIR::FactsLemma) => cond.terms.to_vec(),
        _ => Vec::new(),
    }
}

fn source_key(source: KeySourceIR) -> Option<TextKey> {
    match source {
        KeySourceIR::Token(key) | KeySourceIR::FirstToken(key) => Some(key),
        KeySourceIR::FactsLemma => Some(TextKey::Lemma),
        _ => None,
    }
}

fn cell_keys<'a>(cell: &CellIR<'a>, source: KeySourceIR) -> Vec<&'a str> {
    match (cell, source) {
        (CellIR::Surface(texts), KeySourceIR::SurfaceRun) => texts.to_vec(),
        (CellIR::Surface(texts), KeySourceIR::Text(mode)) => text_buckets(texts, mode),
        _ => match source_key(source) {
            Some(key) => terms_keys(&first_terms(cell, source), key),
            None => Vec::new(),
        },
    }
}

struct KeySplit<'a> {
    own: Vec<&'a str>,
    other: Vec<&'a str>,
}

fn split_keys<'a>(
    cell: &CellIR<'a>,
    source: KeySourceIR,
    other_key: TextKey,
) -> Option<KeySplit<'a>> {
    let own_key = source_key(source)?;
    let terms = first_terms(cell, source);
    if terms.is_empty() {
        return None;
    }
    let mut split = KeySplit { own: Vec::new(), other: Vec::new() };
    for term in terms {
        let own = term_keys(term, own_key);
        if !own.is_empty() {
            split.own.extend(own);
            continue;
        }
        let other = term_keys(term, other_key);
        if other.is_empty() {
            return None;
        }
        split.other.extend(other);
    }
    Some(split)
}

fn candidate_index<'a>(table: &TableIR<'a>, column: usize, source: KeySourceIR) -> RowIndexPlan<'a> {
    let mut keyed: BTreeMap<&'a str, Vec<usize>> = BTreeMap::new();
    let mut always = Vec::new();
    for (at, row) in table.rows.iter().enumerate() {
        let keys = cell_keys(&row.cells[column], source);
        if keys.is_empty() {
            always.push(at);
        } else {
            for key in keys {
                keyed.entry(key).or_default().push(at);
            }
        }
    }
    RowIndexPlan { column, source, buckets: keyed.into_iter().collect(), always, second: None }
}

fn companion_key(key: TextKey) -> Option<TextKey> {
    match key {
        TextKey::Surface => Some(TextKey::Lemma),
        TextKey::Lemma => Some(TextKey::Surface),
        _ => None,
    }
}

fn companion_of(source: KeySourceIR) -> Option<TextKey> {
    match source {
        KeySourceIR::Token(key) | KeySourceIR::FirstToken(key) => companion_key(key),
        _ => None,
    }
}

fn bucket_of<'b, 'a>(
    buckets: &'b mut Vec<(&'a str, Vec<usize>)>,
    text: &'a str,
) -> &'b mut Vec<usize> {
    let found = buckets.binary_search_by_key(&text, |bucket| bucket.0);
    let at = found.unwrap_or_else(|missing| {
        buckets.insert(missing, (text, Vec::new()));
        missing
    });
    &mut buckets[at].1
}

fn add_second_index<'a>(table: &TableIR<'a>, index: &mut RowIndexPlan<'a>) {
    let Some(key) = companion_of(index.source) else { return };
    let mut placed = Vec::new();
    let mut always = Vec::new();
    for &at in &index.always {
        match split_keys(&table.rows[at].cells[index.column], index.source, key) {
            Some(split) => placed.push((at, split)),
            None => always.push(at),
        }
    }
    let mut keyed: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (at, split) in &placed {
        for &text in &split.other {
            keyed.entry(text).or_default().push(*at);
        }
    }
    if keyed.is_empty() {
        return;
    }
    for (at, split) in &placed {
        for &text in &split.own {
            bucket_of(&mut index.buckets, text).push(*at);
        }
    }
    let mut buckets: Vec<(&str, Vec<usize>)> = keyed.into_iter().collect();
    buckets.iter_mut().for_each(|(_, rows)| rows.dedup());
    index.always = always;
    index.second = Some(SecondIndexPlan { key, buckets });
}

fn merge_always(index: &mut RowIndexPlan) {
    for (_, rows) in &mut index.buckets {
        rows.extend_from_slice(&index.always);
        rows.sort_unstable();
        rows.dedup();
    }
}

pub fn row_index_plan<'a>(table: &TableIR<'a>) -> Option<RowIndexPlan<'a>> {
    let mut best = None;
    let mut most_keyed = 0;
    for (column, definition) in table.columns.iter().enumerate() {
        if definition.role == ColumnRole::Require {
            continue;
        }
        for source in sources_of(definition.shape) {
            let index = candidate_index(table, column, source);
            let keyed = table.rows.len() - index.always.len();
            if keyed > most_keyed {
                most_keyed = keyed;
                best = Some(index);
            }
        }
    }
    let mut index = best?;
    add_second_index(table, &mut index);
    merge_always(&mut index);
    Some(index)
}

const DUPLICATE_UNIQUE_KEY: &str = "duplicate keys in a select unique table (claim_key must block this at the lowering step)";

fn unique_keys<'a>(table: &TableIR<'a>) -> Vec<(&'a str, usize)> {
    if table.policies != [SelectPolicy::Unique] {
        return Vec::new();
    }
    let mut index: BTreeMap<&'a str, usize> = BTreeMap::new();
    for (at, row) in table.rows.iter().enumerate() {
        let CellIR::Surface(keys) = row.cells[UNIQUE_COLUMN] else { unreachable!("a key cell of a unique table is Surface") };
        for key in keys.iter() {
            let previous = index.insert(*key, at);
            assert!(previous.is_none(), "{}: {DUPLICATE_UNIQUE_KEY}: {key}", table.id);
        }
    }
    index.into_iter().collect()
}

pub fn table_index_plan<'a>(table: &TableIR<'a>) -> TableIndexPlan<'a> {
    assert!(table.rows.len() <= usize::from(u16::MAX), "{}: too many rows to fit a u16 index", table.id);
    TableIndexPlan { rows: row_index_plan(table), unique: unique_keys(table) }
}

fn row_numbers<'a>(store: Store<'a>, rows: &[usize]) -> &'a [u16] {
    store.slice_from_iter(rows.iter().map(|&row| row as u16))
}

fn bucket_irs<'a>(buckets: &[(&'a str, Vec<usize>)]) -> (Vec<KeyBucketIR<'a>>, Vec<usize>) {
    let mut flat: Vec<usize> = Vec::new();
    let mut listed = Vec::with_capacity(buckets.len());
    for (key, rows) in buckets {
        listed.push(KeyBucketIR { key, start: flat.len() as u32, len: rows.len() as u32 });
        flat.extend_from_slice(rows);
    }
    (listed, flat)
}

fn second_index_of<'a>(store: Store<'a>, plan: &SecondIndexPlan<'a>) -> SecondIndexIR<'a> {
    let (buckets, flat) = bucket_irs(&plan.buckets);
    SecondIndexIR { key: plan.key, buckets: store.slice(&buckets), rows: row_numbers(store, &flat) }
}

fn row_index_of<'a>(store: Store<'a>, plan: &RowIndexPlan<'a>) -> RowIndexIR<'a> {
    let (buckets, flat) = bucket_irs(&plan.buckets);
    RowIndexIR {
        column: plan.column as u8,
        source: plan.source,
        buckets: store.slice(&buckets),
        rows: row_numbers(store, &flat),
        always: row_numbers(store, &plan.always),
        second: plan.second.as_ref().map(|second| second_index_of(store, second)),
    }
}

pub fn table_index_of<'a>(store: Store<'a>, plan: &TableIndexPlan<'a>) -> TableIndexIR<'a> {
    let unique = plan.unique.iter().map(|&(key, row)| (key, row as u16));
    TableIndexIR {
        rows: plan.rows.as_ref().map(|rows| row_index_of(store, rows)),
        unique: store.slice_from_iter(unique),
    }
}

fn surface_texts<'a, 'r>(row: &'r RowIR<'a>) -> impl Iterator<Item = &'a str> + 'r {
    row.cells.iter().flat_map(|cell| match cell {
        CellIR::Surface(texts) => texts.to_vec(),
        _ => Vec::new(),
    })
}

pub fn register_table_literals(tables: &[TableIR], register: &mut dyn FnMut(&str)) {
    for table in tables {
        let plan = table_index_plan(table);
        for (key, _) in plan.rows.iter().flat_map(|index| index.buckets.iter()) {
            register(key);
        }
        let second = plan.rows.iter().filter_map(|index| index.second.as_ref());
        for (key, _) in second.flat_map(|second| second.buckets.iter()) {
            register(key);
        }
        for (key, _) in &plan.unique {
            register(key);
        }
        for row in table.rows {
            for text in surface_texts(row) {
                register(text);
            }
        }
    }
}
