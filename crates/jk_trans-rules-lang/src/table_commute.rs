use crate::table_emit;
use crate::table_lint::{host_order_column, section_position, conjunction_contradictory};
use jk_trans_rules_ir::table_ir::{CellIR, CellShape, ColumnRole, CondIR, RowIR, SelectPolicy, TableIR};
use std::cmp::Ordering;
use std::collections::{HashMap, VecDeque};

const EXACT_ENUM_INPUTS: [(&str, &[&str]); 3] = [
    ("construction_merge", &["slot", "start"]),
    ("construction_frame", &["slot", "host"]),
    ("fixed_phrase", &["run"]),
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProofKind {
    Enum,
    Token,
    Window,
    Policy,
}

const PROOF_KINDS: usize = 4;

impl ProofKind {
    fn label(self) -> &'static str {
        match self {
            ProofKind::Enum => "enum",
            ProofKind::Token => "token",
            ProofKind::Window => "window",
            ProofKind::Policy => "policy",
        }
    }
}

struct Proof {
    kind: ProofKind,
    detail: String,
}

#[derive(Default)]
pub struct Totals {
    pub moved: usize,
    pub proven: [usize; PROOF_KINDS],
    pub unknown: usize,
    pub changed: usize,
}

impl Totals {
    pub fn is_clean(&self) -> bool {
        self.unknown == 0 && self.changed == 0
    }

    fn add(&mut self, other: &Totals) {
        self.moved += other.moved;
        self.unknown += other.unknown;
        self.changed += other.changed;
        for (total, found) in self.proven.iter_mut().zip(other.proven) {
            *total += found;
        }
    }

    fn proven_count(&self) -> usize {
        self.proven.iter().sum()
    }

    fn proven_text(&self) -> String {
        let kinds = [ProofKind::Enum, ProofKind::Token, ProofKind::Window, ProofKind::Policy];
        let parts: Vec<String> =
            kinds.iter().map(|kind| format!("{}={}", kind.label(), self.proven[*kind as usize])).collect();
        parts.join(" ")
    }

    pub fn line(&self, tables: usize) -> String {
        format!(
            "total\ttables={tables}\tmoved={}\tproven={} ({})\tunknown={}\tchanged={}",
            self.moved,
            self.proven_count(),
            self.proven_text(),
            self.unknown,
            self.changed
        )
    }
}

fn site(row: &RowIR) -> String {
    format!("{} {}:{}", row.id, row.origin.file.replace('\\', "/"), row.origin.line)
}

fn conds_disjoint(left: &CondIR, right: &CondIR) -> bool {
    conjunction_contradictory(&[*left, *right])
}

fn leading_conds<'a>(cell: &CellIR<'a>) -> Option<Vec<CondIR<'a>>> {
    match cell {
        CellIR::Sequence(positions) => Some(positions.iter().map(|position| position.cond).collect()),
        CellIR::Window(steps) => {
            let mut conds = Vec::new();
            for step in steps.iter() {
                if step.peek {
                    break;
                }
                if step.mark.is_some() {
                    continue;
                }
                if step.join.is_some() || step.min == 0 {
                    break;
                }
                if step.min == step.max {
                    conds.extend(std::iter::repeat_n(step.cond, usize::from(step.min)));
                    continue;
                }
                conds.push(step.cond);
                break;
            }
            Some(conds)
        }
        _ => None,
    }
}

fn fixed_width(cell: &CellIR) -> Option<usize> {
    match cell {
        CellIR::Sequence(positions) => Some(positions.len()),
        CellIR::Window(steps) => steps.iter().try_fold(0usize, |width, step| match (step.peek, step.mark) {
            (true, _) => None,
            (false, Some(_)) => Some(width),
            (false, None) if step.min == step.max && step.join.is_none() => Some(width + usize::from(step.max)),
            (false, None) => None,
        }),
        _ => None,
    }
}

fn is_token_run(shape: CellShape) -> bool {
    matches!(shape, CellShape::PrefixTokens | CellShape::Tokens | CellShape::WholeTokens)
}

