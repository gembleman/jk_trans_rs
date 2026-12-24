use crate::fast_hash::HashMap;
use std::ops::Range;
use std::sync::OnceLock;

use crate::conjugate::PredKind;
use crate::gloss_shape::{is_adnominal_candidate, is_adverbial_candidate};
use crate::lexicon_data::GLOSS_ROLE_ROWS;
use crate::table_schema::{line_bound, GLOSS_MORPHS};
use jk_trans_rules_ir::lexicon_rules::{GlossRole, GlossRoleRow};
use strum::VariantArray;

const PREDICATE_ENDING: char = '다';
const MORPH_SEPARATOR: char = '+';
const TAG_SEPARATOR: char = '/';
const WORD_SEPARATOR: char = ' ';
const SENTENCE_FINAL_TAG: &str = "SF";
const ENDING_TAG_INITIAL: char = 'E';
const ADNOMINAL_TAGS: [&str; 2] = ["ETM", "MM"];
const ADVERB_TAGS: [&str; 2] = ["MAG", "MAJ"];
const NOUN_TAG: &str = "NNG";
const ADVERBIAL_CASE_TAG: &str = "JKB";

fn decode<T: Copy>(all: &[T], code: u32) -> Option<T> {
    all.get(code as usize).copied()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, strum::VariantArray)]
pub enum KoHead {
    #[default]
    Other,
    Verb,
    Adjective,
    Auxiliary,
    Copula,
    CopulaNeg,
    VerbSuffix,
    AdjSuffix,
}

impl KoHead {
    fn of_tag(tag: &str) -> Self {
        match tag {
            "VV" => Self::Verb,
            "VA" => Self::Adjective,
            "VX" => Self::Auxiliary,
            "VCP" => Self::Copula,
            "VCN" => Self::CopulaNeg,
            "XSV" => Self::VerbSuffix,
            "XSA" => Self::AdjSuffix,
            _ => Self::Other,
        }
    }

    fn of_kind(kind: Option<PredKind>) -> Self {
        match kind {
            Some(PredKind::Action) => Self::Verb,
            Some(PredKind::Descriptive) => Self::Adjective,
            Some(PredKind::Copula) => Self::Copula,
            Some(PredKind::Existence) | None => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, strum::VariantArray)]
pub enum KoRoot {
    #[default]
    Other,
    Ha,
    Doe,
    Iss,
    Eops,
    Gyesi,
    Copula,
    CopulaNeg,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, strum::VariantArray)]
pub enum KoSource {
    #[default]
    Absent,
    Analyzer,
    Spelling,
}

const HEAD_SHIFT: u32 = 0;
const ROOT_SHIFT: u32 = 3;
const HONORIFIC_SHIFT: u32 = 6;
const TENSE_SHIFT: u32 = 7;
const SOURCE_SHIFT: u32 = 8;
const ADNOMINAL_SHIFT: u32 = 10;
const ADVERBIAL_NOUN_SHIFT: u32 = 11;
const ADVERB_SHIFT: u32 = 12;
const FIELD_MASK_3: u32 = 0b111;
const FIELD_MASK_2: u32 = 0b11;
const BITS_END: u32 = 13;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct KoGloss {
    pub head: KoHead,
    pub root: KoRoot,
    pub honorific: bool,
    pub tense: bool,
    pub adnominal: bool,
    pub adverbial_noun: bool,
    pub adverb: bool,
    pub source: KoSource,
}

impl KoGloss {
    pub const ABSENT: Self = Self {
        head: KoHead::Other,
        root: KoRoot::Other,
        honorific: false,
        tense: false,
        adnominal: false,
        adverbial_noun: false,
        adverb: false,
        source: KoSource::Absent,
    };

    #[allow(dead_code)]
    pub fn bits(self) -> u32 {
        (self.head as u32) << HEAD_SHIFT
            | (self.root as u32) << ROOT_SHIFT
            | u32::from(self.honorific) << HONORIFIC_SHIFT
            | u32::from(self.tense) << TENSE_SHIFT
            | u32::from(self.adnominal) << ADNOMINAL_SHIFT
            | u32::from(self.adverbial_noun) << ADVERBIAL_NOUN_SHIFT
            | u32::from(self.adverb) << ADVERB_SHIFT
            | (self.source as u32) << SOURCE_SHIFT
    }

