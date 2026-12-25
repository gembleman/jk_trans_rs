use std::cell::OnceCell;
use crate::fast_hash::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use jk_trans_rules_ir::generate_schema::{EnumValue, SchemaEnum};
use jk_trans_rules_ir::table_ref::{Shape, col};
use jk_trans_rules_ir::generate_schema::{
    DeMoHeadCond, DeMoHeadKind, DeMoRole, DeMoShape, PronounDeCond, QuoteNextCond, TameRole,
    TameRoleCond, Truth,
};
use jk_trans_rules_ir::table_ir::fixed::{
    AtomIR, CaseResult, Key, Pat, Realization, ResultIR, TableIR, TestIR, TextKey,
};

use crate::conjugate::{PredKind, Stem};
use crate::layer::{Join, Layer, LayerOp};
use crate::de_role;
use crate::to_role;
use crate::effects::{self, boundary};
use crate::semantic_class::SemClass;
use crate::symbol_table::sense_tag_base;
use crate::token::Token;
use crate::transfer::layers::StemLayers;
use crate::verb_government::GovernmentKey;
use crate::transfer::orphan_hosts::fact_cell;
use crate::transfer::table_eval::columns::{EnumIn, FactsIn, LexemeIn, ShapeInputs, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, Row, ShapeColumn, ShapeLookup, TableRef};
use crate::transfer::table_eval;
use crate::transfer::table_eval::static_tables::{
    BRACKET_JOSA_REF, BracketJosaRowIn, CASE_BASE_REF, CASE_FRAME_REF, CaseBaseRow, CaseBaseRowIn,
    CaseFrameRow, CaseFrameRowIn, CaseFrameRowProbe, DE_DEFAULT_REF, DE_FINISH_REF, DE_KIND_REF,
    DE_MO_HEAD_REF, DE_MO_PRONOUN_REF, DeDefaultRowIn, DeFinishRowIn, DeKindRow, DeKindRowIn,
    DeMoHeadRowIn, DeMoPronounRowIn, FROM_SENSE_REF, FromSenseRow, FromSenseRowIn,
    GENITIVE_DROP_REF, GENITIVE_PAIR_REF, GenitiveDropRowIn, GenitivePairRowIn, KOTO_HEAD_REF,
    KOTO_ROLE_REF,
    KOTO_WORD_REF, KotoHeadRowIn, KotoRoleRowIn, KotoWordRowIn, PLACE_DE_TAIL_REF,
    PRONOUN_DE_REF, PlaceDeTailRowIn, PronounDeRowIn, TAME_ROLE_BARE_REF, TAME_ROLE_FUNCTION_REF,
    SAY_LAYER_CONNECTIVE_REF, SAY_LAYER_REF, SayLayerRow, SayLayerRowIn, TameRoleBareRowIn,
    TameRoleFunctionRowIn,
};

pub use crate::transfer::table_eval::HeadAt;

pub use jk_trans_rules_ir::generate_schema::{
    BaseCond, BaseKey, BaseRole, CaseParticle, CaseRole, DeCond, DeDefault, DeDefaultCond, DeDefaultScope, DeFinish,
    DeFinishCond, DeKind, DeMid, DeVerbCond, FromCond, FromSense, GenitiveDrop, GenitiveDropCond, GenitivePair,
    GenitivePairCond, HeadCond, VerbCond, VerbRealize,
};
pub use jk_trans_rules_ir::generate_schema::{KotoHead, KotoHeadCond, KotoOutcome, KotoRoleCond, KotoWordSlot};
pub use jk_trans_rules_ir::table_ir::fixed::KotoWord;

pub const TRACE_PREFIX: &str = "#cf ";
pub const FROM_TRACE_PREFIX: &str = "#from ";
pub const DE_TRACE_PREFIX: &str = "#de ";
pub const GEN_TRACE_PREFIX: &str = "#gen ";
pub const KOTO_TRACE_PREFIX: &str = "#koto ";
pub const ROLE_TRACE_PREFIX: &str = "#role ";
pub const PARTICLE_TRACE_PREFIX: &str = "#particle ";

const UNLISTED_FROM_SENSE: FromSense = FromSense::Place;
const UNLISTED_DE_KIND: DeKind = DeKind::Keep;
const UNLISTED_DE_DEFAULT: DeDefault = DeDefault::Locative;
const UNLISTED_DE_FINISH: DeFinish = DeFinish::Keep;
const UNLISTED_GENITIVE_PAIR: GenitivePair = GenitivePair::NotCandidate;
const UNLISTED_GENITIVE_DROP: GenitiveDrop = GenitiveDrop::Keep;
const UNLISTED_KOTO_HEAD: KotoHead = KotoHead::NotHead;
const UNLISTED_KOTO_OUTCOME: KotoOutcome = KotoOutcome::Reject;

pub fn dictionary_form(realize: VerbRealize) -> &'static str {
    match realize {
        VerbRealize::StemHa => "하다",
    }
}

pub fn rewrite_say_stem(
    realize: VerbRealize,
    original: &Stem,
    past: bool,
    kana_spelled: bool,
) -> Option<Stem> {
    let rewritten = match realize {
        VerbRealize::StemHa => match original.text.as_str() {
            "말하" => Stem::new("하", PredKind::Action),
            "말하고 있" if !past => Stem::regular("하고 있", original.kind),
            _ => return rewrite_layered_say_root(original, kana_spelled),
        },
    };
    Some(rewritten.with_layers_of(original))
}

const SAY_ROOT: &str = "말하";
const SAID_ROOT: &str = "하";

fn is_bare_progressive(stem: &Stem) -> bool {
    matches!(stem.layer_slice(), [layer] if layer.op == LayerOp::Progressive)
}

