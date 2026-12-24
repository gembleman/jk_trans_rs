use std::collections::{HashMap, HashSet};

use jk_trans_rules_ir::store::Store;

use crate::anchor::RuleAnchor;
use crate::cond_ast::{CondExpr, Diag};
use crate::cond_grammar;
use crate::cond_parse::{Lookup, Names, SINGLE_TERM_MESSAGE, dnf_of_alts};
use crate::cond_profile::Profile;
use crate::cst::SourceSpan;
use crate::rewrite_syntax::token_cond;
use crate::rewrite_syntax::{Col, Cond, Filter, Key, Kind, Mark, PatMode, Place, Quant, SCAN_ANCHOR, Slot};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum FieldSpec<'a> {
    Keep,
    Set(&'a str),
    ByForm { prefix: &'a str, yes: &'a str, no: &'a str },
    Ref(i32, Col),
    RefGodan(i32),
    RefRow(i32, Col),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Piece<'a> {
    Lit(&'a str),
    Surface,
    Kana,
    Ref(Place, Col, Option<token_cond::CharSlice>, &'a [Filter]),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RefUse {
    pub(crate) place: Place,
    pub(crate) col: Col,
    pub(crate) text: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Text<'a> {
    Keep,
    Lit(&'a str),
    Tpl(&'a [Piece<'a>]),
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditSpec<'a> {
    pub(crate) surface: Text<'a>,
    pub(crate) pos: FieldSpec<'a>,
    pub(crate) lemma: Text<'a>,
    pub(crate) conj_type: FieldSpec<'a>,
    pub(crate) form: FieldSpec<'a>,
    pub(crate) kana: Text<'a>,
    pub(crate) reading: Option<&'a str>,
    pub(crate) fresh: Option<&'a str>,
    pub(crate) inherit: bool,
    pub(crate) no_orth: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActSpec<'a> {
    Keep,
    Blank { moved: bool, from: Option<i32> },
    Edit(Box<EditSpec<'a>>),
    Copy { relative: i32, edit: Option<Box<EditSpec<'a>>> },
    Merge { last: usize, base: Option<i32>, edit: Box<EditSpec<'a>> },
    Split { last: usize, pieces: Vec<EditSpec<'a>> },
}

impl EditSpec<'_> {
    fn refs(&self, out: &mut Vec<RefUse>) {
        for text in [self.surface, self.lemma, self.kana] {
            if let Text::Tpl(pieces) = text {
                out.extend(pieces.iter().filter_map(|piece| if let Piece::Ref(place, col, _, _) = piece { Some(RefUse { place: *place, col: *col, text: true }) } else { None }));
            }
        }
        for field in [self.pos, self.conj_type, self.form] {
            match field {
                FieldSpec::Ref(relative, col) => out.push(RefUse { place: Place::Slot(relative), col, text: false }),
                FieldSpec::RefGodan(relative) => out.push(RefUse { place: Place::Slot(relative), col: Col::ConjType, text: false }),
                FieldSpec::RefRow(relative, col) => out.push(RefUse { place: Place::Slot(relative), col, text: false }),
                FieldSpec::Keep | FieldSpec::Set(_) | FieldSpec::ByForm { .. } => {}
            }
        }
    }
}

impl ActSpec<'_> {
    pub(crate) fn refs(&self) -> Vec<RefUse> {
        let strict = |relative: i32| RefUse { place: Place::Slot(relative), col: Col::Surface, text: false };
        let mut out = Vec::new();
        match self {
            Self::Keep => {}
            Self::Blank { from, .. } => out.extend(from.map(strict)),
            Self::Edit(edit) => edit.refs(&mut out),
            Self::Merge { base, edit, .. } => {
                out.extend(base.map(strict));
                edit.refs(&mut out);
            }
            Self::Copy { relative, edit } => {
                out.push(strict(*relative));
                if let Some(edit) = edit {
                    edit.refs(&mut out);
                }
            }
            Self::Split { pieces, .. } => pieces.iter().for_each(|piece| piece.refs(&mut out)),
        }
        out
    }
}

#[derive(Clone)]
pub(crate) struct Failure {
    pub(crate) message: String,
    pub(crate) range: Option<(usize, usize)>,
}

pub(crate) type Parsed<T> = Result<T, Failure>;

fn bad<T>(message: &str) -> Parsed<T> {
    Err(Failure { message: message.to_string(), range: None })
}

fn range_in(line: &str, piece: &str) -> Option<(usize, usize)> {
    let start = (piece.as_ptr() as usize).checked_sub(line.as_ptr() as usize)?;
    (start + piece.len() <= line.len()).then_some((start, piece.len()))
}

fn bad_at<T>(message: &str, line: &str, piece: &str) -> Parsed<T> {
    bad(message).map_err(|failure| failure.within(line, piece))
}

impl Failure {
    pub(crate) fn shifted(self, base: usize) -> Self {
        Failure { range: self.range.map(|(start, len)| (start + base, len)), ..self }
    }

    fn within(mut self, line: &str, piece: &str) -> Self {
        if self.range.is_none() {
            self.range = range_in(line, piece);
        }
        self
    }
}

pub struct Lists<'a> {
    words: HashMap<&'a str, Vec<&'a str>>,
    conds: HashMap<&'a str, Vec<Vec<Cond<'a>>>>,
    patterns: HashMap<&'a str, Vec<Slot<'a>>>,
    classes: HashSet<String>,
    guards: HashSet<String>,
}

impl<'a> Names<'a> for Lists<'a> {
    fn words(&self, name: &str) -> Option<Vec<&'a str>> {
        self.words.get(name).cloned()
    }
    fn cond(&self, name: &str) -> Option<&Vec<Vec<Cond<'a>>>> {
        self.conds.get(name)
    }
    fn is_pattern(&self, name: &str) -> bool {
        self.patterns.contains_key(name)
    }
    fn is_class(&self, name: &str) -> bool {
        self.classes.contains(name)
    }
    fn extern_guard(&self, name: &str) -> bool {
        self.guards.contains(name)
    }
}

impl<'a> Lists<'a> {
    pub(crate) fn from_parts(
        words: HashMap<&'a str, Vec<&'a str>>,
        conds: HashMap<&'a str, Vec<Vec<Cond<'a>>>>,
        patterns: HashMap<&'a str, Vec<Slot<'a>>>,
        classes: HashSet<String>,
    ) -> Self {
        Lists { words, conds, patterns, classes, guards: HashSet::new() }
    }
    pub(crate) fn with_guards(mut self, guards: &[String]) -> Self {
        self.guards = guards.iter().cloned().collect();
        self
    }
    pub(crate) fn pattern_slots(&self, name: &str) -> Option<&[Slot<'a>]> {
        self.patterns.get(name).map(Vec::as_slice)
    }
}

pub(crate) const NO_TEST: &str = "-";

pub(crate) struct Test {
    expr: CondExpr,
    lead: usize,
    len: usize,
}

fn placed(lead: usize, span: SourceSpan) -> (usize, usize) {
    (lead + span.start as usize, (span.end - span.start) as usize)
}

pub(crate) fn test_lead(text: &str) -> usize {
    text.len() - text.trim_start().len()
}

impl Test {
    pub(crate) fn parse(text: &str, profile: Profile) -> Parsed<Test> {
        Test::from_expr(cond_grammar::cell(text.trim(), profile), text)
    }

    pub(crate) fn from_expr(expr: Result<CondExpr, Diag>, text: &str) -> Parsed<Test> {
        let lead = test_lead(text);
        let expr = expr.map_err(|diag| Failure { message: diag.message, range: Some(placed(lead, diag.span)) })?;
        Ok(Test { expr, lead, len: text.trim().len() })
    }

    pub(crate) fn lower<'a>(&self, lookup: Lookup<'_, 'a>, store: Store<'a>) -> Parsed<Vec<Vec<Cond<'a>>>> {
        dnf_of_alts(&self.expr.alts, lookup, store).map_err(|reject| Failure {
            message: reject.message,
            range: Some(reject.span.map_or((self.lead, self.len), |span| placed(self.lead, span))),
        })
    }

    fn whole(&self, message: &str) -> Failure {
        Failure { message: message.to_string(), range: Some((self.lead, self.len)) }
    }
}