    pub fn from_bits(bits: u32) -> Option<Self> {
        if bits >> BITS_END != 0 {
            return None;
        }
        Some(Self {
            head: decode(KoHead::VARIANTS, bits >> HEAD_SHIFT & FIELD_MASK_3)?,
            root: decode(KoRoot::VARIANTS, bits >> ROOT_SHIFT & FIELD_MASK_3)?,
            honorific: bits >> HONORIFIC_SHIFT & 1 != 0,
            tense: bits >> TENSE_SHIFT & 1 != 0,
            adnominal: bits >> ADNOMINAL_SHIFT & 1 != 0,
            adverbial_noun: bits >> ADVERBIAL_NOUN_SHIFT & 1 != 0,
            adverb: bits >> ADVERB_SHIFT & 1 != 0,
            source: decode(KoSource::VARIANTS, bits >> SOURCE_SHIFT & FIELD_MASK_2)?,
        })
    }

    pub fn pred_kind(self) -> Option<PredKind> {
        match (self.root, self.head) {
            (KoRoot::Copula, _) | (_, KoHead::Copula) => Some(PredKind::Copula),
            (KoRoot::Iss | KoRoot::Eops, _) => Some(PredKind::Existence),
            (_, KoHead::Verb | KoHead::Auxiliary | KoHead::VerbSuffix) => Some(PredKind::Action),
            (_, KoHead::Adjective | KoHead::AdjSuffix) => Some(PredKind::Descriptive),
            _ => None,
        }
    }

    pub fn awaits_analysis(self, korean: &str, adverb_row: bool) -> bool {
        self.source == KoSource::Spelling || (adverb_row && is_adverb_candidate(korean))
    }

    pub fn of_spelling(korean: &str, kind: Option<PredKind>) -> Self {
        let Some(stem) = korean.strip_suffix(PREDICATE_ENDING).filter(|stem| !stem.is_empty())
        else {
            let source = if is_adnominal_candidate(korean) || is_adverbial_candidate(korean) {
                KoSource::Spelling
            } else {
                KoSource::Absent
            };
            return Self { source, ..Self::ABSENT };
        };
        let root = roles().spelling_root(stem);
        let kind = match root {
            KoRoot::Copula => Some(PredKind::Copula),
            KoRoot::Iss | KoRoot::Eops => Some(PredKind::Existence),
            _ => kind,
        };
        Self {
            head: KoHead::of_kind(kind),
            root,
            honorific: false,
            tense: false,
            adnominal: false,
            adverbial_noun: false,
            adverb: false,
            source: KoSource::Spelling,
        }
    }