fn layer_holds(table: TableRef<SayLayerRow>, layer: &Layer) -> bool {
    selected_row(table, &SayLayerRowIn { layer: layer.op.table_name() })
        .is_some_and(|row| row.out() == Truth::Holds)
}

fn layer_keeps_said_root(layer: &Layer, kana_spelled: bool) -> bool {
    layer.join == Join::Marker
        || layer_holds(SAY_LAYER_REF, layer)
        || (kana_spelled && layer_holds(SAY_LAYER_CONNECTIVE_REF, layer))
}

fn rewrite_layered_say_root(original: &Stem, kana_spelled: bool) -> Option<Stem> {
    original.layer_data().filter(|data| data.root.text == SAY_ROOT)?;
    let keeps = |layer: &Layer| layer_keeps_said_root(layer, kana_spelled);
    if is_bare_progressive(original) || !original.layer_slice().iter().all(keeps) {
        return None;
    }
    let said = Stem::new(SAID_ROOT, PredKind::Action);
    Some(original.layer_slice().iter().fold(said, |inner, layer| Stem::layered(&inner, layer.clone())))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HeadAtom {
    Cond(HeadCond),
    Class(SemClass),
    Base(BaseCond),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FromAtom {
    Cond(FromCond),
    Class(SemClass),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeAtom {
    Cond(DeCond),
    Class(SemClass),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NextVerb {
    pub lemma: Option<&'static str>,
    pub lemma_text: GovernmentKey,
    pub classes: crate::semantic_class::ClassSet,
    pub far_governor_classes: crate::semantic_class::ClassSet,
    pub passive: bool,
    pub causative: bool,
    pub te_morau: bool,
    pub te_morau_causative: bool,
    pub te_morau_receive: bool,
    pub te_hoshii: bool,
    pub past: bool,
    pub adnominal: bool,
    pub te_link: bool,
    pub te_ageru: bool,
    pub morau_listener: bool,
    pub hodo_negated: bool,
    pub adjacent: bool,
    pub ka_suffix: bool,
    pub yu_single: bool,
    pub negative_zu: bool,
    pub zonbun: bool,
    pub sahen_nonthink: bool,
    pub adjectival_suffix: bool,
    pub intransitive: bool,
    pub honorific: bool,
    pub object_idiom: bool,
    pub ability_governs: bool,
    pub ni_frame: Option<CaseRole>,
    pub ungoverned: bool,
    pub headword_text: GovernmentKey,
    pub headword_argument_governor: Option<GovernmentKey>,
    pub sense_government: GovernmentKey,
    pub sense_governor: GovernmentKey,
}

trait TableVerb {
    type Cond: SchemaEnum;

    fn lemma(&self) -> Option<&'static str>;
    fn has_class(&self, class: SemClass) -> bool;
    fn holds(&self, cond: Self::Cond) -> bool;

    fn governor_has_class(&self, class: SemClass) -> bool {
        self.has_class(class)
    }
}

impl NextVerb {
    pub fn has_class(&self, class: SemClass) -> bool {
        self.classes.contains(class)
    }

    fn with_adjacent_governor(&self) -> NextVerb {
        NextVerb {
            sense_governor: self.sense_government,
            intransitive: self.intransitive && self.adjacent,
            ..*self
        }
    }
}

impl TableVerb for NextVerb {
    type Cond = VerbCond;

    fn lemma(&self) -> Option<&'static str> {
        self.lemma
    }

    fn has_class(&self, class: SemClass) -> bool {
        NextVerb::has_class(self, class)
    }

    fn governor_has_class(&self, class: SemClass) -> bool {
        self.classes.contains(class) || self.far_governor_classes.contains(class)
    }

    fn holds(&self, cond: VerbCond) -> bool {
        match cond {
            VerbCond::TeMorau => self.te_morau,
            VerbCond::TeMorauReceive => self.te_morau_receive,
            VerbCond::TeHoshii => self.te_hoshii,
            VerbCond::MorauListener => self.morau_listener,
            VerbCond::Past => self.past,
            VerbCond::Adnominal => self.adnominal,
            VerbCond::TeLink => self.te_link,
            VerbCond::Passive => self.passive,
            VerbCond::Causative => self.causative,
            VerbCond::TeAgeru => self.te_ageru,
            VerbCond::Adjacent => self.adjacent,
            VerbCond::Bare => !self.honorific,
            VerbCond::KaSuffix => self.ka_suffix,
            VerbCond::YuSingle => self.yu_single,
            VerbCond::NegativeZu => self.negative_zu,
            VerbCond::Zonbun => self.zonbun,
            VerbCond::SahenNonthink => self.sahen_nonthink,
            VerbCond::AdjectivalSuffix => self.adjectival_suffix,
            VerbCond::ObjectIdiom => self.object_idiom,
            VerbCond::AbilityGoverns => self.ability_governs,
            VerbCond::TakesAccusative => !self.intransitive,
            VerbCond::GovernsIns => {
                crate::verb_government::governs_instrumental(self.sense_government)
            }
            VerbCond::GovernsCmp => {
                crate::verb_government::governs_comparative(self.sense_government)
            }
            VerbCond::GovernsNiAcc => {
                crate::verb_government::governs_ni_acc(self.sense_governor)
            }
            VerbCond::GovernsNiIns => {
                crate::verb_government::governs_ni_ins(self.sense_governor)
            }
            VerbCond::MayGovernNi => {
                crate::verb_government::any_row_may_govern_ni(self.headword_text)
            }
            VerbCond::GovernsQuote => {
                crate::verb_government::governs_quote(self.sense_government)
            }
            VerbCond::GovernsComitative => {
                crate::verb_government::governs_comitative(self.sense_government)
            }
            VerbCond::GovernsWithoutSource => {
                crate::verb_government::governs_without_source(self.sense_government)
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeVerb {
    pub lemma: Option<&'static str>,
    pub headword_government: GovernmentKey,
    pub classes: crate::semantic_class::ClassSet,
    pub action: bool,
    pub passive: bool,
    pub progressive: bool,
    pub sahen: bool,
    pub has_object: bool,
    pub takes_no_object_memo: OnceCell<bool>,
}

impl DeVerb {
    fn takes_no_object(&self) -> bool {
        *self.takes_no_object_memo.get_or_init(|| {
            crate::verb_government::no_row_takes_object(self.headword_government)
        })
    }
}

impl TableVerb for DeVerb {
    type Cond = DeVerbCond;

    fn lemma(&self) -> Option<&'static str> {
        self.lemma
    }

    fn has_class(&self, class: SemClass) -> bool {
        self.classes.contains(class)
    }

    fn holds(&self, cond: DeVerbCond) -> bool {
        match cond {
            DeVerbCond::Action => self.action,
            DeVerbCond::Passive => self.passive,
            DeVerbCond::Progressive => self.progressive,
            DeVerbCond::Sahen => self.sahen,
            DeVerbCond::HasObject => self.has_object,
            DeVerbCond::TakesNoObject => self.takes_no_object(),
        }
    }
}

struct ClassName {
    text_address: usize,
    class: Option<SemClass>,
}

struct Index {
    lemmas: HashSet<&'static str>,
    class_names: Vec<ClassName>,
    wants_te_ageru: bool,
    base_hits: Vec<AtomicU64>,
    hits: Vec<AtomicU64>,
    from_hits: Vec<AtomicU64>,
}

static INDEX: OnceLock<Index> = OnceLock::new();

fn term_atoms(terms: &'static [&'static [AtomIR]]) -> impl Iterator<Item = &'static AtomIR> {
    terms.iter().flat_map(|term| term.iter())
}

fn lemma_patterns(atom: &'static AtomIR) -> &'static [Pat] {
    match atom.test {
        TestIR::Field { key: Key::Text(TextKey::Lemma), patterns } => patterns,
        _ => &[],
    }
}

fn class_patterns(atom: &'static AtomIR) -> &'static [Pat] {
    match atom.test {
        TestIR::Field { key: Key::SemClass, patterns } => patterns,
        _ => &[],
    }
}

fn collect_class_names(atoms: impl Iterator<Item = &'static AtomIR>) -> Vec<ClassName> {
    let mut names: Vec<ClassName> = atoms
        .flat_map(|atom| class_patterns(atom).iter())
        .map(|pat| ClassName { text_address: pat.text.as_ptr() as usize, class: SemClass::from_name(pat.text) })
        .collect();
    names.sort_by_key(|name| name.text_address);
    names.dedup_by_key(|name| name.text_address);
    names
}

pub fn resolve_class(name: &str) -> Option<SemClass> {
    let address = name.as_ptr() as usize;
    let names = &index().class_names;
    match names.binary_search_by_key(&address, |entry| entry.text_address) {
        Ok(found) => names[found].class,
        Err(_) => SemClass::from_name(name),
    }
}

fn table_atoms<S: Shape>(table: TableRef<S>) -> impl Iterator<Item = &'static AtomIR> {
    table_eval::rows(table).flat_map(|row| row.atoms())
}

fn column_atoms<S: Shape, K: col::AtomCells>(
    table: TableRef<S>,
    column: ShapeColumn<S, K>,
) -> impl Iterator<Item = &'static AtomIR> {
    table_eval::rows(table).flat_map(move |row| term_atoms(row.atom_terms(column)))
}

fn verb_atoms() -> impl Iterator<Item = &'static AtomIR> {
    column_atoms(CASE_BASE_REF, CaseBaseRow::VERB)
        .chain(column_atoms(CASE_FRAME_REF, CaseFrameRow::VERB))
        .chain(column_atoms(FROM_SENSE_REF, FromSenseRow::VERB))
        .chain(column_atoms(DE_KIND_REF, DeKindRow::VERB))
}

fn verb_cond_atoms() -> impl Iterator<Item = &'static AtomIR> {
    column_atoms(CASE_BASE_REF, CaseBaseRow::VERB_COND)
        .chain(column_atoms(CASE_FRAME_REF, CaseFrameRow::VERB_COND))
        .chain(column_atoms(FROM_SENSE_REF, FromSenseRow::VERB_COND))
}

fn hit_counters<S: Shape>(table: TableRef<S>) -> Vec<AtomicU64> {
    table_eval::rows(table).map(|_| AtomicU64::new(0)).collect()
}

fn index() -> &'static Index {
    INDEX.get_or_init(|| {
        let lemmas = verb_atoms()
            .flat_map(|atom| lemma_patterns(atom).iter().map(|pat| pat.text))
            .collect();
        let te_ageru = EnumValue::of(VerbCond::TeAgeru);
        let wants_te_ageru = verb_cond_atoms()
            .any(|atom| matches!(atom.test, TestIR::Fact(value) if value == te_ageru));
        let class_names = collect_class_names(
            table_atoms(CASE_BASE_REF)
                .chain(table_atoms(CASE_FRAME_REF))
                .chain(table_atoms(FROM_SENSE_REF))
                .chain(table_atoms(DE_KIND_REF))
                .chain(table_atoms(DE_DEFAULT_REF))
                .chain(table_atoms(DE_FINISH_REF))
                .chain(table_atoms(GENITIVE_PAIR_REF))
                .chain(table_atoms(GENITIVE_DROP_REF)),
        );
        Index {
            lemmas,
            class_names,
            wants_te_ageru,
            base_hits: hit_counters(CASE_BASE_REF),
            hits: hit_counters(CASE_FRAME_REF),
            from_hits: hit_counters(FROM_SENSE_REF),
        }
    })
}

pub fn intern_lemma(lemma: &str) -> Option<&'static str> {
    let lemmas = &index().lemmas;
    lemmas.get(lemma).or_else(|| lemmas.get(sense_tag_base(lemma)?)).copied()
}

