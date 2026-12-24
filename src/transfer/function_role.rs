use crate::token::Token;
use crate::transfer::ir::Rel;
use crate::transfer::table_eval::columns::EnumIn;
use crate::transfer::table_eval::handle::Row;
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    FUNCTION_ROLE_PREDICATE_REF, FunctionRolePredicateRow, FunctionRolePredicateRowProbe,
};
use jk_trans_rules_ir::table_ir::fixed::PredicateRole as Role;

pub(crate) struct ConnectiveRun {
    pub relation: Rel,
    pub length: usize,
}

type RoleRow = Row<FunctionRolePredicateRow>;

fn role_row(token: &Token, previous: Role, host: Option<&Token>) -> Option<RoleRow> {
    let probe = FunctionRolePredicateRowProbe {
        token: Some(Some(token)),
        follows: Some(EnumIn::Value(previous)),
        host: host.map(Some),
    };
    table_eval::matching(FUNCTION_ROLE_PREDICATE_REF, &probe)
        .find(|row| !previous.is_extended() || row.out().is_extended())
}

pub(crate) fn role_after(token: &Token, previous: Role, host: Option<&Token>) -> Option<Role> {
    Some(role_row(token, previous, host)?.out())
}

fn relation_of(role: Role, terminal: bool) -> Option<Rel> {
    match role {
        Role::Contrast if terminal => Some(Rel::Background),
        Role::Contrast => Some(Rel::Concessive),
        Role::Reason => Some(Rel::Reason),
        Role::Listing => Some(Rel::And),
        Role::Cond => Some(Rel::Condition),
        Role::While => Some(Rel::While),
        Role::Even | Role::Also => Some(Rel::Even),
        _ => None,
    }
}

pub(crate) fn connective_run(
    tail: &[Token],
    host: &Token,
    terminal: bool,
) -> Option<ConnectiveRun> {
    let mut previous = Role::Start;
    let mut found = None;
    for (offset, token) in tail.iter().enumerate() {
        let Some(role) = role_after(token, previous, (offset == 0).then_some(host)) else { break };
        if !role.connects() {
            break;
        }
        previous = role;
        found = relation_of(role, terminal)
            .map(|relation| ConnectiveRun { relation, length: offset + 1 });
    }
    found
}
