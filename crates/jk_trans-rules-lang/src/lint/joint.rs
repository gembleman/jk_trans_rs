use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use super::*;

pub(super) const PROBES: [char; 10] = ['あ', 'ア', '漢', 'a', '1', 'ー', 'ん', '。', ' ', '々'];

pub enum Unreal {
    Unverifiable(&'static str),
    Combination(Vec<(i32, usize, bool)>),
}

pub(super) fn with_text_unverifiable(verdict: Result<(), Unreal>, texted: bool) -> Result<(), Unreal> {
    match verdict {
        Ok(()) if texted => Err(Unreal::Unverifiable(TEXT_UNVERIFIABLE)),
        other => other,
    }
}

pub(super) enum Confirmed<'v> {
    Model(Model<'v>),
    Replayed(String),
    Unresolved { key: String, detail: String },
    Unknown(String),
    Limit,
}

pub(super) struct Useful {
    pub(super) slot: usize,
    pub(super) witness: String,
    pub(super) concrete: bool,
}

pub(super) const CONCRETE_SCOPE: &str = "a concrete counterexample is only how this one token sequence looks to runtime functions (elongation_marks, lexical table) (reachability by sentence analysis is not checked and it is not used for the rule's lo or Proven verdict)";

pub type Groups<'v> = BTreeMap<Field, Vec<(usize, OpaqueTest<'v>, bool)>>;

pub(super) const ELONGATION_UNVERIFIABLE: &str = "elongation(el) condition";
pub(super) const LOOKUP_UNVERIFIABLE: &str = "dictionary(d·dx), semantic class(sc·scs) or source surface(os) condition";
pub(super) const TEXT_UNVERIFIABLE: &str = "joined text(text) condition";
pub const ELONGATION_ATOM: &str = "el";
pub(super) const VACANT_UNVERIFIABLE: &str = "vacant cell(VACANT) condition";
pub(super) const VACANT_ATOM: &str = "VACANT";
pub(super) const VACANT_POS: &str = "空白";

pub fn ends_kanji(surface: &str) -> bool {
    surface.chars().next_back().is_some_and(is_unified_kanji_or_repeat_mark)
}

pub fn lemma_base_text(lemma: &str) -> &str {
    match lemma.find('-') {
        Some(index) if index > 0 => &lemma[..index],
        _ => lemma,
    }
}

pub(super) fn seeded<'a>(seeded: &[&'a str], fixed: &[&'a str]) -> Vec<&'a str> {
    seeded.iter().chain(fixed).copied().collect()
}

pub struct JointSeeds<'a> {
    pub surfaces: &'a [&'a str],
    pub lemmas: &'a [&'a str],
    pub poses: &'a [&'a str],
    pub plain: bool,
}

impl JointSeeds<'_> {
    pub const NONE: JointSeeds<'static> = JointSeeds { surfaces: &[], lemmas: &[], poses: &[], plain: false };
}

pub struct JointPool<'c> {
    pub(super) lemmas: Vec<String>,
    pub(super) surfaces: Vec<String>,
    pub(super) poses: Vec<String>,
    pub(super) allowed_is: Vec<usize>,
    pub(super) cmps: &'c [Cmp],
}

#[derive(Clone, Copy)]
pub struct Candidate<'a> {
    pub lemma: &'a str,
    pub surface: &'a str,
    pub pos: &'a str,
}

const JOINT_FIELDS: [Field; 4] = [Field::Surface, Field::Lemma, Field::LemmaBase, Field::Pos];

pub fn take_joint_tests<'v>(groups: &mut Groups<'v>) -> JointTests<'v> {
    let mut joint: JointTests<'v> = BTreeMap::new();
    for field in JOINT_FIELDS {
        if let Some(tests) = groups.remove(&field) {
            joint.insert(field, tests.iter().map(|(_, test, value)| (*test, *value)).collect());
        }
    }
    joint
}

impl JointPool<'_> {
    fn same_ok(&self, s: &str, l: &str) -> bool {
        self.cmps.iter().all(|Cmp { left, right, want }| {
            let text = |op: &OperandIR| {
                let value = match op.key {
                    TextKey::Surface => s,
                    TextKey::Lemma => l,
                    _ => lemma_base_text(l),
                };
                match op.span {
                    Some(span) => slice_chars(value, span.from, span.to).to_string(),
                    None => value.to_string(),
                }
            };
            let (a, b) = (text(left), text(right));
            (if left.len { a.chars().count() == b.chars().count() } else { a == b }) == *want
        })
    }

    pub fn candidates(&self) -> impl Iterator<Item = Candidate<'_>> {
        self.lemmas.iter().flat_map(move |l| {
            self.surfaces.iter().filter(move |s| self.same_ok(s, l)).flat_map(move |s| {
                self.poses.iter().filter(move |p| {
                    let is_ni = *s == "に" && (p.starts_with("助詞-格助詞") || (p.starts_with("助動詞") && l == "だ"));
                    self.allowed_is.contains(&(is_ni as usize))
                })
                .map(move |p| Candidate { lemma: l.as_str(), surface: s.as_str(), pos: p.as_str() })
            })
        })
    }
}