pub fn wants_te_ageru() -> bool {
    index().wants_te_ageru
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    index: usize,
    pub role: Option<CaseRole>,
}

fn with_verb_columns<Verb: TableVerb, Found>(
    verb: &Verb,
    run: impl FnOnce(LexemeIn, FactsIn<Verb::Cond>) -> Found,
) -> Found {
    let verb_class = |name: &str| resolve_class(name).is_some_and(|class| verb.has_class(class));
    let verb_fact = |cond: Verb::Cond| verb.holds(cond);
    let lexeme = LexemeIn { lemma: verb.lemma(), class: &verb_class };
    let governor_class = |name: &str| {
        resolve_class(name).is_some_and(|class| verb.governor_has_class(class))
    };
    let facts = FactsIn { lemma: None, head: None, fact: &verb_fact, class: &governor_class };
    run(lexeme, facts)
}

fn selected_row<'a, S: Shape>(table: TableRef<S>, input: &S::In<'a>) -> Option<Row<S>>
where
    S::In<'a>: ShapeInputs,
{
    match table_eval::select(table, input) {
        ShapeLookup::Selected(Chosen { row, .. }) => Some(row),
        ShapeLookup::NoCandidate | ShapeLookup::RequireRejected => None,
    }
}

fn log_row<S: Shape>(row: Row<S>, logged: impl FnOnce(&'static TableIR, usize) -> Logged) {
    push_logged_with(|| {
        let (table, index) = row.trace_position();
        logged(table, index)
    });
}

pub fn lookup(
    particle: CaseParticle,
    next: &NextVerb,
    head_at: Option<&HeadAt>,
    head_holds: impl Fn(HeadAtom) -> bool,
) -> Option<Hit> {
    let fact = |cond: HeadCond| head_holds(HeadAtom::Cond(cond));
    let class = |name: &str| resolve_class(name).is_some_and(|class| head_holds(HeadAtom::Class(class)));
    let head = FactsIn { lemma: None, head: head_at, fact: &fact, class: &class };
    let row = with_verb_columns(next, |verb_facts, verb_cond| {
        let particle = EnumIn::Value(particle);
        let input = CaseFrameRowIn { particle, verb: verb_facts, verb_cond, head };
        selected_row(CASE_FRAME_REF, &input)
    })?;
    let role = match row.out() {
        CaseResult::Role { role, .. } => Some(role),
        CaseResult::NoChange => None,
    };
    Some(Hit { index: row.trace_position().1, role })
}

pub fn lookup_base(
    key: BaseKey,
    next: &NextVerb,
    head_at: Option<&HeadAt>,
    head_holds: impl Fn(HeadAtom) -> bool,
) -> Option<BaseRole> {
    let fact = |cond: BaseCond| head_holds(HeadAtom::Base(cond));
    let class = |name: &str| resolve_class(name).is_some_and(|class| head_holds(HeadAtom::Class(class)));
    let head = FactsIn { lemma: None, head: head_at, fact: &fact, class: &class };
    let row = with_verb_columns(next, |verb_facts, verb_cond| {
        let particle = EnumIn::Value(key);
        let input = CaseBaseRowIn { particle, verb: verb_facts, verb_cond, head };
        selected_row(CASE_BASE_REF, &input)
    })?;
    push_entry(|| Entry {
        index: row.trace_position().1,
        particle: <&str>::from(key),
        lemma: key_label(next.lemma_text),
        via: Via::Base,
    });
    Some(row.out())
}

pub fn lookup_from_sense(
    next: &NextVerb,
    head_at: &HeadAt,
    head_holds: impl Fn(FromAtom) -> bool,
) -> FromSense {
    let fact = |cond: FromCond| head_holds(FromAtom::Cond(cond));
    let class = |name: &str| resolve_class(name).is_some_and(|class| head_holds(FromAtom::Class(class)));
    let head = FactsIn { lemma: None, head: Some(head_at), fact: &fact, class: &class };
    let found = with_verb_columns(next, |verb_facts, verb_cond| {
        let input = FromSenseRowIn { verb: verb_facts, verb_cond, head };
        selected_row(FROM_SENSE_REF, &input)
    });
    let Some(row) = found else { return UNLISTED_FROM_SENSE };
    push_logged_with(|| Logged::FromRow {
        index: row.trace_position().1,
        lemma: key_label(next.lemma_text),
    });
    row.out()
}

pub fn lookup_de_kind(
    verb: &DeVerb,
    head_at: &HeadAt,
    head_holds: impl Fn(DeAtom) -> bool,
) -> (DeKind, &'static str) {
    let fact = |cond: DeCond| head_holds(DeAtom::Cond(cond));
    let class = |name: &str| resolve_class(name).is_some_and(|class| head_holds(DeAtom::Class(class)));
    let head = FactsIn { lemma: None, head: Some(head_at), fact: &fact, class: &class };
    let found = with_verb_columns(verb, |verb_facts, verb_cond| {
        let input = DeKindRowIn { verb: verb_facts, verb_cond, head };
        selected_row(DE_KIND_REF, &input)
    });
    let Some(row) = found else { return (UNLISTED_DE_KIND, "") };
    log_row(row, |table, index| Logged::DeRow {
        table,
        index,
        lemma: key_label(verb.headword_government),
    });
    (row.out(), row.id())
}

pub fn lookup_de_default(
    scope: DeDefaultScope,
    lemma: &str,
    head_holds: impl Fn(DeDefaultCond) -> bool,
    head_in_class: impl Fn(SemClass) -> bool,
) -> (DeDefault, &'static str) {
    let scope = EnumIn::Value(scope);
    let class = |name: &str| resolve_class(name).is_some_and(&head_in_class);
    let head = FactsIn { lemma: None, head: None, fact: &head_holds, class: &class };
    let input = DeDefaultRowIn { scope, head };
    let Some(row) = selected_row(DE_DEFAULT_REF, &input) else {
        return (UNLISTED_DE_DEFAULT, "");
    };
    log_row(row, |table, index| Logged::DeRow { table, index, lemma: lemma.to_owned() });
    (row.out(), row.id())
}

pub fn lookup_de_finish(
    mid: DeMid,
    verb: &NextVerb,
    head_holds: impl Fn(DeFinishCond) -> bool,
) -> DeFinish {
    let verb_class = |name: &str| resolve_class(name).is_some_and(|class| verb.has_class(class));
    let verb_facts = LexemeIn { lemma: verb.lemma, class: &verb_class };
    let input = DeFinishRowIn {
        kind: EnumIn::Value(mid),
        verb: verb_facts,
        head: fact_cell(&head_holds),
    };
    let Some(row) = selected_row(DE_FINISH_REF, &input) else { return UNLISTED_DE_FINISH };
    log_row(row, |table, index| Logged::DeRow { table, index, lemma: key_label(verb.lemma_text) });
    row.out()
}

pub trait LexemeClasses {
    fn has(&self, class: SemClass) -> bool;
}

#[derive(Clone, Copy)]
pub struct LexemeInput<'a> {
    pub lemma: Option<&'a str>,
    pub classes: &'a dyn LexemeClasses,
}