fn exact_enum_input(table: &TableIR, index: usize) -> bool {
    let name = table.columns[index].name;
    host_order_column(table) != Some(index)
        && EXACT_ENUM_INPUTS.iter().any(|(id, columns)| *id == table.id && columns.contains(&name))
}

fn run_proof(shape: CellShape, left: &CellIR, right: &CellIR) -> Option<String> {
    if let (CellShape::WholeTokens, CellIR::Sequence(first), CellIR::Sequence(second)) = (shape, left, right)
        && first.len() != second.len()
    {
        return Some("length".to_string());
    }
    let (first, second) = (leading_conds(left)?, leading_conds(right)?);
    first.iter().zip(&second).position(|(a, b)| conds_disjoint(a, b)).map(|position| position.to_string())
}

fn column_proof(table: &TableIR, index: usize, first: &RowIR, second: &RowIR) -> Option<Proof> {
    let column = &table.columns[index];
    let (left, right) = (&first.cells[index], &second.cells[index]);
    let proof = |kind, detail: String| Some(Proof { kind, detail });
    match (column.shape, left, right) {
        (CellShape::Enum(_), CellIR::Enum(a), CellIR::Enum(b))
            if exact_enum_input(table, index) && a.iter().all(|value| !b.contains(value)) =>
        {
            proof(ProofKind::Enum, column.name.to_string())
        }
        (CellShape::Token, CellIR::Token(a), CellIR::Token(b)) | (CellShape::Facts(_), CellIR::Facts(a), CellIR::Facts(b))
            if conds_disjoint(a, b) =>
        {
            proof(ProofKind::Token, column.name.to_string())
        }
        (shape, _, _) if is_token_run(shape) => {
            run_proof(shape, left, right).and_then(|at| proof(ProofKind::Window, format!("{}[{at}]", column.name)))
        }
        _ => None,
    }
}

fn policy_proof(table: &TableIR, first: &RowIR, second: &RowIR) -> Option<Proof> {
    for policy in table.policies {
        match policy {
            SelectPolicy::GroupOrder | SelectPolicy::FileOrder | SelectPolicy::Unique => return None,
            SelectPolicy::HostOrder { .. } => {}
            SelectPolicy::Sections { order } => {
                if section_position(first, order) != section_position(second, order) {
                    return Some(Proof { kind: ProofKind::Policy, detail: "sections".to_string() });
                }
            }
            SelectPolicy::LongestTokens { column } => {
                let at = usize::from(*column);
                if let (Some(a), Some(b)) = (fixed_width(&first.cells[at]), fixed_width(&second.cells[at]))
                    && a != b
                {
                    return Some(Proof { kind: ProofKind::Policy, detail: format!("longest {a}!={b}") });
                }
            }
        }
    }
    None
}

fn commute(table: &TableIR, first: &RowIR, second: &RowIR) -> Option<Proof> {
    let selecting = |index: &usize| table.columns[*index].role != ColumnRole::Require;
    policy_proof(table, first, second).or_else(|| {
        (0..table.columns.len()).filter(selecting).find_map(|index| column_proof(table, index, first, second))
    })
}

fn consults_group(table: &TableIR) -> bool {
    table
        .policies
        .iter()
        .take_while(|policy| !matches!(policy, SelectPolicy::FileOrder | SelectPolicy::Unique))
        .any(|policy| matches!(policy, SelectPolicy::GroupOrder))
}

fn order_key(by_group: bool, earlier: (&RowIR, usize), later: (&RowIR, usize)) -> (Ordering, Ordering) {
    let group = if by_group { earlier.0.group.cmp(&later.0.group) } else { Ordering::Equal };
    (group, earlier.1.cmp(&later.1))
}

