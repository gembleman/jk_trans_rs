use crate::unified::chain_cond_parse::{NESTING_LIMIT, NESTING_MESSAGE};
use crate::unified::hir::Clause;

#[derive(Clone, Copy, strum::IntoStaticStr)]
pub(crate) enum Junction {
    #[strum(serialize = "||")]
    Or,
    #[strum(serialize = "&&")]
    And,
}

impl Junction {
    fn tighter(self) -> Option<Junction> {
        match self {
            Junction::Or => Some(Junction::And),
            Junction::And => None,
        }
    }
}

pub(crate) trait CondGrammar {
    type Node;
    type Error;

    fn eat_punct(&mut self, punct: &str) -> bool;
    fn expect_close(&mut self) -> Result<(), Self::Error>;
    fn operand(&mut self, depth: usize) -> Result<Self::Node, Self::Error>;
    fn join(&mut self, junction: Junction, items: Vec<Self::Node>) -> Self::Node;
    fn negate(&mut self, inner: Self::Node) -> Self::Node;
    fn nesting_exceeded(&mut self, message: &'static str) -> Self::Error;
}

pub(crate) fn parse_or<G: CondGrammar>(grammar: &mut G, depth: usize) -> Result<G::Node, G::Error> {
    parse_junction(grammar, Junction::Or, depth)
}

fn parse_junction<G: CondGrammar>(
    grammar: &mut G,
    junction: Junction,
    depth: usize,
) -> Result<G::Node, G::Error> {
    let mut items = vec![parse_member(grammar, junction, depth)?];
    while grammar.eat_punct(<&str>::from(junction)) {
        items.push(parse_member(grammar, junction, depth)?);
    }
    Ok(if items.len() == 1 { items.remove(0) } else { grammar.join(junction, items) })
}

fn parse_member<G: CondGrammar>(
    grammar: &mut G,
    junction: Junction,
    depth: usize,
) -> Result<G::Node, G::Error> {
    match junction.tighter() {
        Some(tighter) => parse_junction(grammar, tighter, depth),
        None => parse_not(grammar, depth),
    }
}

fn enter_level<G: CondGrammar>(grammar: &mut G, depth: usize) -> Result<usize, G::Error> {
    if depth >= NESTING_LIMIT {
        return Err(grammar.nesting_exceeded(NESTING_MESSAGE));
    }
    Ok(depth + 1)
}

fn parse_not<G: CondGrammar>(grammar: &mut G, depth: usize) -> Result<G::Node, G::Error> {
    if grammar.eat_punct("!") {
        let inner_depth = enter_level(grammar, depth)?;
        let inner = parse_not(grammar, inner_depth)?;
        return Ok(grammar.negate(inner));
    }
    if grammar.eat_punct("(") {
        let inner_depth = enter_level(grammar, depth)?;
        let inner = parse_junction(grammar, Junction::Or, inner_depth)?;
        grammar.expect_close()?;
        return Ok(inner);
    }
    grammar.operand(depth)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Guard {
    And(Vec<Guard>),
    Or(Vec<Guard>),
    Not(Box<Guard>),
    Atom(Clause),
}