fn lexeme_in<'a>(lexeme: LexemeInput<'a>, class: &'a dyn Fn(&str) -> bool) -> LexemeIn<'a> {
    LexemeIn { lemma: lexeme.lemma, class }
}

fn with_genitive_columns<E: SchemaEnum, Found>(
    modifier: LexemeInput,
    next: LexemeInput,
    fact: &dyn Fn(E) -> bool,
    run: impl FnOnce(LexemeIn, LexemeIn, FactsIn<E>) -> Found,
) -> Found {
    let modifier_class = |name: &str| resolve_class(name).is_some_and(|class| modifier.classes.has(class));
    let next_class = |name: &str| resolve_class(name).is_some_and(|class| next.classes.has(class));
    run(lexeme_in(modifier, &modifier_class), lexeme_in(next, &next_class), fact_cell(fact))
}

fn log_genitive_row<S: Shape>(
    row: Row<S>,
    kind: &'static str,
    modifier: LexemeInput,
    next: LexemeInput,
) {
    log_row(row, |table, index| Logged::GenRow {
        table,
        index,
        kind,
        modifier: modifier.lemma.unwrap_or_default().to_owned(),
        next: next.lemma.unwrap_or_default().to_owned(),
    });
}

pub fn lookup_genitive_pair(
    modifier: LexemeInput,
    next: LexemeInput,
    head_holds: impl Fn(GenitivePairCond) -> bool,
) -> GenitivePair {
    let found = with_genitive_columns(modifier, next, &head_holds, |modifier, next, fact| {
        selected_row(GENITIVE_PAIR_REF, &GenitivePairRowIn { modifier, next, fact })
    });
    let Some(row) = found else { return UNLISTED_GENITIVE_PAIR };
    log_genitive_row(row, "pair", modifier, next);
    row.out()
}