fn pair_base_positions(base: &TableIR, current: &TableIR, changed: &mut dyn FnMut(&str)) -> (Vec<usize>, usize) {
    let base_content: Vec<String> = base.rows.iter().map(table_emit::row_content).collect();
    let mut pool: HashMap<&str, VecDeque<usize>> = HashMap::new();
    for (at, content) in base_content.iter().enumerate() {
        pool.entry(content.as_str()).or_default().push_back(at);
    }
    let mut positions = Vec::new();
    let mut unmatched = 0;
    for row in current.rows {
        let content = table_emit::row_content(row);
        match pool.get_mut(content.as_str()).and_then(VecDeque::pop_front) {
            Some(at) => positions.push(at),
            None => {
                unmatched += 1;
                changed(&format!("changed\t{}\tadded\t{}", current.id, site(row)));
            }
        }
    }
    let mut removed: Vec<usize> = pool.into_values().flatten().collect();
    removed.sort_unstable();
    for at in &removed {
        changed(&format!("changed\t{}\tremoved\t{}", base.id, site(&base.rows[*at])));
    }
    (positions, unmatched + removed.len())
}

fn compare_rows(base: &TableIR, current: &TableIR, base_at: &[usize], emit: &mut dyn FnMut(&str)) -> Totals {
    let mut totals = Totals::default();
    if current.policies.contains(&SelectPolicy::Unique) {
        return totals;
    }
    let by_group = consults_group(current);
    for (first_at, first) in current.rows.iter().enumerate() {
        for (offset, second) in current.rows[first_at + 1..].iter().enumerate() {
            let second_at = first_at + 1 + offset;
            let now = order_key(by_group, (first, first_at), (second, second_at));
            let before = order_key(
                by_group,
                (&base.rows[base_at[first_at]], base_at[first_at]),
                (&base.rows[base_at[second_at]], base_at[second_at]),
            );
            if now == before {
                continue;
            }
            totals.moved += 1;
            match commute(current, first, second) {
                Some(proof) => {
                    totals.proven[proof.kind as usize] += 1;
                    let text = format!(
                        "proven\t{}\t{}\t{}\t{}\t{}",
                        current.id,
                        site(first),
                        site(second),
                        proof.kind.label(),
                        proof.detail
                    );
                    emit(&text);
                }
                None => {
                    totals.unknown += 1;
                    emit(&format!("unknown\t{}\t{}\t{}", current.id, site(first), site(second)));
                }
            }
        }
    }
    totals
}

fn compare_table(base: &TableIR, current: &TableIR, emit: &mut dyn FnMut(&str)) -> Totals {
    if table_emit::header_content(base) != table_emit::header_content(current) {
        emit(&format!("changed\t{}\theader\t{}:{}", current.id, current.origin.file, current.origin.line));
        return Totals { changed: 1, ..Totals::default() };
    }
    let (base_at, unmatched) = pair_base_positions(base, current, emit);
    if unmatched > 0 {
        return Totals { changed: unmatched, ..Totals::default() };
    }
    let totals = compare_rows(base, current, &base_at, emit);
    if totals.moved > 0 {
        emit(&format!(
            "table\t{}\tmoved={}\tproven={} ({})\tunknown={}",
            current.id,
            totals.moved,
            totals.proven_count(),
            totals.proven_text(),
            totals.unknown
        ));
    }
    totals
}

pub fn compare(base: &[TableIR], current: &[TableIR], emit: &mut dyn FnMut(&str)) -> (Totals, usize) {
    let base_by_id: HashMap<&str, &TableIR> = base.iter().map(|table| (table.id, table)).collect();
    let mut totals = Totals::default();
    for table in current {
        match base_by_id.get(table.id) {
            Some(before) => totals.add(&compare_table(before, table, emit)),
            None => {
                emit(&format!("changed\t{}\ttable added\t{}:{}", table.id, table.origin.file, table.origin.line));
                totals.changed += 1;
            }
        }
    }
    let current_ids: Vec<&str> = current.iter().map(|table| table.id).collect();
    for table in base.iter().filter(|table| !current_ids.contains(&table.id)) {
        emit(&format!("changed\t{}\ttable removed\t{}:{}", table.id, table.origin.file, table.origin.line));
        totals.changed += 1;
    }
    (totals, current.len())
}