pub(crate) fn read_alts<'a>(
    text: &str,
    profile: Profile,
    lookup: Lookup<'_, 'a>,
    store: Store<'a>,
) -> Parsed<Vec<Vec<Cond<'a>>>> {
    Test::parse(text, profile)?.lower(lookup, store)
}

pub(crate) fn read_conjunction<'a>(
    text: &str,
    profile: Profile,
    lookup: Lookup<'_, 'a>,
    store: Store<'a>,
) -> Parsed<Vec<Cond<'a>>> {
    let test = Test::parse(text, profile)?;
    let mut terms = test.lower(lookup, store)?;
    if terms.len() != 1 {
        return Err(test.whole(SINGLE_TERM_MESSAGE));
    }
    Ok(terms.remove(0))
}

fn split_pair<'a>(text: &'a str, sep: char, message: &str) -> Parsed<(&'a str, &'a str)> {
    match text.split_once(sep) {
        Some(pair) => Ok(pair),
        None => bad(message),
    }
}

fn parse_anchor_values<'a>(text: &str, store: Store<'a>) -> Parsed<Vec<&'a str>> {
    let members = crate::format::lower_list(text)
        .map_err(|error| Failure { message: error.message, range: Some((error.start, error.len)) })?;
    if members.is_empty() {
        return bad("no anchor value");
    }
    Ok(members.iter().map(|member| store.text(member)).collect())
}