pub fn lookup_genitive_drop(
    modifier: LexemeInput,
    next: LexemeInput,
    head_holds: impl Fn(GenitiveDropCond) -> bool,
) -> GenitiveDrop {
    let found = with_genitive_columns(modifier, next, &head_holds, |modifier, next, fact| {
        selected_row(GENITIVE_DROP_REF, &GenitiveDropRowIn { modifier, next, fact })
    });
    let Some(row) = found else { return UNLISTED_GENITIVE_DROP };
    log_genitive_row(row, "drop", modifier, next);
    row.out()
}

pub fn lookup_koto_head(head_holds: impl Fn(KotoHeadCond) -> bool) -> KotoHead {
    let input = KotoHeadRowIn { fact: fact_cell(&head_holds) };
    let Some(row) = selected_row(KOTO_HEAD_REF, &input) else { return UNLISTED_KOTO_HEAD };
    log_row(row, |table, index| Logged::KotoRow { table, index });
    row.out()
}

pub fn lookup_koto_role(kind: KotoHead, head_holds: impl Fn(KotoRoleCond) -> bool) -> KotoOutcome {
    let input = KotoRoleRowIn { kind: EnumIn::Value(kind), fact: fact_cell(&head_holds) };
    let Some(row) = selected_row(KOTO_ROLE_REF, &input) else { return UNLISTED_KOTO_OUTCOME };
    log_row(row, |table, index| Logged::KotoRow { table, index });
    row.out()
}

pub fn lookup_koto_word(slot: KotoWordSlot, kind: KotoHead) -> Option<KotoWord> {
    let input = KotoWordRowIn {
        slot: EnumIn::Value(slot),
        kind: EnumIn::Value(kind),
    };
    let row = selected_row(KOTO_WORD_REF, &input)?;
    log_row(row, |table, index| Logged::KotoRow { table, index });
    Some(row.out())
}