    #[allow(dead_code)]
    fn of_morphs(morphs: &[Morph<'_>]) -> Self {
        let table = roles();
        let adnominal = ends_in_adnominal(morphs);
        let adverbial_noun = is_adverbial_noun(morphs);
        let adverb = is_single_word_adverb(morphs);
        let analyzed =
            Self { adnominal, adverbial_noun, adverb, source: KoSource::Analyzer, ..Self::ABSENT };
        let Some(head_index) = morphs.iter().rposition(|morph| !morph.is_ending()) else {
            return analyzed;
        };
        let head = &morphs[head_index];
        let head_kind = KoHead::of_tag(head.tag);
        if head_kind == KoHead::Other {
            return analyzed;
        }
        let tail_has = |wanted| {
            morphs[head_index + 1..]
                .iter()
                .any(|morph| table.role_of(morph.form, morph.tag) == Some(wanted))
        };
        let honorific = tail_has(Role::Honorific);
        let root = match table.role_of(head.form, head.tag) {
            Some(Role::Root(root)) => root,
            _ => KoRoot::Other,
        };
        Self {
            head: head_kind,
            root,
            honorific,
            tense: tail_has(Role::Past),
            adnominal,
            adverbial_noun,
            adverb,
            source: KoSource::Analyzer,
        }
    }
}

fn ends_in_adnominal(morphs: &[Morph<'_>]) -> bool {
    morphs.last().is_some_and(|morph| ADNOMINAL_TAGS.contains(&morph.tag))
}

fn is_single_word_adverb(morphs: &[Morph<'_>]) -> bool {
    let single_word = morphs.iter().skip(1).all(|morph| !morph.word_start);
    single_word && morphs.last().is_some_and(|morph| ADVERB_TAGS.contains(&morph.tag))
}

pub fn is_predicate_gloss(korean: &str) -> bool {
    korean.strip_suffix(PREDICATE_ENDING).is_some_and(|stem| !stem.is_empty())
}

pub fn is_adverb_candidate(korean: &str) -> bool {
    !korean.is_empty() && !korean.contains(WORD_SEPARATOR) && !is_predicate_gloss(korean)
}

fn is_adverbial_noun(morphs: &[Morph<'_>]) -> bool {
    matches!(
        morphs,
        [noun, case]
            if noun.tag == NOUN_TAG && case.tag == ADVERBIAL_CASE_TAG && !case.word_start
    )
}

struct Morph<'a> {
    form: &'a str,
    tag: &'a str,
    word_start: bool,
}

impl<'a> Morph<'a> {
    fn cut(text: &'a str, span: Range<usize>, tag_mark: usize, word_start: bool) -> Self {
        let tag_start = tag_mark + TAG_SEPARATOR.len_utf8();
        Morph { form: &text[span.start..tag_mark], tag: &text[tag_start..span.end], word_start }
    }

    fn is_ending(&self) -> bool {
        self.tag.starts_with(ENDING_TAG_INITIAL) || self.tag == SENTENCE_FINAL_TAG
    }
}

fn parse_morphs<'a>(text: &'a str, morphs: &mut Vec<Morph<'a>>) -> Option<()> {
    morphs.clear();
    let (mut start, mut tag_mark, mut word_start) = (0, None, true);
    for (at, &byte) in text.as_bytes().iter().enumerate() {
        match char::from(byte) {
            TAG_SEPARATOR => tag_mark = Some(at),
            separator @ (WORD_SEPARATOR | MORPH_SEPARATOR) => {
                morphs.push(Morph::cut(text, start..at, tag_mark.take()?, word_start));
                start = at + separator.len_utf8();
                word_start = separator == WORD_SEPARATOR;
            }
            _ => {}
        }
    }
    morphs.push(Morph::cut(text, start..text.len(), tag_mark?, word_start));
    Some(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    Root(KoRoot),
    Honorific,
    Past,
}

impl From<GlossRole> for Role {
    fn from(role: GlossRole) -> Self {
        match role {
            GlossRole::RootHa => Self::Root(KoRoot::Ha),
            GlossRole::RootDoe => Self::Root(KoRoot::Doe),
            GlossRole::RootIss => Self::Root(KoRoot::Iss),
            GlossRole::RootEops => Self::Root(KoRoot::Eops),
            GlossRole::RootGyesi => Self::Root(KoRoot::Gyesi),
            GlossRole::RootCopula => Self::Root(KoRoot::Copula),
            GlossRole::RootCopulaNeg => Self::Root(KoRoot::CopulaNeg),
            GlossRole::Honorific => Self::Honorific,
            GlossRole::Past => Self::Past,
        }
    }
}

struct RoleTable {
    by_form: HashMap<&'static str, Vec<(&'static str, Role)>>,
    roots: Vec<(&'static str, KoRoot)>,
}

impl RoleTable {
    fn load() -> Self {
        let mut table = Self { by_form: HashMap::default(), roots: Vec::new() };
        for row in GLOSS_ROLE_ROWS {
            table.insert(row);
        }
        table
    }

    fn insert(&mut self, row: &GlossRoleRow<'static>) {
        let role = Role::from(row.role);
        let (form, tag) = (row.form, row.tag);
        self.by_form.entry(form).or_default().push((tag, role));
        if let Role::Root(root) = role {
            self.roots.push((form, root));
        }
    }

    fn role_of(&self, form: &str, tag: &str) -> Option<Role> {
        let tagged = self.by_form.get(form)?;
        tagged.iter().find(|(known, _)| *known == tag).map(|(_, role)| *role)
    }

    fn spelling_root(&self, stem: &str) -> KoRoot {
        self.roots
            .iter()
            .find(|(form, root)| match root {
                KoRoot::Copula => stem == *form,
                _ => stem.ends_with(form),
            })
            .map_or(KoRoot::Other, |(_, root)| *root)
    }
}

pub(crate) fn existence_root_ends(stem: &str) -> bool {
    matches!(roles().spelling_root(stem), KoRoot::Iss | KoRoot::Eops)
}

fn roles() -> &'static RoleTable {
    static TABLE: OnceLock<RoleTable> = OnceLock::new();
    TABLE.get_or_init(RoleTable::load)
}

pub struct GlossCache<'a>(HashMap<&'a str, KoGloss>);

impl<'a> GlossCache<'a> {
    pub fn parse(text: &'a str) -> Result<Self, String> {
        let mut cache = HashMap::with_capacity_and_hasher(line_bound(text), Default::default());
        let mut morphs = Vec::new();
        for row in GLOSS_MORPHS.read_rows(text)? {
            let row = row?;
            if parse_morphs(row.cell(1), &mut morphs).is_some() {
                cache.insert(row.cell(0), KoGloss::of_morphs(&morphs));
            }
        }
        Ok(Self(cache))
    }

    pub fn get(&self, gloss: &str) -> Option<KoGloss> {
        self.0.get(gloss).copied()
    }
}
