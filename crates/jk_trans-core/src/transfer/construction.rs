use crate::token::pos;
use crate::ja_form::{CForm, JaForm};
use super::bunsetsu::{Bunsetsu, BunsetsuKind, CompoundParticle, SegRule};
use super::grammar::is_interrogative_word;
use super::grammar::nominal_chain::PpanashiForm;
use super::ir::FrameEnding;
use super::ir::{self, QuoteMood, Rel};
use super::normalize::NormalizedSpan;
use crate::semantic_class::{self, SemClass};
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::{DEMONSTRATIVE_FORM, DEMONSTRATIVE_KEY};
use crate::token::{CopulaForm, Token};
use super::grammar::predicate_chain::construction_frame::FrameSelect;
use jk_trans_rules_ir::generate_schema::{FrameSlot, HostForm};

pub fn is_adj_elongation_token(token: &Token) -> bool {
    token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        && semantic_class::has_sense_free(&token.lemma, SemClass::AdjElongationLemma)
        && token.surface.starts_with('い')
        && token.surface.chars().all(|c| matches!(c, 'い' | 'ー' | 'っ'))
}

pub fn is_tomaru_stay_verb(token: &Token) -> bool {
    token.is(pos::VERB)
        && semantic_class::has_exact_lemma(token, SemClass::TomaruStayLemma)
        && semantic_class::starts_with_class(token.surface.as_ref(), SemClass::TomaruStaySurface)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameCandidate {
    pub slot: FrameSlot,
    pub select: FrameSelect,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FrameMatch {
    pub host_form: HostForm,
    pub host: NormalizedSpan,
    pub tail: NormalizedSpan,
    pub position: usize,
    pub connector: usize,
    pub candidates: [Option<FrameCandidate>; 2],
}

impl FrameMatch {
    pub fn candidates(&self) -> impl Iterator<Item = &FrameCandidate> {
        self.candidates.iter().flatten()
    }

    pub fn select_at(&self, slot: FrameSlot, host_form: HostForm, position: usize) -> Option<&FrameSelect> {
        let starts_here = self.host_form == host_form && self.position == position;
        let candidate = self.candidates().find(|candidate| candidate.slot == slot);
        candidate.filter(|_| starts_here).map(|candidate| &candidate.select)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConstructionMatch {
    pub len: usize,
    pub tail: NormalizedSpan,
    pub op: ConstructionOp,
    pub inner: Option<Box<ConstructionMatch>>,
}

impl ConstructionMatch {
    pub fn koto_kind(&self) -> Option<KotoKind> {
        match self.op {
            ConstructionOp::Koto(kind) => Some(kind),
            _ => None,
        }
    }

    pub fn find(&self, pred: &dyn Fn(&ConstructionMatch) -> bool) -> Option<&ConstructionMatch> {
        if pred(self) {
            Some(self)
        } else {
            self.inner.as_deref().and_then(|inner| inner.find(pred))
        }
    }

    pub fn record_at(
        &self,
        idx: usize,
        pred: &dyn Fn(&ConstructionMatch) -> bool,
    ) -> Option<&ConstructionMatch> {
        self.find(&|matched| matched.tail.start == idx && pred(matched))
    }

    pub fn koto_kind_at(&self, idx: usize) -> Option<(KotoKind, usize)> {
        let matched = self.record_at(idx, &|matched| matched.koto_kind().is_some())?;
        Some((matched.koto_kind()?, matched.tail.end - matched.tail.start))
    }

    pub fn kamo_at(&self, idx: usize) -> bool {
        self.op_at(idx, ConstructionOp::Kamo)
    }

    pub fn op_at(&self, idx: usize, op: ConstructionOp) -> bool {
        self.record_at(idx, &|matched| matched.op == op).is_some()
    }

    pub fn op_ending_at(&self, idx: usize, op: ConstructionOp) -> bool {
        self.find(&|matched| matched.op == op && matched.tail.end == idx + 1).is_some()
    }

    pub fn has_op(&self, op: ConstructionOp) -> bool {
        self.find(&|matched| matched.op == op).is_some()
    }

    pub fn tokoro_da(&self) -> Option<&ConstructionMatch> {
        self.find(&|matched| matches!(matched.op, ConstructionOp::TokoroDa { .. }))
    }

    pub fn is_inheritable(&self) -> bool {
        !matches!(self.op, ConstructionOp::CompoundTail(_)) && !self.op.is_bunsetsu_own()
    }

    pub fn own(len: usize, tail: NormalizedSpan, op: ConstructionOp) -> Self {
        Self { len, tail, op, inner: None }
    }

    pub fn adj_follow(&self) -> Option<&ConstructionMatch> {
        matches!(self.op, ConstructionOp::AdjFollow { .. }).then_some(self)
    }

    pub fn ppanashi_ni_suru(&self) -> Option<&ConstructionMatch> {
        matches!(self.op, ConstructionOp::PpanashiNiSuru { .. }).then_some(self)
    }

    pub fn compound_particle(&self) -> Option<&ConstructionMatch> {
        matches!(self.op, ConstructionOp::CompoundParticle { .. }).then_some(self)
    }

    pub fn is_follow(&self) -> bool {
        self.is_predicate_follow() || self.compound_particle().is_some()
    }

    pub fn is_predicate_follow(&self) -> bool {
        self.adj_follow().or(self.ppanashi_ni_suru()).is_some()
    }

    pub fn shifted(&self, offset: usize) -> Self {
        Self {
            len: self.len,
            tail: NormalizedSpan::new(self.tail.start.wrapping_add(offset), self.tail.end.wrapping_add(offset)),
            op: self.op,
            inner: self.inner.as_ref().map(|inner| Box::new(inner.shifted(offset))),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstructionOp {
    CompoundTail(FrameEnding),
    Koto(KotoKind),
    Kamo,
    Zaru,
    PassiveEru,
    EasyHardNaru,
    YamuWoEru,
    CopulaEru,
    TokoroDa {
        shape: TokoroDaShape,
        polite: bool,
        copula_past: bool,
        verb_rule: SegRule,
        tail_ending: FrameEnding,
    },
    AdjFollow { source: AdjSource, follow: AdjFollowKind, second_rule: SegRule },
    PpanashiNiSuru { form: PpanashiForm, second_rule: SegRule },
    CompoundParticle { particle: CompoundParticle, second_rule: SegRule },
    DemonstrativeYou { demonstrative: Demonstrative, adnominal: bool },
    ShapedYouNi,
    DemonstrativeNo { demonstrative: Demonstrative },
    Resemblance { kind: ResemblanceKind },
    SuffixNoun,
    KuraiKiriDe { kiri: bool },
    ToiuNo { after_tte: bool },
    RashikuNai,
    Derived(DerivedKind),
    HearsaySou,
    PermissionDe { verb: PermissionVerb, lead: PermissionLead },
    ObligationNominal { polite_masen: bool },
    DearuBeki,
    ChigaiNai { ari: bool },
    FixedPredicate { kind: FixedKind, copula: FixedCopula },
    SugiNominal { verb_origin: bool },
    HonorificNiNaru,
    FrameHead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokoroDaShape {
    ImminentVerb,
    JustFinished,
    Desiderative,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionLead {
    Bare,
    Dake,
    Kara,
    Resemblance,
}

impl PermissionLead {
    pub fn needs_clause_end(self) -> bool {
        matches!(self, Self::Bare | Self::Resemblance)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionVerb {
    Yoi,
    Kamau,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedKind {
    Tanoshimi,
    IiKoNiSuru,
}

impl FixedKind {
    pub const fn token_len(self) -> usize {
        match self {
            Self::Tanoshimi => 1,
            Self::IiKoNiSuru => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FixedCopula {
    Da,
    Datsu,
    Na,
    Other,
}

impl FixedCopula {
    pub fn of_function_head(head: Option<&Token>) -> Self {
        match head {
            Some(copula) if copula.is_da_aux() => match copula.surface.as_ref() {
                "だ" => Self::Da,
                "だっ" => Self::Datsu,
                "な" => Self::Na,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }
}

impl ConstructionOp {
    pub fn is_bunsetsu_own(self) -> bool {
        !matches!(
            self,
            ConstructionOp::CompoundTail(_)
                | ConstructionOp::Koto(_)
                | ConstructionOp::Kamo
                | ConstructionOp::Zaru
                | ConstructionOp::PassiveEru
                | ConstructionOp::EasyHardNaru
                | ConstructionOp::YamuWoEru
                | ConstructionOp::CopulaEru
                | ConstructionOp::TokoroDa { .. }
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum Demonstrative {
    Kono,
    Sono,
    Ano,
    Dono,
    Onaji,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DemonstrativeKeyKind {
    YouLemma,
    IuSurface,
    IuLongSurface,
}

struct DemonstrativeForms {
    kind: Demonstrative,
    iu_korean: &'static str,
    you_adnominal: &'static str,
    you_adverbial: &'static str,
}

struct DemonstrativeKey {
    key_kind: DemonstrativeKeyKind,
    key: &'static str,
    lemma: &'static str,
    kind: Demonstrative,
}

static DEMONSTRATIVE_FORMS: DataTable<Vec<DemonstrativeForms>> =
    DataTable::new(load_demonstrative_forms);

static DEMONSTRATIVE_KEYS: DataTable<Vec<DemonstrativeKey>> =
    DataTable::new(load_demonstrative_keys);

fn load_demonstrative_forms() -> Result<Vec<DemonstrativeForms>, String> {
    let forms = data_table::load_rows(&DEMONSTRATIVE_FORM)?
        .iter()
        .map(demonstrative_forms_of)
        .collect::<Result<Vec<_>, _>>()?;
    for kind in Demonstrative::ALL {
        let count = forms.iter().filter(|form| form.kind == kind).count();
        if count != 1 {
            let file = DEMONSTRATIVE_FORM.file;
            return Err(format!("{file}: there must be exactly one {kind:?} row ({count} found)"));
        }
    }
    Ok(forms)
}

fn demonstrative_forms_of(row: &Row<'static>) -> Result<DemonstrativeForms, String> {
    let kind = row.cell(0).parse::<Demonstrative>()
        .map_err(|_| row.cell_error(0, "demonstrative kind is kono·sono·ano·dono·onaji"))?;
    Ok(DemonstrativeForms {
        kind,
        iu_korean: row.cell(1),
        you_adnominal: row.cell(2),
        you_adverbial: row.cell(3),
    })
}

fn load_demonstrative_keys() -> Result<Vec<DemonstrativeKey>, String> {
    data_table::load_rows(&DEMONSTRATIVE_KEY)?.iter().map(demonstrative_key_of).collect()
}

fn demonstrative_key_of(row: &Row<'static>) -> Result<DemonstrativeKey, String> {
    let key_kind = match row.cell(0) {
        "you_lemma" => DemonstrativeKeyKind::YouLemma,
        "iu_surface" => DemonstrativeKeyKind::IuSurface,
        "iu_long_surface" => DemonstrativeKeyKind::IuLongSurface,
        _ => return Err(row.cell_error(0, "key kind is you_lemma·iu_surface·iu_long_surface")),
    };
    let lemma = row.cell(2);
    let lemma_fits = match key_kind {
        DemonstrativeKeyKind::IuLongSurface => !lemma.is_empty(),
        DemonstrativeKeyKind::YouLemma | DemonstrativeKeyKind::IuSurface => lemma.is_empty(),
    };
    if !lemma_fits {
        return Err(row.cell_error(2, "the lemma is written only on iu_long_surface rows"));
    }
    let kind = row.cell(3).parse::<Demonstrative>()
        .map_err(|_| row.cell_error(3, "demonstrative kind is kono·sono·ano·dono·onaji"))?;
    Ok(DemonstrativeKey { key_kind, key: row.cell(1), lemma, kind })
}

impl Demonstrative {
    const ALL: [Self; 5] = [Self::Kono, Self::Sono, Self::Ano, Self::Dono, Self::Onaji];

    fn forms(self) -> &'static DemonstrativeForms {
        DEMONSTRATIVE_FORMS
            .get()
            .iter()
            .find(|form| form.kind == self)
            .expect("demonstrative kind rows are all checked at load")
    }

    pub fn from_you_lemma(lemma: &str) -> Option<Self> {
        DEMONSTRATIVE_KEYS
            .get()
            .iter()
            .find(|key| key.key_kind == DemonstrativeKeyKind::YouLemma && key.key == lemma)
            .map(|key| key.kind)
    }

    pub fn from_iu_token(token: &Token) -> Option<Self> {
        if !(token.is(pos::ADVERB) || token.is(pos::ADNOMINAL)) {
            return None;
        }
        DEMONSTRATIVE_KEYS.get().iter().find(|key| key.matches_iu(token)).map(|key| key.kind)
    }

    pub fn iu_korean(self) -> &'static str {
        self.forms().iu_korean
    }

    pub fn you_korean(self, adnominal: bool) -> &'static str {
        let forms = self.forms();
        if adnominal {
            forms.you_adnominal
        } else {
            forms.you_adverbial
        }
    }
}

impl DemonstrativeKey {
    fn matches_iu(&self, token: &Token) -> bool {
        let surface_matches = token.surface.as_ref() == self.key;
        match self.key_kind {
            DemonstrativeKeyKind::YouLemma => false,
            DemonstrativeKeyKind::IuSurface => surface_matches,
            DemonstrativeKeyKind::IuLongSurface => {
                surface_matches && token.is_lemma(pos::ADVERB, self.lemma)
            }
        }
    }
}

pub fn check_demonstratives() -> Result<(), String> {
    DEMONSTRATIVE_FORMS.check()?;
    DEMONSTRATIVE_KEYS.check()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResemblanceKind {
    NoYou,
    Mitai,
}

impl ResemblanceKind {
    pub fn consumed(self) -> usize {
        match self {
            Self::NoYou => 2,
            Self::Mitai => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DerivedKind {
    Ppanashi,
    Darake,
    Gatera,
}

impl DerivedKind {
    pub fn of_suffix(token: &Token) -> Option<Self> {
        if token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "放し") {
            Some(Self::Ppanashi)
        } else if token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "だらけ") {
            Some(Self::Darake)
        } else if token.is_lemma(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE, "がてら") {
            Some(Self::Gatera)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjSource {
    Adjective,
    Shaped,
    Suffix,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdjFollowKind {
    Naru,
    Ari,
    Mieru,
    NakuNaru,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KotoKind {
    Ability,
    Decision,
    Consequence,
    Existence,
}

pub fn inherit_construction(
    span: &NormalizedSpan,
    originals: &[&Bunsetsu],
) -> Option<ConstructionMatch> {
    let inheritable = |matched: &ConstructionMatch| matched.is_inheritable();
    let fits = |matched: &&ConstructionMatch| {
        span.start <= matched.tail.start && matched.tail.end <= span.end
    };
    let records = || originals.iter().filter_map(|original| original.construction.as_ref());
    let inner = records().filter_map(|record| record.find(&inheritable)).find(fits).cloned();
    let adj_follow = records().filter_map(|record| record.adj_follow()).find(fits);
    match adj_follow {
        Some(found) => Some(ConstructionMatch { inner: inner.map(Box::new), ..found.clone() }),
        None => inner,
    }
}

pub fn follow_second(
    bunsetsu: &Bunsetsu,
    record: &ConstructionMatch,
    second_rule: SegRule,
) -> Bunsetsu {
    let span = NormalizedSpan::new(record.tail.start, bunsetsu.span.end);
    let construction = record
        .inner
        .as_deref()
        .filter(|inner| span.start <= inner.tail.start && inner.tail.end <= span.end)
        .cloned();
    Bunsetsu {
        content: NormalizedSpan::new(record.tail.start, record.tail.end),
        function: NormalizedSpan::new(record.tail.end, bunsetsu.span.end),
        span,
        kind: BunsetsuKind::Predicate,
        content_kind: BunsetsuKind::Predicate,
        rule_id: second_rule,
        merged_from: None,
        construction,
        frame_match: None,
        absorbs: None,
        accepted: None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KamoHead {
    Pred,
    Nominal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KamoPrefix {
    None,
    Neg,
    Past,
    Polite,
    Completive,
    Dake,
    Kara,
    Made,
    Ni,
    No,
    NaNo,
    DaTta,
    DaTtaNo,
    JaNai,
    JaNaiNo,
    JaNaiTtaNo,
}

impl KamoPrefix {
    fn has_no(self) -> bool {
        matches!(
            self,
            KamoPrefix::No
                | KamoPrefix::NaNo
                | KamoPrefix::DaTtaNo
                | KamoPrefix::JaNaiNo
                | KamoPrefix::JaNaiTtaNo
        )
    }

    fn keeps_noun_open(self) -> bool {
        matches!(self, KamoPrefix::Dake | KamoPrefix::Kara | KamoPrefix::Made | KamoPrefix::Ni)
    }

    fn uses_no_table(self) -> bool {
        self.has_no() || self == KamoPrefix::JaNai
    }

    pub fn explanatory(self) -> KamoPrefix {
        match self {
            KamoPrefix::None => KamoPrefix::NaNo,
            KamoPrefix::DaTta => KamoPrefix::DaTtaNo,
            KamoPrefix::JaNai => KamoPrefix::JaNaiNo,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KamoShireru {
    NextSegment,
    Absent,
}

impl From<bool> for KamoShireru {
    fn from(next_is_shireru: bool) -> Self {
        if next_is_shireru { KamoShireru::NextSegment } else { KamoShireru::Absent }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KamoReading {
    Conjecture,
    EmbeddedQuestion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KamoTail {
    Empty,
    Table(FrameEnding, bool),
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct KamoShape<'a> {
    pub head: KamoHead,
    pub prefix: KamoPrefix,
    pub shireru: KamoShireru,
    pub reading: KamoReading,
    pub tail: &'a [Token],
    pub ka_surface: bool,
    pub ka_lemma: bool,
    pub no_surface: bool,
}

impl KamoShape<'_> {
    pub fn tail_kind(&self) -> KamoTail {
        if self.tail.is_empty() {
            return KamoTail::Empty;
        }
        let found = if self.prefix.uses_no_table() {
            no_kamo_tail_ending(self.tail)
        } else {
            kamo_tail_ending(self.tail)
        };
        match found {
            Some((ending, polite)) => KamoTail::Table(ending, polite),
            None => KamoTail::Other,
        }
    }

    pub fn realized_prefix(&self) -> KamoPrefix {
        match self.reading {
            KamoReading::Conjecture => self.prefix,
            KamoReading::EmbeddedQuestion => self.prefix.explanatory(),
        }
    }

    pub fn closes_with_next_segment(&self) -> bool {
        self.shireru == KamoShireru::NextSegment || self.reading == KamoReading::EmbeddedQuestion
    }

    fn nominal_reading(&self, asks_wh: bool, predicate_follows: bool) -> Option<KamoReading> {
        let indefinite_ka = self.prefix == KamoPrefix::None || self.prefix.keeps_noun_open();
        if asks_wh && indefinite_ka {
            return None;
        }
        if self.shireru == KamoShireru::NextSegment {
            return Some(KamoReading::Conjecture);
        }
        let embedded = self.tail.is_empty() && (asks_wh || predicate_follows);
        match (embedded, asks_wh) {
            (true, _) => Some(KamoReading::EmbeddedQuestion),
            (false, true) => None,
            (false, false) => Some(KamoReading::Conjecture),
        }
    }
}

pub fn kamo_shape<'a>(
    rest: &'a [Token],
    head: KamoHead,
    shireru: KamoShireru,
) -> Option<KamoShape<'a>> {
    let (prefix, after) = match head {
        KamoHead::Pred => kamo_pred_prefix(rest),
        KamoHead::Nominal => kamo_nominal_prefix(rest),
    };
    let [ka, mo, tail @ ..] = after else {
        return None;
    };
    if !ka.is(pos::ADVERBIAL_PARTICLE) || !mo.is_surface(pos::BINDING_PARTICLE, "も") {
        return None;
    }
    let ka_surface = ka.surface.as_ref() == "か";
    let ka_lemma = ka.lemma.as_ref() == "か";
    if !ka_surface && !ka_lemma {
        return None;
    }
    let no_surface = !prefix.has_no()
        || rest
            .len()
            .checked_sub(after.len() + 1)
            .and_then(|index| rest.get(index))
            .is_some_and(|no| semantic_class::has_sym(no.surface.sym(), SemClass::NominalizerNoNSurface));
    let reading = KamoReading::Conjecture;
    Some(KamoShape { head, prefix, shireru, reading, tail, ka_surface, ka_lemma, no_surface })
}

fn kamo_pred_prefix(rest: &[Token]) -> (KamoPrefix, &[Token]) {
    let Some((first, after)) = rest.split_first() else {
        return (KamoPrefix::None, rest);
    };
    if first.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") {
        return (KamoPrefix::Dake, after);
    }
    if first.is_surface(pos::CONJUNCTIVE_PARTICLE, "から") {
        return (KamoPrefix::Kara, after);
    }
    if is_no_or_n_nominalizing_particle(first) {
        return (KamoPrefix::No, after);
    }
    let exactly_aux_kamo = rest.len() == 3;
    if exactly_aux_kamo && first.is(pos::AUX_VERB) && first.form.is_plain(JaForm::Terminal) {
        let prefix = match first.lemma.as_ref() {
            "ない" | "ず" => KamoPrefix::Neg,
            "た" => KamoPrefix::Past,
            "です" | "ます" => KamoPrefix::Polite,
            word if semantic_class::has(word, SemClass::ChauJauLemma) => KamoPrefix::Completive,
            _ => return (KamoPrefix::None, rest),
        };
        return (prefix, after);
    }
    (KamoPrefix::None, rest)
}

fn is_no_or_n_nominalizing_particle(token: &Token) -> bool {
    token.is(pos::NOMINALIZING_PARTICLE)
        && (token.lemma.as_ref() == "の"
            || semantic_class::has_sym(token.surface.sym(), SemClass::NominalizerNoNSurface))
}

fn kamo_nominal_prefix(rest: &[Token]) -> (KamoPrefix, &[Token]) {
    let is_na = |t: &Token| t.is_da_aux() && t.form.is_plain(JaForm::Adnominal);
    let is_da_tta = |t: &Token| t.is_copula(CopulaForm::PlainPast);
    let is_ja = |t: &Token| {
        t.is_ja_contracted()
    };
    let is_de = |t: &Token| t.is_de_copula_or_case();
    let is_ta = |t: &Token| t.is_ta_aux() && t.surface.as_ref() == "た";
    let is_nai_sokuon = |t: &Token| {
        t.is_nai_adjective() && t.form == CForm::CONTINUATIVE_SOKUONBIN
    };
    let is_nai = |t: &Token| t.is_nai_adjective() && !is_nai_sokuon(t);
    match rest {
        [dake, after @ ..] if dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ") => {
            (KamoPrefix::Dake, after)
        }
        [kara, after @ ..] if kara.is_surface(pos::CASE_PARTICLE, "から") => (KamoPrefix::Kara, after),
        [made, after @ ..] if made.is_surface(pos::ADVERBIAL_PARTICLE, "まで") => (KamoPrefix::Made, after),
        [ni, after @ ..] if ni.is_surface(pos::CASE_PARTICLE, "に") => (KamoPrefix::Ni, after),
        [da, ta, no, after @ ..] if is_da_tta(da) && is_ta(ta)
            && is_no_or_n_nominalizing_particle(no) => {
            (KamoPrefix::DaTtaNo, after)
        }
        [ja, nai, no, after @ ..] if is_ja(ja) && is_nai(nai)
            && is_no_or_n_nominalizing_particle(no) => {
            (KamoPrefix::JaNaiNo, after)
        }
        [de, wa, nai, no, after @ ..]
            if is_de(de)
                && wa.is_lemma(pos::BINDING_PARTICLE, "は")
                && is_nai(nai)
                && is_no_or_n_nominalizing_particle(no) =>
        {
            (KamoPrefix::JaNaiNo, after)
        }
        [ja, nai, ta, no, after @ ..]
            if is_ja(ja) && is_nai_sokuon(nai) && is_ta(ta)
                && is_no_or_n_nominalizing_particle(no) =>
        {
            (KamoPrefix::JaNaiTtaNo, after)
        }
        [ja, nai, after @ ..] if is_ja(ja) && is_nai(nai) => (KamoPrefix::JaNai, after),
        [de, wa, nai, after @ ..]
            if is_de(de) && wa.is_lemma(pos::BINDING_PARTICLE, "は") && is_nai(nai) =>
        {
            (KamoPrefix::JaNai, after)
        }
        [da, ta, after @ ..] if is_da_tta(da) && is_ta(ta) => (KamoPrefix::DaTta, after),
        [na, no, after @ ..] if is_na(na) && is_no_or_n_nominalizing_particle(no) =>
            (KamoPrefix::NaNo, after),
        _ => (KamoPrefix::None, rest),
    }
}

fn is_nominal_kamo_head(head: &Token) -> bool {
    head.is(pos::NOUN)
        || (head.is(pos::ADJECTIVAL_NOUN) && !head.is(pos::ADJECTIVAL_NOUN_AUX_STEM))
        || head.is(pos::PRONOUN)
        || head.is(pos::SUFFIX_NOMINAL)
        || head.is(pos::SUFFIX_ADJECTIVAL_NOUN)
}

pub fn kamo_nominal_shape<'a>(
    content: &[Token],
    function_tokens: &'a [Token],
    shireru: KamoShireru,
    predicate_follows: bool,
) -> Option<KamoShape<'a>> {
    if !content.last().is_some_and(is_nominal_kamo_head) {
        return None;
    }
    kamo_read_shape(content, function_tokens, shireru, predicate_follows)
}

pub fn kamo_adverb_shape<'a>(
    adverb: &[Token],
    function_tokens: &'a [Token],
    shireru: KamoShireru,
    predicate_follows: bool,
) -> Option<KamoShape<'a>> {
    kamo_read_shape(adverb, function_tokens, shireru, predicate_follows)
        .filter(|shape| matches!(shape.prefix, KamoPrefix::None | KamoPrefix::Dake))
}

fn kamo_read_shape<'a>(
    content: &[Token],
    function_tokens: &'a [Token],
    shireru: KamoShireru,
    predicate_follows: bool,
) -> Option<KamoShape<'a>> {
    let shape = kamo_shape(function_tokens, KamoHead::Nominal, shireru)
        .filter(|shape| shape.ka_lemma && shape.no_surface)?;
    let asks_wh = content.iter().any(is_interrogative_word);
    let reading = shape.nominal_reading(asks_wh, predicate_follows)?;
    Some(KamoShape { reading, ..shape })
}

const KAMO_PRED_WINDOW: usize = 3;

pub fn kamo_merge_shape<'a>(
    function: &'a [Token],
    shireru: KamoShireru,
) -> Option<KamoShape<'a>> {
    let shape = kamo_shape(
        &function[function.len().saturating_sub(KAMO_PRED_WINDOW)..],
        KamoHead::Pred,
        shireru,
    )?;
    (shape.shireru == KamoShireru::NextSegment
        && shape.ka_surface
        && shape.tail.is_empty()
        && matches!(
            shape.prefix,
            KamoPrefix::None
                | KamoPrefix::Neg
                | KamoPrefix::Past
                | KamoPrefix::Polite
                | KamoPrefix::Completive
                | KamoPrefix::Dake
                | KamoPrefix::Kara
        ))
    .then_some(shape)
}

pub fn kamo_tail_ending(tail: &[Token]) -> Option<(FrameEnding, bool)> {
    let is_final_particle = |t: &Token| t.is_plain_final_particle(SemClass::FinalNaNeYoWaZoLemma);
    let is_yo = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "よ") && !t.has_wave_dash();
    let is_desu = |t: &Token| {
        t.is_desu_aux() && semantic_class::has_sym(t.surface.sym(), SemClass::DesuSsuSurface)
    };
    let is_da = |t: &Token| t.is_copula(CopulaForm::Plain);
    let is_kedo =
        |t: &Token| t.is(pos::CONJUNCTIVE_PARTICLE) && semantic_class::has_sym(t.surface.sym(), SemClass::ConjHeadKedo);
    let is_kara = |t: &Token| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "から");
    let is_shi = |t: &Token| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "し");
    let is_na_no = |na: &Token, no: &Token| {
        na.is_da_aux() && na.surface.as_ref() == "な"
            && is_no_or_n_nominalizing_particle(no)
    };
    let is_de_aux = |t: &Token| t.is_de_copula();
    let is_quote_to =
        |t: &Token| t.is_quote_particle();
    let is_toka = |to: &Token, ka: &Token| {
        to.is_surface(pos::CASE_PARTICLE, "と") && ka.is_surface(pos::ADVERBIAL_PARTICLE, "か")
    };
    match tail {
        [na, no, de] if is_na_no(na, no) && is_de_aux(de) => {
            Some((ir::relation_final(Rel::Reason), false))
        }
        [na, no, ni] if is_na_no(na, no) && ni.is_surface(pos::CASE_PARTICLE, "に") => {
            Some((ir::relation_final(Rel::Background), false))
        }
        [na, no, d] | [na, no, d, _]
            if is_na_no(na, no)
                && (is_da(d) || is_desu(d))
                && tail.get(3).is_none_or(|p| is_final_particle(p) || is_yo(p)) =>
        {
            Some((FrameEnding::ASSERTIVE, is_desu(d)))
        }
        [ne] if is_final_particle(ne) => Some((FrameEnding::ASSERTIVE, false)),
        [jan] if jan.is_lemma(pos::FINAL_PARTICLE, "じゃん") => Some((FrameEnding::REMINDER, false)),
        [d] if is_desu(d) => Some((FrameEnding::ASSERTIVE, true)),
        [d, tail] if is_desu(d) && (is_final_particle(tail) || is_yo(tail)) => {
            Some((FrameEnding::ASSERTIVE, true))
        }
        [d, k] | [d, k, _] if is_da(d) && is_kara(k) && tail.get(2).is_none_or(is_final_particle) => {
            Some((ir::relation_final(Rel::Reason), false))
        }
        [d, s] | [d, s, _] if is_da(d) && is_shi(s) && tail.get(2).is_none_or(is_final_particle) => {
            Some((ir::relation_final(Rel::And), false))
        }
        [d, p] if is_da(d) && is_final_particle(p) => Some((FrameEnding::ASSERTIVE, false)),
        [to] if is_quote_to(to) => Some((ir::quotative(QuoteMood::Declarative), false)),
        [ne, to] if is_final_particle(ne) && is_quote_to(to) => {
            Some((ir::quotative(QuoteMood::Declarative), false))
        }
        [to, ka] if is_toka(to, ka) => Some((ir::TOKA, false)),
        [ne, to, ka] if is_final_particle(ne) && is_toka(to, ka) => Some((ir::TOKA, false)),
        [d, kedo] if (is_da(d) || is_desu(d)) && is_kedo(kedo) => {
            Some((ir::relation_final(Rel::Concessive), false))
        }
        [d, ga] if is_da(d) && ga.is_surface(pos::CONJUNCTIVE_PARTICLE, "が") => {
            Some((ir::relation_final(Rel::Concessive), false))
        }
        [desho]
            if desho.is_desu_aux()
                && semantic_class::has_sym(desho.surface.sym(), SemClass::DeshouBase) =>
        {
            Some((FrameEnding::REMINDER, false))
        }
        [na, no]
            if na.is_da_aux()
                && na.surface.as_ref() == "な"
                && no.is_lemma(pos::FINAL_PARTICLE, "の")
                && !no.has_wave_dash() =>
        {
            Some((FrameEnding::ASSERTIVE, false))
        }
        [d, kedo, ne] if (is_da(d) || is_desu(d)) && is_kedo(kedo) && is_final_particle(ne) => {
            Some((ir::relation_final(Rel::Concessive), false))
        }
        _ => None,
    }
}

pub fn no_kamo_tail_ending(tail: &[Token]) -> Option<(FrameEnding, bool)> {
    if let Some(found) = kamo_tail_ending(tail) {
        return Some(found);
    }
    match tail {
        [p] if p.is_plain_final_particle(SemClass::FinalNaYoWaLemma) => {
            Some((FrameEnding::ASSERTIVE, false))
        }
        [to] if to.is_surface(pos::CASE_PARTICLE, "と") => {
            Some((ir::quotative(QuoteMood::Declarative), false))
        }
        _ => None,
    }
}