pub fn lookup_tame_role_bare(head_holds: impl Fn(TameRoleCond) -> bool) -> Option<TameRole> {
    let input = TameRoleBareRowIn { fact: fact_cell(&head_holds) };
    let row = selected_row(TAME_ROLE_BARE_REF, &input)?;
    log_row(row, |table, index| Logged::RoleRow { table, index });
    Some(row.out())
}

pub fn lookup_tame_role_function(function: &[Token]) -> Option<TameRole> {
    let input = TameRoleFunctionRowIn { window: TokensIn::of(function) };
    let row = selected_row(TAME_ROLE_FUNCTION_REF, &input)?;
    log_row(row, |table, index| Logged::RoleRow { table, index });
    Some(row.out())
}

pub fn lookup_de_mo_pronoun(role: DeMoRole, lemma: &str) -> Option<&'static str> {
    let input = DeMoPronounRowIn { lemma, role: EnumIn::Value(role) };
    let row = selected_row(DE_MO_PRONOUN_REF, &input)?;
    let Realization::Word(word) = row.out() else { return None };
    log_row(row, |table, index| Logged::RoleRow { table, index });
    Some(word)
}

pub fn lookup_de_mo_head(
    function: DeMoShape,
    head: &Token,
    head_holds: impl Fn(DeMoHeadCond) -> bool,
) -> Option<DeMoHeadKind> {
    let input = DeMoHeadRowIn {
        function: EnumIn::Value(function),
        head: Some(head),
        fact: fact_cell(&head_holds),
    };
    let row = selected_row(DE_MO_HEAD_REF, &input)?;
    log_row(row, |table, index| Logged::RoleRow { table, index });
    Some(row.out())
}

pub fn lookup_pronoun_de(
    head: &Token,
    tail: &[Token],
    head_holds: impl Fn(PronounDeCond) -> bool,
    quote_holds: impl Fn(QuoteNextCond) -> bool,
) -> Option<&'static str> {
    let input = PronounDeRowIn {
        head: Some(head),
        tail: TokensIn::of(tail),
        fact: fact_cell(&head_holds),
        quote: fact_cell(&quote_holds),
    };
    let row = selected_row(PRONOUN_DE_REF, &input)?;
    let Realization::Word(word) = row.out() else { return None };
    Some(word)
}

pub fn lookup_place_de_tail(
    locative: &str,
    series: &str,
    tail: &[Token],
    quote_holds: impl Fn(QuoteNextCond) -> bool,
) -> Option<&'static str> {
    let tail = TokensIn::of(tail);
    let input = PlaceDeTailRowIn { locative, series, tail, quote: fact_cell(&quote_holds) };
    let row = selected_row(PLACE_DE_TAIL_REF, &input)?;
    let Realization::Word(suffix) = row.out() else { return None };
    Some(suffix)
}

pub fn lookup_bracket_josa(tail: &[Token]) -> Option<(&'static str, &'static str)> {
    let input = BracketJosaRowIn { tail: TokensIn::of(tail) };
    let row = selected_row(BRACKET_JOSA_REF, &input)?;
    let Realization::Attached { with_coda, without_coda } = row.out() else { return None };
    Some((with_coda, without_coda))
}

fn first_ni_frame(next: &NextVerb, head: Option<FactsIn<HeadCond>>) -> Option<CaseRole> {
    let head_decided = head.is_some();
    with_verb_columns(next, |verb_facts, verb_cond| {
        let probe = CaseFrameRowProbe {
            particle: Some(EnumIn::Value(CaseParticle::Ni)),
            verb: Some(verb_facts),
            verb_cond: Some(verb_cond),
            head,
        };
        for row in table_eval::matching(CASE_FRAME_REF, &probe) {
            match row.out() {
                CaseResult::NoChange
                    if head_decided || row.is_free(CaseFrameRow::HEAD) =>
                {
                    return None;
                }
                CaseResult::Role { role, .. } if role.is_ni_frame() => return Some(role),
                _ => {}
            }
        }
        None
    })
}

pub fn verb_frame(next: &NextVerb) -> Option<CaseRole> {
    first_ni_frame(&next.with_adjacent_governor(), None)
}

pub fn head_ni_frame(
    next: &NextVerb,
    head_at: Option<&HeadAt>,
    head_holds: impl Fn(HeadAtom) -> bool,
) -> Option<CaseRole> {
    let fact = |cond: HeadCond| head_holds(HeadAtom::Cond(cond));
    let class = |name: &str| resolve_class(name).is_some_and(|class| head_holds(HeadAtom::Class(class)));
    let head = FactsIn { lemma: None, head: head_at, fact: &fact, class: &class };
    first_ni_frame(&next.with_adjacent_governor(), Some(head))
}

fn directive_rows() -> impl Iterator<Item = (usize, Row<CaseFrameRow>)> {
    table_eval::rows(CASE_FRAME_REF).enumerate()
}

pub fn role_realize(role: CaseRole) -> Option<(usize, VerbRealize)> {
    directive_rows().find_map(|(index, row)| match row.out() {
        CaseResult::Role { role: found, realize: Some(realize) } if found == role => {
            Some((index, realize))
        }
        _ => None,
    })
}

fn lists_lemma(row: Row<CaseFrameRow>, lemma: &str) -> bool {
    term_atoms(row.atom_terms(CaseFrameRow::VERB)).any(|atom| {
        !atom.negated && lemma_patterns(atom).iter().any(|pat| table_eval::lemma_key_hit(pat, lemma))
    })
}

