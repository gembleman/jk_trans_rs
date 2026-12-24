use std::fmt;

const CONCAT_MARK: &str = " ++ ";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Var {
    Stem,
    Polarity,
    Time,
    Whole,
}

impl Var {
    pub fn word(self) -> &'static str {
        match self {
            Var::Stem => "$stem",
            Var::Polarity => "$polarity",
            Var::Time => "$time",
            Var::Whole => "x",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Term<'a> {
    Empty,
    Var(Var),
    Op(&'static str, &'a [Term<'a>]),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Lhs<'a> {
    Empty,
    Whole,
    Vars(&'a [Var]),
}

impl Lhs<'_> {
    pub fn binds(&self, var: Var) -> bool {
        match self {
            Lhs::Empty => false,
            Lhs::Whole => true,
            Lhs::Vars(vars) => vars.contains(&var) || (var == Var::Whole && vars.len() == 3),
        }
    }
}

pub struct Concat<'a, 'b>(pub &'b [Term<'a>]);

impl fmt::Display for Concat<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (at, term) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str(CONCAT_MARK)?;
            }
            write!(f, "{term}")?;
        }
        Ok(())
    }
}

impl fmt::Display for Term<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Term::Empty => f.write_str("e"),
            Term::Var(var) => f.write_str(var.word()),
            Term::Op(name, inner) => write!(f, "{name}({})", Concat(inner)),
        }
    }
}

impl fmt::Display for Lhs<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Lhs::Empty => f.write_str("e"),
            Lhs::Whole => f.write_str(Var::Whole.word()),
            Lhs::Vars(vars) => {
                let words: Vec<&str> = vars.iter().map(|var| var.word()).collect();
                f.write_str(&words.join(CONCAT_MARK))
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Decl<'a> {
    pub line: usize,
    pub group: &'a str,
    pub done: bool,
    pub lhs: Lhs<'a>,
    pub rhs: &'a [Term<'a>],
}

impl Decl<'_> {
    pub fn text(&self) -> String {
        format!("{} -> {}", self.lhs, Concat(self.rhs))
    }

    pub fn repeats(&self, other: &Decl) -> bool {
        self.group == other.group && self.done == other.done && self.lhs == other.lhs && self.rhs == other.rhs
    }

    pub fn expected(&self, stem: &[&'static str], polarity: &[&'static str], time: &[&'static str]) -> Vec<&'static str> {
        let mut out = Vec::new();
        eval(self.rhs, [stem, polarity, time], &mut out);
        out
    }

    pub fn matches(
        &self,
        stem: &[&'static str],
        polarity: &[&'static str],
        time: &[&'static str],
        after: &[&'static str],
    ) -> bool {
        self.expected(stem, polarity, time) == after
    }
}

fn eval(terms: &[Term], captures: [&[&'static str]; 3], out: &mut Vec<&'static str>) {
    for term in terms {
        match term {
            Term::Empty => {}
            Term::Var(Var::Stem) => out.extend_from_slice(captures[0]),
            Term::Var(Var::Polarity) => out.extend_from_slice(captures[1]),
            Term::Var(Var::Time) => out.extend_from_slice(captures[2]),
            Term::Var(Var::Whole) => captures.iter().for_each(|ops| out.extend_from_slice(ops)),
            Term::Op(name, inner) => {
                eval(inner, captures, out);
                out.push(name);
            }
        }
    }
}