pub(crate) fn parse_anchor<'a>(slot: usize, text: &str, store: Store<'a>) -> Parsed<RuleAnchor<'a, Col>> {
    let lead = test_lead(text);
    let (key, values) = split_pair(text.trim(), '=', "anchor has no =")?;
    let key = match key {
        "s" => Col::Surface,
        "l" => Col::Lemma,
        _ => return bad("the anchor key is s or l"),
    };
    if values == SCAN_ANCHOR {
        if slot != 0 || key != Col::Surface {
            return bad("a scan anchor (`s=*`) is used only on the first slot");
        }
        return Ok(RuleAnchor::Scan);
    }
    let values_at = lead + text.trim().len() - values.len();
    let values = parse_anchor_values(values, store).map_err(|failure| failure.shifted(values_at))?;
    Ok(RuleAnchor::Indexed { key, slot, values })
}

pub(crate) fn check_anchor(anchor: &RuleAnchor<Col>, slots: &[Slot]) -> Parsed<()> {
    let RuleAnchor::Indexed { key, slot, values } = anchor else {
        return match slots.first() {
            Some(first) if first.quant == Quant::One => Ok(()),
            _ => bad("slots before a scan anchor must not be optional or repeat"),
        };
    };
    let Some(anchor_slot) = slots.get(*slot) else {
        return bad("anchor slot is outside the pattern");
    };
    if slots[..=*slot].iter().any(|before| before.quant != Quant::One) {
        return bad("there is an optional or repeat slot before the anchor");
    }
    let covered = anchor_slot.alts.iter().all(|alt| {
        alt.iter().any(|cond| match &cond.kind {
            Kind::Field(field, pats) if !cond.neg && *field == Key::Text(*key) => {
                pats.iter().all(|pat| pat.mode == PatMode::Equal && values.contains(&pat.text))
            }
            _ => false,
        })
    });
    if covered { Ok(()) } else { bad("the slot condition does not accept the anchor value") }
}

pub(crate) fn parse_mark(name: &str, line: &str) -> Parsed<Mark> {
    name.parse::<Mark>().or_else(|_| bad_at("unknown marker", line, name))
}