pub fn lemma_realize(particle: CaseParticle, lemma: &str) -> Option<(usize, VerbRealize)> {
    directive_rows().find_map(|(index, row)| {
        let listed_particle = row.enums(CaseFrameRow::PARTICLE).lists(particle);
        let listed = listed_particle && lists_lemma(row, lemma);
        let realize = match row.out() {
            CaseResult::Role { realize, .. } => realize,
            CaseResult::NoChange => None,
        };
        listed.then_some(realize).flatten().map(|realize| (index, realize))
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Via {
    Table,
    QuoteIdiom,
    NameQuote,
    Base,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    index: usize,
    particle: &'static str,
    lemma: String,
    via: Via,
}

#[derive(Clone, Debug)]
pub(crate) enum Logged {
    Case(Entry),
    FromRow { index: usize, lemma: String },
    DeRow { table: &'static TableIR, index: usize, lemma: String },
    GenRow { table: &'static TableIR, index: usize, kind: &'static str, modifier: String, next: String },
    KotoRow { table: &'static TableIR, index: usize },
    RoleRow { table: &'static TableIR, index: usize },
    Particle { table: &'static TableIR, index: usize },
    DeRole { site: u32, keys: String },
    ToRole { site: u32, keys: String },
}

fn same_table(left: &TableIR, right: &TableIR) -> bool {
    std::ptr::eq(left, right)
}

impl PartialEq for Logged {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Case(left), Self::Case(right)) => left == right,
            (
                Self::FromRow { index: left_index, lemma: left_lemma },
                Self::FromRow { index: right_index, lemma: right_lemma },
            ) => left_index == right_index && left_lemma == right_lemma,
            (
                Self::DeRow { table: left_table, index: left_index, lemma: left_lemma },
                Self::DeRow { table: right_table, index: right_index, lemma: right_lemma },
            ) => {
                same_table(left_table, right_table)
                    && left_index == right_index
                    && left_lemma == right_lemma
            }
            (
                Self::GenRow {
                    table: left_table,
                    index: left_index,
                    kind: left_kind,
                    modifier: left_modifier,
                    next: left_next,
                },
                Self::GenRow {
                    table: right_table,
                    index: right_index,
                    kind: right_kind,
                    modifier: right_modifier,
                    next: right_next,
                },
            ) => {
                same_table(left_table, right_table)
                    && left_index == right_index
                    && left_kind == right_kind
                    && left_modifier == right_modifier
                    && left_next == right_next
            }
            (
                Self::KotoRow { table: left_table, index: left_index },
                Self::KotoRow { table: right_table, index: right_index },
            )
            | (
                Self::RoleRow { table: left_table, index: left_index },
                Self::RoleRow { table: right_table, index: right_index },
            )
            | (
                Self::Particle { table: left_table, index: left_index },
                Self::Particle { table: right_table, index: right_index },
            ) => same_table(left_table, right_table) && left_index == right_index,
            (
                Self::DeRole { site: left_site, keys: left_keys },
                Self::DeRole { site: right_site, keys: right_keys },
            ) => left_site == right_site && left_keys == right_keys,
            _ => false,
        }
    }
}

static STATS_ON: AtomicBool = AtomicBool::new(false);
static VIA_QUOTE_IDIOM_HITS: AtomicU64 = AtomicU64::new(0);
static VIA_NAME_QUOTE_HITS: AtomicU64 = AtomicU64::new(0);

pub fn set_stats(on: bool) {
    STATS_ON.store(on, Ordering::Relaxed);
}

pub fn stats_enabled() -> bool {
    STATS_ON.load(Ordering::Relaxed)
}

pub fn begin_log(trace: bool) {
    let on = trace || STATS_ON.load(Ordering::Relaxed);
    boundary::begin_case_frame_log(on);
}

pub fn log_len() -> usize {
    boundary::case_frame_log_len()
}

pub fn truncate_log(len: usize) {
    boundary::truncate_case_frame_log(len);
}

fn push_logged_with(logged: impl FnOnce() -> Logged) {
    effects::emit_case_frame(logged);
}

fn push_entry(entry: impl FnOnce() -> Entry) {
    push_logged_with(|| Logged::Case(entry()));
}

fn key_label(key: GovernmentKey) -> String {
    key.text().unwrap_or_default().to_owned()
}

pub fn log_to_role(site: u32, keys: impl FnOnce() -> String) {
    push_logged_with(|| Logged::ToRole { site, keys: keys() });
}

pub fn log_de_role(site: u32, keys: impl FnOnce() -> String) {
    push_logged_with(|| Logged::DeRole { site, keys: keys() });
}

pub fn log_hit(hit: Hit, particle: CaseParticle, next: &NextVerb) {
    push_entry(|| Entry {
        index: hit.index,
        particle: <&str>::from(particle),
        lemma: key_label(next.lemma_text),
        via: Via::Table,
    });
}

pub fn log_via(index: usize, via: Via, particle: &'static str, lemma: &str) {
    push_entry(|| Entry { index, particle, lemma: lemma.to_owned(), via });
}

pub fn log_particle<S: Shape>(row: Row<S>) {
    log_row(row, |table, index| Logged::Particle { table, index });
}

fn base_role_name(row: Row<CaseBaseRow>) -> &'static str {
    <&str>::from(row.out())
}

fn frame_result_names(row: Row<CaseFrameRow>) -> (&'static str, &'static str) {
    match row.out() {
        CaseResult::Role { role, realize } => {
            (<&str>::from(role), realize.map_or("-", <&str>::from))
        }
        _ => ("none", "-"),
    }
}

fn lemma_label(lemma: &str) -> &str {
    if lemma.is_empty() { "-" } else { lemma }
}

fn count_entry(counters: &Index, entry: &Entry) {
    match entry.via {
        Via::Table => {
            counters.hits[entry.index].fetch_add(1, Ordering::Relaxed);
        }
        Via::Base => {
            counters.base_hits[entry.index].fetch_add(1, Ordering::Relaxed);
        }
        Via::QuoteIdiom => {
            VIA_QUOTE_IDIOM_HITS.fetch_add(1, Ordering::Relaxed);
        }
        Via::NameQuote => {
            VIA_NAME_QUOTE_HITS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

fn entry_line(entry: &Entry) -> String {
    let lemma = lemma_label(&entry.lemma);
    if entry.via == Via::Base {
        let row = table_eval::traced_row(CASE_BASE_REF, entry.index);
        let role = base_role_name(row);
        return format!("{TRACE_PREFIX}{} {} {} {} -", row.id(), entry.particle, lemma, role);
    }
    let row = table_eval::traced_row(CASE_FRAME_REF, entry.index);
    let via = match entry.via {
        Via::Table | Via::Base => "",
        Via::QuoteIdiom => " via=quote_idiom",
        Via::NameQuote => " via=name_quote",
    };
    let (role, realize) = frame_result_names(row);
    format!("{TRACE_PREFIX}{} {} {} {} {}{via}", row.id(), entry.particle, lemma, role, realize)
}

fn from_row_line(index: usize, lemma: &str) -> String {
    let row = table_eval::traced_row(FROM_SENSE_REF, index);
    format!("{FROM_TRACE_PREFIX}{} {} {}", row.id(), lemma_label(lemma), <&str>::from(row.out()))
}

fn de_row_line(table: &TableIR, index: usize, lemma: &str) -> String {
    let row = &table.rows[index];
    let kind = match row.result {
        ResultIR::DeKind(kind) => <&str>::from(kind),
        ResultIR::DeDefault(default) => <&str>::from(default),
        ResultIR::DeFinish(finish) => <&str>::from(finish),
        _ => "-",
    };
    format!("{DE_TRACE_PREFIX}{} {} {}", row.id, lemma_label(lemma), kind)
}

fn gen_row_line(table: &TableIR, index: usize, kind: &str, modifier: &str, next: &str) -> String {
    let row = &table.rows[index];
    let result = match row.result {
        ResultIR::GenitivePair(found) => <&str>::from(found),
        ResultIR::GenitiveDrop(found) => <&str>::from(found),
        _ => "-",
    };
    format!("{GEN_TRACE_PREFIX}{kind} {} {} {} {result}", row.id, lemma_label(modifier), lemma_label(next))
}

fn koto_row_line(table: &TableIR, index: usize) -> String {
    format!("{KOTO_TRACE_PREFIX}{} {}", table.id, table.rows[index].id)
}

fn role_row_line(table: &TableIR, index: usize) -> String {
    format!("{ROLE_TRACE_PREFIX}{} {}", table.id, table.rows[index].id)
}

fn particle_row_line(table: &TableIR, index: usize) -> String {
    format!("{PARTICLE_TRACE_PREFIX}{} {}", table.id, table.rows[index].id)
}

pub fn finish_log(trace: bool) -> Vec<String> {
    let Some(entries) = boundary::take_case_frame_log() else {
        return Vec::new();
    };
    let counters = index();
    let mut lines = Vec::new();
    for logged in entries {
        match logged {
            Logged::Case(entry) => {
                count_entry(counters, &entry);
                if trace {
                    lines.push(entry_line(&entry));
                }
            }
            Logged::FromRow { index, lemma } => {
                counters.from_hits[index].fetch_add(1, Ordering::Relaxed);
                if trace {
                    lines.push(from_row_line(index, &lemma));
                }
            }
            Logged::DeRow { table, index, lemma } => {
                if trace {
                    lines.push(de_row_line(table, index, &lemma));
                }
            }
            Logged::GenRow { table, index, kind, modifier, next } => {
                if trace {
                    lines.push(gen_row_line(table, index, kind, &modifier, &next));
                }
            }
            Logged::KotoRow { table, index } => {
                if trace {
                    lines.push(koto_row_line(table, index));
                }
            }
            Logged::RoleRow { table, index } => {
                if trace {
                    lines.push(role_row_line(table, index));
                }
            }
            Logged::Particle { table, index } => {
                if trace {
                    lines.push(particle_row_line(table, index));
                }
            }
            Logged::DeRole { site, keys } => {
                if trace {
                    lines.push(format!("{}{site}\t{keys}", de_role::TRACE_PREFIX));
                }
            }
            Logged::ToRole { site, keys } => {
                if trace {
                    lines.push(format!("{}{site}\t{keys}", to_role::TRACE_PREFIX));
                }
            }
        }
    }
    lines
}

fn row_hits<S: Shape>(
    table: TableRef<S>,
    hits: &[AtomicU64],
) -> impl Iterator<Item = (&'static str, &AtomicU64)> {
    table_eval::rows(table).map(|row| row.id()).zip(hits)
}

pub fn stats_report() -> String {
    let counters = index();
    let mut text = String::from("#case-frame-stats row\tcount\n");
    let mut total = 0u64;
    let listed = row_hits(CASE_BASE_REF, &counters.base_hits)
        .chain(row_hits(CASE_FRAME_REF, &counters.hits))
        .chain(row_hits(FROM_SENSE_REF, &counters.from_hits));
    for (id, hits) in listed {
        let count = hits.load(Ordering::Relaxed);
        total += count;
        text.push_str(&format!("{id}\t{count}\n"));
    }
    text.push_str(&format!("total\t{total}\n"));
    text.push_str(&format!(
        "via=quote_idiom\t{}\nvia=name_quote\t{}\n",
        VIA_QUOTE_IDIOM_HITS.load(Ordering::Relaxed),
        VIA_NAME_QUOTE_HITS.load(Ordering::Relaxed)
    ));
    text
}
