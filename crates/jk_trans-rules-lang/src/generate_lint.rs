use crate::diag::{Diagnostic, IdColumns};
use jk_trans_rules_ir::generate_ir::{Cond, FrameElem, FramesMatch, PayloadPat, Row, Subject, Table};
use jk_trans_rules_ir::generate_schema::{EnumValue, TypedFlag};

#[derive(Clone, Copy)]
pub(crate) enum Atom<'a> {
    Flag(TypedFlag, bool),
    Past(bool),
    Eq(Subject, EnumValue),
    Ne(Subject, EnumValue),
    Frames { param: u8, elems: &'a [FrameElem<'a>], exact: bool },
    Opaque,
}

fn push_cond<'a>(cond: &Cond<'a>, positive: bool, atoms: &mut Vec<Atom<'a>>) {
    match cond {
        Cond::Flag(flag) => atoms.push(Atom::Flag(*flag, positive)),
        Cond::Past => atoms.push(Atom::Past(positive)),
        Cond::Is { subject, value } if positive => atoms.push(Atom::Eq(*subject, *value)),
        Cond::Is { subject, value } => atoms.push(Atom::Ne(*subject, *value)),
        Cond::Starts { param, elems } if positive => atoms.push(Atom::Frames { param: *param, elems, exact: false }),
        Cond::Starts { .. }
        | Cond::NegatedPerfect
        | Cond::In { .. }
        | Cond::Bool(_)
        | Cond::Const(_)
        | Cond::TextIs { .. }
        | Cond::TextEnds { .. }
        | Cond::TextEndsClass { .. }
        | Cond::TextStarts { .. }
        | Cond::StemIs(_)
        | Cond::FoldedIs(_)
        | Cond::FixedTextIs { .. }
        | Cond::Or(_) => atoms.push(Atom::Opaque),
        Cond::Not(inner) => push_cond(inner, !positive, atoms),
        Cond::And(items) if positive => items.iter().for_each(|item| push_cond(item, true, atoms)),
        Cond::And(_) => atoms.push(Atom::Opaque),
    }
}

pub(crate) fn atoms_of<'a>(row: &Row<'a>) -> Vec<Atom<'a>> {
    let mut atoms = Vec::new();
    match row.frames {
        Some(FramesMatch { param, alts: [alt] }) => {
            atoms.push(Atom::Frames { param, elems: alt.elems, exact: alt.tail.is_none() })
        }
        Some(_) => atoms.push(Atom::Opaque),
        None => {}
    }
    for guard in row.guards {
        push_cond(guard, true, &mut atoms);
    }
    atoms
}

fn payload_within(inner: &PayloadPat, outer: &PayloadPat) -> bool {
    match (inner, outer) {
        (_, PayloadPat::Any) => true,
        (PayloadPat::Absent, PayloadPat::Absent) => true,
        (PayloadPat::Enum(inner), PayloadPat::Enum(outer)) => inner.iter().all(|value| outer.contains(value)),
        (PayloadPat::Str(inner), PayloadPat::Str(outer)) => inner.iter().all(|text| outer.contains(text)),
        _ => false,
    }
}

fn elem_within(inner: &FrameElem, outer: &FrameElem) -> bool {
    inner.tag == outer.tag
        && inner.payload.len() == outer.payload.len()
        && inner.payload.iter().zip(outer.payload).all(|(inner, outer)| payload_within(inner, outer))
}

pub(crate) fn frames_within(inner: (&[FrameElem], bool), outer: (&[FrameElem], bool)) -> bool {
    let ((inner_elems, inner_exact), (outer_elems, outer_exact)) = (inner, outer);
    let length_ok = if outer_exact {
        inner_exact && inner_elems.len() == outer_elems.len()
    } else {
        inner_elems.len() >= outer_elems.len()
    };
    length_ok && outer_elems.iter().zip(inner_elems).all(|(outer, inner)| elem_within(inner, outer))
}

pub(crate) fn implied(known: &[Atom], wanted: &Atom) -> bool {
    known.iter().any(|atom| match (atom, wanted) {
        (Atom::Flag(left, left_value), Atom::Flag(right, right_value)) => left == right && left_value == right_value,
        (Atom::Past(left), Atom::Past(right)) => left == right,
        (Atom::Eq(left, left_value), Atom::Eq(right, right_value)) => left == right && left_value == right_value,
        (Atom::Ne(left, left_value), Atom::Ne(right, right_value)) => left == right && left_value == right_value,
        (Atom::Eq(left, left_value), Atom::Ne(right, right_value)) => left == right && left_value != right_value,
        (
            Atom::Frames { param: left_param, elems: left, exact: left_exact },
            Atom::Frames { param: right_param, elems: right, exact: right_exact },
        ) => left_param == right_param && frames_within((left, *left_exact), (right, *right_exact)),
        _ => false,
    })
}

fn shadows(earlier: &Row, later: &Row) -> bool {
    let later_atoms = atoms_of(later);
    atoms_of(earlier).iter().all(|atom| implied(&later_atoms, atom))
}

pub fn lint(tables: &[Table], ids: &IdColumns) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    for table in tables {
        for (index, later) in table.rows.iter().enumerate() {
            if let Some(earlier) = table.rows[..index].iter().find(|earlier| shadows(earlier, later)) {
                diagnostics.push(Diagnostic::shadow_row("generate-shadow", ids.site(earlier.id, earlier.origin), ids.site(later.id, later.origin)));
            }
        }
    }
    diagnostics
}
