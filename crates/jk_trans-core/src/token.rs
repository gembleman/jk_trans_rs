use crate::ja_form::{CForm, JaForm};
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::{Arc, OnceLock, RwLock};
use std::thread::LocalKey;

use crate::MecabError;
use crate::fast_hash::HashMap;
use crate::semantic_class::{self, SemClass};
use crate::symbols::SymbolId;
use jk_trans_text::kana_char::katakana_to_hiragana;
pub use crate::lemma::Lemma;
pub use crate::token_text::TokenText;

const MAX_INTERNED: usize = 10_000;

type LocalInterned<Value> = RefCell<HashMap<&'static str, Value>>;

struct InternTable<Value: 'static> {
    shared: OnceLock<RwLock<HashMap<&'static str, Value>>>,
}

impl<Value: Copy + 'static> InternTable<Value> {
    const fn new() -> Self {
        Self { shared: OnceLock::new() }
    }

    fn found(table: &HashMap<&'static str, Value>, text: &str) -> Option<(&'static str, Value)> {
        table.get_key_value(text).map(|(key, value)| (*key, *value))
    }

    fn intern(
        &self,
        local: &'static LocalKey<LocalInterned<Value>>,
        text: &str,
        make: impl FnOnce(&'static str, usize) -> Value,
    ) -> Result<Value, MecabError> {
        if let Some(found) = local.with(|local| local.borrow().get(text).copied()) {
            return Ok(found);
        }
        let table = self.shared.get_or_init(|| RwLock::new(HashMap::default()));
        let poisoned = || MecabError::new("token intern table lock is poisoned");
        let existing = table.read().map(|guard| Self::found(&guard, text)).map_err(|_| poisoned())?;
        let (key, value) = match existing {
            Some(found) => found,
            None => {
                let mut guard = table.write().map_err(|_| poisoned())?;
                match Self::found(&guard, text) {
                    Some(found) => found,
                    None => {
                        if guard.len() >= MAX_INTERNED {
                            return Err(MecabError::new(format!(
                                "more than {MAX_INTERNED} kinds of token metadata (part of speech, inflected form): {text:?}"
                            )));
                        }
                        let key: &'static str = Box::leak(text.to_owned().into_boxed_str());
                        let value = make(key, guard.len());
                        guard.insert(key, value);
                        (key, value)
                    }
                }
            }
        };
        local.with(|local| local.borrow_mut().insert(key, value));
        Ok(value)
    }
}

fn leak<Value: 'static>(value: Value) -> &'static Value {
    Box::leak(Box::new(value))
}

static INTERNED: InternTable<&'static str> = InternTable::new();

thread_local! {
    static LOCAL_INTERNED: LocalInterned<&'static str> = RefCell::new(HashMap::default());
}

fn dense_id_after(assigned: usize) -> u16 {
    u16::try_from(assigned + 1).expect("dense number exceeds u16")
}

pub fn intern(value: &str) -> Result<&'static str, MecabError> {
    if value.is_empty() {
        return Ok("");
    }
    INTERNED.intern(&LOCAL_INTERNED, value, |leaked, _| leaked)
}

pub struct ClassEntry<Class> {
    pub name: &'static str,
    pub prefixes: &'static [&'static str],
    pub class: Class,
}

macro_rules! bit_classes {
    (
        $class:ident($repr:ty), $entries:ident, $bit:ident, $module:ident, $class_of_vis:vis fn $class_of:ident;
        $($name:ident => [$($prefix:literal),+ $(,)?]),* $(,)?
    ) => {
        bitflags::bitflags! {
            #[derive(Clone, Copy, Debug, Eq, PartialEq)]
            pub struct $class: $repr {
                $(const $name = 1 << $bit::$name as u32;)*
            }
        }

        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        #[repr(u32)]
        enum $bit {
            $($name),*
        }

        pub mod $module {
            use super::$class;

            $(pub const $name: $class = $class::$name;)*
        }

        pub static $entries: &[ClassEntry<$class>] = &[
            $(ClassEntry { name: stringify!($name), prefixes: &[$($prefix),+], class: $module::$name },)*
        ];

        $class_of_vis fn $class_of(text: &str) -> $repr {
            let matching = $entries.iter().filter(|entry| entry.prefixes.iter().any(|prefix| text.starts_with(prefix)));
            matching.fold(0, |class, entry| class | entry.class.bits())
        }
    };
}

macro_rules! pos_bit_classes {
    ($($entries:tt)*) => {
        bit_classes! { PosClass(u128), POS_ENTRIES, PosBit, pos, pub fn class_of; $($entries)* }
    };
}

jk_trans_rules_ir::with_pos_classes!(pos_bit_classes);

impl PosClass {
    pub fn of_prefix(prefix: &str) -> Option<PosClass> {
        POS_ENTRIES.iter().find(|entry| entry.prefixes == [prefix]).map(|entry| entry.class)
    }
}

#[derive(Debug)]
pub struct PosInfo {
    text: &'static str,
    class: u128,
    id: u16,
}

static EMPTY_POS: PosInfo = PosInfo { text: "", class: 0, id: 0 };

static POS_INTERNED: InternTable<&'static PosInfo> = InternTable::new();

thread_local! {
    static LOCAL_POS: LocalInterned<&'static PosInfo> = RefCell::new(HashMap::default());
}

#[derive(Clone, Copy)]
pub struct Pos(&'static PosInfo);

impl Pos {
    pub fn of(text: &str) -> Pos {
        Self::intern(text).expect("part of speech intern")
    }

    pub fn intern(text: &str) -> Result<Pos, MecabError> {
        if text.is_empty() {
            return Ok(Pos(&EMPTY_POS));
        }
        let info = POS_INTERNED.intern(&LOCAL_POS, text, |leaked, assigned| {
            leak(PosInfo { text: leaked, class: class_of(text), id: dense_id_after(assigned) })
        })?;
        Ok(Pos(info))
    }

    #[inline(always)]
    pub fn as_str(self) -> &'static str {
        self.0.text
    }

    #[inline(always)]
    pub fn class(self) -> u128 {
        self.0.class
    }

    #[inline(always)]
    pub fn dense_id(&self) -> u16 {
        self.0.id
    }
}

macro_rules! interned_text_traits {
    ($ty:ident) => {
        impl std::ops::Deref for $ty {
            type Target = str;

            #[inline(always)]
            fn deref(&self) -> &str {
                self.0.text
            }
        }

        impl std::fmt::Debug for $ty {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                std::fmt::Debug::fmt(self.0.text, formatter)
            }
        }

        impl std::fmt::Display for $ty {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(self.0.text)
            }
        }

        impl PartialEq for $ty {
            #[inline]
            fn eq(&self, other: &$ty) -> bool {
                std::ptr::eq(self.0, other.0) || self.0.text == other.0.text
            }
        }

        impl Eq for $ty {}
    };
}

impl Default for Pos {
    fn default() -> Self {
        Pos(&EMPTY_POS)
    }
}

interned_text_traits!(Pos);

impl std::hash::Hash for Pos {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.text.hash(state);
    }
}

impl PartialEq<str> for Pos {
    fn eq(&self, other: &str) -> bool {
        self.0.text == other
    }
}

impl PartialEq<&str> for Pos {
    fn eq(&self, other: &&str) -> bool {
        self.0.text == *other
    }
}

impl PartialEq<Pos> for &str {
    fn eq(&self, other: &Pos) -> bool {
        *self == other.0.text
    }
}

impl PartialEq<Pos> for str {
    fn eq(&self, other: &Pos) -> bool {
        self == other.0.text
    }
}

bit_classes! {
    CTypeClass(u64), CTYPE_ENTRIES, CTypeBit, ctype, fn ctype_class_of;
    GODAN => ["五段"],
    SHIMO_ICHIDAN => ["下一段"],
    MODERN_ICHIDAN => ["上一段", "下一段"],
    KA_IRREGULAR => ["カ行変格"],
    SA_IRREGULAR => ["サ行変格"],
    CLASSICAL => ["文語"],
    GODAN_KA => ["五段-カ行"],
    GODAN_SA => ["五段-サ行"],
    GODAN_RA => ["五段-ラ行"],
    GODAN_WA_A => ["五段-ワア行"],
    SHIMO_ICHIDAN_RA => ["下一段-ラ行"],
    AUX_JA => ["助動詞-ジャ"],
    AUX_RERU => ["助動詞-レル"],
    AUX_TAI => ["助動詞-タイ"],
    AUX_NU => ["助動詞-ヌ"],
    AUX_MASU => ["助動詞-マス"],
    CLASSICAL_AUX_RI => ["文語助動詞-リ"],
    VERB_LIKE => ["五段", "上一段", "下一段", "カ行変格", "サ行変格", "助動詞-レル"],
}

#[derive(Debug)]
pub struct CTypeInfo {
    text: &'static str,
    class: u64,
    id: u16,
}

static CTYPE_INTERNED: InternTable<&'static CTypeInfo> = InternTable::new();

thread_local! {
    static LOCAL_CTYPE: LocalInterned<&'static CTypeInfo> = RefCell::new(HashMap::default());
}

#[derive(Clone, Copy)]
pub struct CType(&'static CTypeInfo);

impl CType {
    pub const EMPTY: CType = CType(&CTypeInfo { text: "", class: 0, id: 0 });

    pub fn of(text: &str) -> CType {
        Self::intern(text).expect("conjugation type intern")
    }

    pub fn intern(text: &str) -> Result<CType, MecabError> {
        if text.is_empty() {
            return Ok(Self::EMPTY);
        }
        let info = CTYPE_INTERNED.intern(&LOCAL_CTYPE, text, |leaked, assigned| {
            leak(CTypeInfo { text: leaked, class: ctype_class_of(text), id: dense_id_after(assigned) })
        })?;
        Ok(CType(info))
    }

    #[inline(always)]
    pub fn as_str(self) -> &'static str {
        self.0.text
    }

    #[inline(always)]
    pub fn dense_id(&self) -> u16 {
        self.0.id
    }

    #[inline(always)]
    pub fn is(self, class: CTypeClass) -> bool {
        self.0.class & class.bits() != 0
    }

    pub fn godan_row(self) -> Option<&'static str> {
        self.0.text.strip_prefix("五段-")
    }
}

impl Default for CType {
    fn default() -> Self {
        Self::EMPTY
    }
}

interned_text_traits!(CType);

#[derive(Clone, Default, Eq, PartialEq)]
pub struct Token {
    pub surface: TokenText,
    pub mecab_surface: Option<TokenText>,
    pub lemma: Lemma,
    pub pos: Pos,
    pub conjugation_type: CType,
    pub form: CForm,
    pub kana: Arc<str>,
    pub lemma_kana: Arc<str>,
    pub pron: Arc<str>,
    pub goshu: &'static str,
    pub orth_base: Arc<str>,
    pub mark: TokenMark,
}

const DEBUG_FORM_FIELD: &str = "conjugation_form";

const E_ROW_TO_U_ROW: [(char, char); 9] = [
    ('え', 'う'),
    ('け', 'く'),
    ('げ', 'ぐ'),
    ('せ', 'す'),
    ('て', 'つ'),
    ('ね', 'ぬ'),
    ('べ', 'ぶ'),
    ('め', 'む'),
    ('れ', 'る'),
];

pub fn e_row_to_u_row(e_row: char) -> Option<char> {
    E_ROW_TO_U_ROW.iter().find(|&&(e, _)| e == e_row).map(|&(_, u_row)| u_row)
}

pub fn e_row_end_to_u_row(surface: &str) -> Option<String> {
    let last = surface.chars().next_back()?;
    let u_row = e_row_to_u_row(last)?;
    Some(format!("{}{u_row}", &surface[..surface.len() - last.len_utf8()]))
}

const I_ROW_TO_U_ROW: [(char, char); 9] = [
    ('い', 'う'),
    ('き', 'く'),
    ('ぎ', 'ぐ'),
    ('し', 'す'),
    ('ち', 'つ'),
    ('に', 'ぬ'),
    ('び', 'ぶ'),
    ('み', 'む'),
    ('り', 'る'),
];

pub fn verb_bases_of_renyou(surface: &str) -> Vec<String> {
    let Some(last) = surface.chars().next_back() else {
        return Vec::new();
    };
    let stem = &surface[..surface.len() - last.len_utf8()];
    let godan = I_ROW_TO_U_ROW.iter().find(|&&(i, _)| i == last).map(|&(_, u)| format!("{stem}{u}"));
    let ichidan = (godan.is_some() || e_row_to_u_row(last).is_some() || "じぜで".contains(last))
        .then(|| format!("{surface}{ICHIDAN_DICTIONARY_ENDING}"));
    godan.into_iter().chain(ichidan).collect()
}

pub fn godan_base_of_passive_renyou(surface: &str) -> Option<String> {
    let irrealis = surface.strip_suffix('れ')?;
    let last = irrealis.chars().next_back()?;
    let row = godan_row_of_irrealis(last)?;
    Some(format!("{}{}", &irrealis[..irrealis.len() - last.len_utf8()], row.dictionary))
}

fn u_row_to_e_row(u_row: char) -> Option<char> {
    E_ROW_TO_U_ROW.iter().find(|&&(_, u)| u == u_row).map(|&(e_row, _)| e_row)
}

pub struct PotentialOrthography<'a> {
    pub potential: &'a str,
    pub base: String,
}

pub struct GodanRow {
    pub irrealis: char,
    pub dictionary: char,
    pub conjugation_type: &'static str,
}

static GODAN_ROWS: [GodanRow; 8] = [
    GodanRow { irrealis: 'わ', dictionary: 'う', conjugation_type: "五段-ワア行" },
    GodanRow { irrealis: 'か', dictionary: 'く', conjugation_type: "五段-カ行" },
    GodanRow { irrealis: 'が', dictionary: 'ぐ', conjugation_type: "五段-ガ行" },
    GodanRow { irrealis: 'た', dictionary: 'つ', conjugation_type: "五段-タ行" },
    GodanRow { irrealis: 'な', dictionary: 'ぬ', conjugation_type: "五段-ナ行" },
    GodanRow { irrealis: 'ば', dictionary: 'ぶ', conjugation_type: "五段-バ行" },
    GodanRow { irrealis: 'ま', dictionary: 'む', conjugation_type: "五段-マ行" },
    GodanRow { irrealis: 'ら', dictionary: 'る', conjugation_type: "五段-ラ行" },
];

pub fn godan_row_of_irrealis(kana: char) -> Option<&'static GodanRow> {
    GODAN_ROWS.iter().find(|row| row.irrealis == kana)
}

pub fn godan_row_of_dictionary(kana: char) -> Option<&'static GodanRow> {
    GODAN_ROWS.iter().find(|row| row.dictionary == kana)
}

const CAUSATIVE_STEM_KANA: char = 'せ';
const SA_IRREALIS_KANA: char = 'さ';
const ICHIDAN_DICTIONARY_ENDING: &str = "る";
const SAHEN_DICTIONARY_ENDING: &str = "する";
const IMPRESSION_LEMMA: &str = "ように思う_같다";
const PEJORATIVE_PERSON_LEMMA: &str = "奴";

fn causative_source_forms(surface: &str) -> Vec<String> {
    let Some(stem) = surface.strip_suffix(CAUSATIVE_STEM_KANA) else {
        return Vec::new();
    };
    let Some(last) = stem.chars().next_back() else {
        return Vec::new();
    };
    let root = &stem[..stem.len() - last.len_utf8()];
    if last == SA_IRREALIS_KANA {
        return vec![
            format!("{root}{ICHIDAN_DICTIONARY_ENDING}"),
            format!("{root}{SAHEN_DICTIONARY_ENDING}"),
        ];
    }
    godan_row_of_irrealis(last)
        .map(|row| format!("{root}{}", row.dictionary))
        .into_iter()
        .collect()
}

impl std::fmt::Debug for Token {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Token")
            .field("surface", &self.surface)
            .field("lemma", &self.lemma)
            .field("pos", &self.pos)
            .field("conjugation_type", &self.conjugation_type)
            .field(DEBUG_FORM_FIELD, &self.form)
            .field("kana", &self.kana)
            .field("goshu", &self.goshu)
            .field("orth_base", &self.orth_base)
            .field("mark", &self.mark)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TokenMark {
    pub moved_comma: bool,
    pub before_neg: bool,
    pub drop: Option<&'static str>,
    pub drop_mark: char,
    pub drop_len: u8,
    pub kana_name: bool,
    pub body_name: bool,
    pub in_longer_word: bool,
    pub humble_pronoun: bool,
    pub retag: Option<RetagMark>,
    pub stutter: Option<StutterMark>,
    pub stutter_filler: bool,
    pub place_unit: Option<PlaceUnit>,
    pub absorbed_negation: bool,
    pub collocation: bool,
    pub elongated: bool,
    pub big_vowel: bool,
    pub long_mark: bool,
    pub teiru_resultative: bool,
    pub teiru_present: Option<TeiruPresentSource>,
    pub teiru_past_completed: bool,
    pub te_link: Option<TeLink>,
    pub modifies_past_comma: bool,
    pub ends_before_space: bool,
    pub de_role: Option<DeRole>,
    pub rareru: Option<RareruReading>,
    pub to_role: Option<ToRole>,
    pub genitive: Option<GenitiveMark>,
    pub placeholder: bool,
    hou: HouSense,
    hou_reading: HouReading,
    lexical_choice: Option<LexicalChoice>,
    pub gloss: Option<crate::gloss_choice::GlossDecision>,
    pub repeated_potential: bool,
    pub object_potential: bool,
    pub own_error: Option<crate::own_error::OwnErrorDecision>,
    pub table_name: TableName,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LexicalChoice {
    key: &'static str,
    grammar_token: usize,
}

impl LexicalChoice {
    pub fn new(key: &'static str, grammar_token: usize) -> Self {
        Self { key, grammar_token }
    }

    pub fn key(self) -> &'static str {
        self.key
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HouCopulaSettle {
    #[default]
    NotComputed,
    OutsideFrame,
    NoEvidence,
    Person,
    Degree,
}

pub const COLLOCATION_MARK_NAME: &str = "collocation";
pub const ELONGATED_MARK_NAME: &str = "elongated";
pub const HOU_PERSON_MARK_NAME: &str = "hou_person";
pub const HOU_SIDE_MARK_NAME: &str = "hou_side";

impl TokenMark {
    pub fn is_named(&self, name: &str) -> bool {
        self.retag.is_some_and(|retag| <&str>::from(retag) == name)
            || (self.collocation && name == COLLOCATION_MARK_NAME)
            || (self.elongated && name == ELONGATED_MARK_NAME)
            || (self.big_vowel && name == crate::rewrite_ir::BIG_VOWEL_MARK_NAME)
            || self.hou.mark_name() == Some(name)
    }

    pub fn hou(&self) -> HouSense {
        self.hou
    }

    pub fn set_hou(&mut self, sense: HouSense, source: HouSource) {
        if self.hou == sense {
            return;
        }
        self.hou = sense;
        self.hou_reading.source = match sense {
            HouSense::Unknown => HouSource::None,
            HouSense::Person | HouSense::Side => source,
        };
    }

    pub fn hou_reading(&self) -> HouReading {
        self.hou_reading
    }

    pub fn set_hou_degree(&mut self, degree: HouCopulaSettle) {
        self.hou_reading.degree = degree;
    }

    pub fn set_hou_settled(&mut self, settled: HouSettled) {
        self.hou_reading.settled = Some(settled);
    }

    pub fn lexical_choice(&self) -> Option<LexicalChoice> {
        self.lexical_choice
    }

    pub fn set_lexical_choice(&mut self, choice: Option<LexicalChoice>) {
        self.lexical_choice = choice;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GenitiveMark {
    Keep,
    Drop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeRole {
    pub partial_bits: u32,
    pub site: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ToRole {
    pub quote_bits: u32,
    pub condition_bits: u32,
    pub site: u32,
    pub quote_form: bool,
    pub condition_form: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TeLink {
    Series,
    Cause,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RareruReading {
    Ability,
    Other,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TeiruPresentSource {
    Model,
    DominantKey,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HouSource {
    #[default]
    None,
    Classifier,
    Rule(&'static str),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HouPersonEvidence {
    #[default]
    None,
    Mark,
    HonorificPredicate,
    Copula,
    CompoundClass,
    KataDemonstrative,
}

impl HouPersonEvidence {
    pub fn reads_person(self) -> bool {
        matches!(
            self,
            Self::Mark | Self::HonorificPredicate | Self::Copula | Self::CompoundClass
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HouComparison {
    pub settle_veto: bool,
    pub yori: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HouSettled {
    pub sense: HouSense,
    pub person_evidence: HouPersonEvidence,
    pub person_settled: bool,
    pub comparison: HouComparison,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HouReading {
    pub source: HouSource,
    pub degree: HouCopulaSettle,
    pub settled: Option<HouSettled>,
}

impl HouReading {
    pub fn sense(self) -> Option<HouSense> {
        self.settled.map(|settled| settled.sense)
    }

    pub fn person_settled(self) -> Option<bool> {
        self.settled.map(|settled| settled.person_settled)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HouSense {
    Person,
    Side,
    #[default]
    Unknown,
}

impl HouSense {
    pub fn mark_name(self) -> Option<&'static str> {
        match self {
            Self::Person => Some(HOU_PERSON_MARK_NAME),
            Self::Side => Some(HOU_SIDE_MARK_NAME),
            Self::Unknown => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TableName {
    #[default]
    None,
    Translit,
    Kanon,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlaceUnit {
    Merged,
    ReadingOverride,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum RetagMark {
    TokoroYangbo,
    DeSuru,
    EmbeddedNegation,
    OldManJa,
    MoveVerb,
    DerivedNominal,
    Cognition,
    SaidVerb,
    RenyouNoun,
    Colloquial,
    Polite,
    ReSuDesu,
    IndirectQuestion,
    CauseTe,
    ElongationTilde,
    Literary,
    PostpositionFrame,
    ShopHost,
    PersonHost,
    AlternationClose,
    StatedNoun,
    Wondering,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StutterMark {
    Start { repeat: usize, literal: bool },
    InterjectionSkip,
}

pub fn is_sugi_shape_noun(token: &Token) -> bool {
    token.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        || token.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TeWa {
    pub len: usize,
    pub contracted: bool,
}

pub fn te_wa_at(tokens: &[Token], index: usize) -> Option<TeWa> {
    let head = tokens.get(index)?;
    if head.is_te_wa_fused() {
        return Some(TeWa { len: 1, contracted: true });
    }
    let next = tokens.get(index + 1);
    let wa_follows = next.is_some_and(|wa| wa.is_lemma(pos::BINDING_PARTICLE, "は"));
    (wa_follows && head.is_te_de()).then_some(TeWa { len: 2, contracted: false })
}

pub fn chai_nai_iru_at(tokens: &[Token], index: usize) -> bool {
    let Some([cha, i, nai, rest @ ..]) = tokens.get(index..) else {
        return false;
    };
    let no_follows = rest.first().is_some_and(|no| no.is(pos::PARTICLE) && no.surface.as_ref() == "の");
    cha.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(cha.surface.sym(), SemClass::ChaAuxiliarySurface)
        && i.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
        && i.surface.as_ref() == "い"
        && i.form.is_plain(JaForm::Irrealis)
        && nai.is_lemma(pos::AUX_VERB, "ない")
        && (nai.form.is_plain(JaForm::Terminal) || (nai.form.is_plain(JaForm::Adnominal) && no_follows))
        && nai.has_nai_spelling()
}

pub fn joined_surface(tokens: &[Token]) -> Cow<'_, str> {
    match tokens {
        [only] => Cow::Borrowed(only.surface.as_ref()),
        _ => Cow::Owned(concatenated_surfaces(tokens.iter())),
    }
}

pub fn concatenated_surfaces<'a>(tokens: impl Iterator<Item = &'a Token> + Clone) -> String {
    let bytes = tokens.clone().map(|token| token.surface.len()).sum();
    let mut joined = String::with_capacity(bytes);
    joined.extend(tokens.map(|token| token.surface.as_ref()));
    joined
}

fn is_conjecture_spelling(surface: &str) -> bool {
    semantic_class::has(surface, SemClass::DarouBase)
}

fn is_polite_conjecture_spelling(surface: &str) -> bool {
    semantic_class::has(surface, SemClass::DeshouBase)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopulaForm {
    Plain,
    Polite,
    PlainPast,
    PolitePast,
    Conjecture,
    PoliteConjecture,
}

impl Token {
    pub fn new(surface: &str, pos: &'static str, lemma: &str) -> Self {
        Self {
            surface: surface.into(),
            lemma: lemma.into(),
            pos: Pos::of(pos),
            ..Self::default()
        }
    }

    pub fn mecab_key(&self) -> &str {
        self.mecab_surface.as_deref().unwrap_or(self.surface.as_str())
    }

    #[inline(always)]
    pub fn is(&self, class: PosClass) -> bool {
        self.pos.class() & class.bits() != 0
    }

    pub fn is_stutter_start(&self) -> bool {
        matches!(self.mark.stutter, Some(StutterMark::Start { .. }))
    }

    pub fn is_slot(&self) -> bool {
        self.is(pos::WHITESPACE)
    }

    pub fn is_vacant(&self) -> bool {
        self.surface.is_empty()
    }

    pub fn vacate(&mut self) {
        self.pos = pos!("空白");
        self.surface = "".into();
    }

    pub fn vacate_mark(&mut self) {
        self.pos = pos!("補助記号-一般");
        self.surface = "".into();
    }

    #[inline(always)]
    pub fn is_lemma(&self, class: PosClass, lemma: &str) -> bool {
        let text = if lemma.contains(crate::symbol_table::TAG_SEPARATOR) {
            self.lemma.as_str()
        } else {
            self.lemma.sense_free()
        };
        self.is(class) && text == lemma
    }

    #[inline(always)]
    pub fn is_surface(&self, class: PosClass, surface: &str) -> bool {
        self.is(class) && self.surface.as_ref() == surface
    }

    pub fn is_da_aux(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "だ")
    }

    pub fn is_ta_aux(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "た")
    }

    pub fn ends_predicate_clause(&self) -> bool {
        self.is_predicate_word()
            && self.form.function.ends_clause()
    }

    pub fn is_tame_noun(&self) -> bool {
        self.is_lemma(pos::NOUN, "為")
    }

    pub fn marks_potential(&self) -> bool {
        self.is_godan_potential_verb()
            || crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::PotentialMarker)
    }

    pub fn is_koto_noun(&self) -> bool {
        self.is_lemma(pos::NOUN, "事")
    }

    pub fn is_appearance_sou(&self) -> bool {
        self.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "そう-様態")
    }

    pub fn is_desu_aux(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "です")
    }

    pub fn is_da_or_desu_aux(&self) -> bool {
        self.is(pos::AUX_VERB) && self.has_da_or_desu_lemma()
    }

    pub fn has_desu_lemma(&self) -> bool {
        self.lemma.as_ref() == "です"
    }

    pub fn has_da_or_desu_lemma(&self) -> bool {
        semantic_class::has_exact_lemma(self, SemClass::DesuDaLemma)
    }

    pub fn has_pejorative_person_lemma(&self) -> bool {
        self.lemma_untagged() == PEJORATIVE_PERSON_LEMMA
    }

    pub fn has_bare_copula_spelling(&self) -> bool {
        self.has_da_or_desu_lemma() && semantic_class::has_sym(self.surface.sym(), SemClass::DaDesuSurface)
    }

    pub fn is_modern_dictionary_form(&self) -> bool {
        self.form.is_dictionary_form() && self.surface.ends_with('い')
    }

    pub fn is_fused_copula(&self) -> bool {
        self.is_da_aux() && self.form == CForm::CONTINUATIVE_FUSION
    }

    pub fn is_ja_copula(&self) -> bool {
        self.is_da_aux() && self.orth_base.as_ref() == "じゃ"
    }

    pub fn copula_form(&self) -> Option<CopulaForm> {
        if !self.is(pos::AUX_VERB) {
            return None;
        }
        let in_lemma_spelling = self.surface == self.lemma;
        let ends_clause = self.form.is_plain(JaForm::Terminal) || self.form.is_plain(JaForm::Adnominal);
        match (self.lemma.as_ref(), self.form) {
            ("だ", _) if in_lemma_spelling && ends_clause => Some(CopulaForm::Plain),
            ("です", _) if in_lemma_spelling && ends_clause => Some(CopulaForm::Polite),
            ("だ", CForm::CONTINUATIVE_SOKUONBIN) => Some(CopulaForm::PlainPast),
            ("です", form) if form.is_stem_continuative() => Some(CopulaForm::PolitePast),
            ("だ", form) if form.is(JaForm::Volitional) && is_conjecture_spelling(&self.surface) => {
                Some(CopulaForm::Conjecture)
            }
            ("です", form) if form.is(JaForm::Volitional) && is_polite_conjecture_spelling(&self.surface) => {
                Some(CopulaForm::PoliteConjecture)
            }
            _ => None,
        }
    }

    pub fn is_copula(&self, form: CopulaForm) -> bool {
        self.copula_form() == Some(form)
    }

    pub fn is_copula_past(&self) -> bool {
        matches!(self.copula_form(), Some(CopulaForm::PlainPast | CopulaForm::PolitePast))
    }

    pub fn is_copula_conjecture(&self) -> bool {
        matches!(self.copula_form(), Some(CopulaForm::Conjecture | CopulaForm::PoliteConjecture))
    }

    pub fn is_full_conjecture_volitional(&self) -> bool {
        self.is(pos::AUX_VERB)
            && self.form.is(JaForm::Volitional)
            && semantic_class::has_sym(self.surface.sym(), SemClass::FullConjectureSurface)
    }

    pub fn is_copula_volitional(&self) -> bool {
        self.is(pos::AUX_VERB)
            && self.form.is(JaForm::Volitional)
            && self.has_da_or_desu_lemma()
    }

    pub fn is_concessive_pair_host(&self) -> bool {
        self.form.is(JaForm::Volitional) || self.is_lemma(pos::AUX_VERB, "まい")
    }

    pub fn is_desu_volitional(&self) -> bool {
        self.is_desu_aux() && self.form.is(JaForm::Volitional)
    }

    pub fn is_desho_casual(&self) -> bool {
        self.is_desu_aux() && self.surface.as_ref() == "でしょ"
    }

    pub fn is_mo_closing_aux(&self) -> bool {
        self.is(pos::AUX_VERB)
            && semantic_class::has_exact_lemma(self, SemClass::MoClosingAuxLemma)
            && self.form.function.ends_clause()
    }

    pub fn is_explanatory_no(&self) -> bool {
        self.is(pos::NOMINALIZING_PARTICLE) && semantic_class::has_sym(self.surface.sym(), SemClass::ExplanatoryNoSurface)
    }

    pub fn opens_negated_copula(&self) -> bool {
        semantic_class::has_sym(self.surface.sym(), SemClass::NegatedCopulaOpenerSurface)
    }

    pub fn is_de_copula(&self) -> bool {
        self.is_da_aux() && self.surface.as_ref() == "で" && self.form.is_plain(JaForm::Continuative)
    }

    pub fn is_de_copula_or_case(&self) -> bool {
        self.is_de_copula() || self.is_surface(pos::CASE_PARTICLE, "で")
    }

    pub fn is_ja_copula_or_case(&self) -> bool {
        self.is_fused_copula()
            || (self.surface.as_ref() == "じゃ" && self.is_lemma(pos::CASE_PARTICLE, "で"))
    }

    pub fn is_dialect_copula(&self) -> bool {
        self.is(pos::AUX_VERB) && self.conjugation_type.is(ctype::AUX_JA) && self.form.is(JaForm::Terminal)
    }

    pub fn is_cause_te(&self) -> bool {
        self.mark.retag == Some(RetagMark::CauseTe)
    }

    pub fn is_literary(&self) -> bool {
        self.mark.retag == Some(RetagMark::Literary)
    }

    pub fn is_postposition_frame(&self) -> bool {
        self.mark.retag == Some(RetagMark::PostpositionFrame)
    }

    pub fn is_elongation_tilde(&self) -> bool {
        self.mark.retag == Some(RetagMark::ElongationTilde)
    }

    pub fn is_shop_host_honorific(&self) -> bool {
        self.mark.retag == Some(RetagMark::ShopHost)
    }

    pub fn is_person_host_honorific(&self) -> bool {
        self.mark.retag == Some(RetagMark::PersonHost)
    }

    pub fn is_stated_noun(&self) -> bool {
        self.mark.retag == Some(RetagMark::StatedNoun)
    }

    pub fn is_alternation_close(&self) -> bool {
        self.mark.retag == Some(RetagMark::AlternationClose)
    }

    pub fn hou_sense(&self) -> HouSense {
        self.mark.hou()
    }

    pub fn is_enumeration_to(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "と") || self.is_surface(pos::CONJUNCTIVE_PARTICLE, "と")
    }

    pub fn is_mitai_stem(&self) -> bool {
        self.is_lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "みたい")
    }

    pub fn is_te_de(&self) -> bool {
        self.is(pos::CONJUNCTIVE_PARTICLE)
            && (semantic_class::has_sym(self.surface.sym(), SemClass::TeDeSurface) || self.is_linking_kana_te())
    }

    pub fn is_word_joining_mark(&self) -> bool {
        semantic_class::has_sym(self.surface.sym(), SemClass::WordJoiningMark)
    }

    pub fn is_statement_final_particle(&self, previous: &Token) -> bool {
        self.is(pos::FINAL_PARTICLE)
            && !self.is_lemma(pos::FINAL_PARTICLE, "か")
            && !self.has_wave_dash()
            && !self.is_wondering_na_after(previous)
    }

    pub fn is_droppable_final_particle(&self) -> bool {
        semantic_class::has_sym(self.surface.sym(), SemClass::DroppableFinalParticle)
    }

    pub fn is_droppable_emphasis_final(&self, previous: &Token) -> bool {
        self.is_statement_final_particle(previous) && self.is_droppable_final_particle()
    }

    fn is_wondering_na_after(&self, previous: &Token) -> bool {
        self.is_lemma(pos::FINAL_PARTICLE, "な") && previous.is_lemma(pos::FINAL_PARTICLE, "か")
    }

    pub fn is_te_wa_fused(&self) -> bool {
        self.is_lemma(pos::CONJUNCTIVE_PARTICLE, "て")
            && semantic_class::has_sym(self.surface.sym(), SemClass::ChaAuxiliarySurface)
    }

    pub fn te_without_wa(&self) -> Token {
        let surface = if self.surface.as_ref() == "じゃ" { "で" } else { "て" };
        Token::new(surface, "助詞-接続助詞", "て")
    }

    fn is_linking_kana_te(&self) -> bool {
        self.lemma.as_ref() == "て" && self.surface.chars().count() == 1
    }

    pub fn is_kana_potential_of_godan(&self) -> bool {
        self.is(pos::VERB) && self.conjugation_type.is(ctype::SHIMO_ICHIDAN) && !self.lemma.sense_free().ends_with('る')
    }

    pub fn is_sugi_aux_verb(&self) -> bool {
        self.is(pos::VERB_NON_INDEPENDENT) && self.lemma_base() == "過ぎる"
    }

    pub fn is_preparatory_aux(&self) -> bool {
        self.is(pos::VERB_NON_INDEPENDENT) && self.lemma_base() == "置く"
    }

    pub fn is_benefactive_or_preparatory_aux(&self) -> bool {
        self.is_give_benefactive_aux() || self.is_receive_benefactive_aux() || self.is_preparatory_aux()
    }

    pub fn is_benefactive_verb(&self) -> bool {
        self.is(pos::VERB)
            && (self.has_give_benefactive_lemma()
                || self.has_receive_benefactive_lemma()
                || crate::semantic_class::has_sym(
                    self.lemma.sym(),
                    crate::semantic_class::SemClass::KudasaruGivingVerb,
                ))
    }

    pub fn has_continuative_surface(&self) -> bool {
        self.form.is_continuative_surface(self.conjugation_type.is(ctype::MODERN_ICHIDAN))
    }

    fn reads_as_lexical_potential_before(&self, next: Option<&Token>) -> bool {
        if self.form.is_dictionary_form() || self.form.is_stem_irrealis() || self.form.is(JaForm::Conditional) {
            return true;
        }
        self.form.is_stem_continuative()
            && next.is_some_and(|next| {
                next.is(pos::AUX_VERB)
                    || (next.is(pos::CONJUNCTIVE_PARTICLE) && next.lemma_base() != "ば")
            })
    }

    pub fn godan_base_of_lexical_potential(&self, next: Option<&Token>) -> Option<String> {
        if !self.is(pos::VERB)
            || !self.conjugation_type.is(ctype::SHIMO_ICHIDAN)
            || (self.lemma.tail_kind() == crate::lemma::TailKind::Sense && self.chosen_sense().is_none())
            || !self.reads_as_lexical_potential_before(next)
        {
            return None;
        }
        let stem = crate::lemma::without_gloss_of(self.lemma.sense_free()).strip_suffix('る')?;
        if !self.surface.starts_with(stem) {
            return None;
        }
        let e_row = stem.chars().next_back()?;
        let u_row = e_row_to_u_row(e_row)?;
        Some(format!("{}{u_row}", &stem[..stem.len() - e_row.len_utf8()]))
    }

    pub fn suru_of_dekiru(&self) -> Option<String> {
        (self.is(pos::VERB) && self.lemma.as_str() == "出来る").then(|| "為る".to_owned())
    }

    pub fn is_causative_shaped_verb(&self) -> bool {
        self.is(pos::VERB)
            && self.conjugation_type.is(ctype::SHIMO_ICHIDAN)
            && causative_source_forms(self.surface.as_ref())
                .iter()
                .any(|source| crate::unidic_verb::is_verb(source))
    }

    pub fn short_causative_lemma_of_godan(&self) -> Option<String> {
        if !self.is(pos::VERB)
            || !self.conjugation_type.is(ctype::GODAN)
            || self.conjugation_type.is(ctype::GODAN_SA)
        {
            return None;
        }
        let lemma = self.lemma_base_untagged();
        let dictionary_kana = lemma.chars().next_back()?;
        let row = godan_row_of_dictionary(dictionary_kana)?;
        let root = &lemma[..lemma.len() - dictionary_kana.len_utf8()];
        (!root.is_empty() && self.surface.ends_with(row.irrealis))
            .then(|| format!("{root}{}す", row.irrealis))
    }

    pub fn is_potential_of_godan(&self, base: &Token) -> bool {
        if !self.is(pos::VERB)
            || !self.conjugation_type.is(ctype::SHIMO_ICHIDAN)
            || !base.conjugation_type.is(ctype::GODAN)
        {
            return false;
        }
        if self.lemma == base.lemma {
            return self.is_godan_potential_verb();
        }
        let base_lemma = base.lemma_base_untagged();
        let Some((u_row, e_row)) = base_lemma
            .chars()
            .next_back()
            .and_then(|u_row| Some((u_row, u_row_to_e_row(u_row)?)))
        else {
            return false;
        };
        let own_root = self.lemma_base_untagged().strip_suffix('る');
        own_root.and_then(|root| root.strip_suffix(e_row))
            == Some(&base_lemma[..base_lemma.len() - u_row.len_utf8()])
    }

    pub fn is_godan_potential_verb(&self) -> bool {
        if !self.is(pos::VERB) || !self.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
            return false;
        }
        let surface: Vec<char> = self.surface.chars().collect();
        let lemma: Vec<char> = self.lemma.sense_free().chars().collect();
        let (Some(&lemma_last), Some(&surface_at)) = (lemma.last(), surface.get(lemma.len().wrapping_sub(1)))
        else {
            return false;
        };
        let stem_last = if lemma_last == 'る' {
            surface_at
        } else {
            self.ichidan_stem_last().unwrap_or(surface_at)
        };
        let stem_len = lemma.len() - 1;
        let shares_lemma_stem = lemma.get(..stem_len) == surface.get(..stem_len);
        !(lemma_last == 'る' && self.form.is(JaForm::Conditional))
            && (lemma_last != 'る' || shares_lemma_stem || self.reads_lemma_stem_plus_e_row())
            && e_row_to_u_row(stem_last) == Some(lemma_last)
    }

    fn reads_lemma_stem_plus_e_row(&self) -> bool {
        let lemma_reading: Vec<char> = self.lemma_kana.chars().map(katakana_to_hiragana).collect();
        let reading: Vec<char> = self.kana.chars().map(katakana_to_hiragana).collect();
        let Some((&dictionary_kana, lemma_stem)) = lemma_reading.split_last() else {
            return false;
        };
        reading.get(..lemma_stem.len()) == Some(lemma_stem)
            && reading.get(lemma_stem.len()).and_then(|&e_row| e_row_to_u_row(e_row)) == Some(dictionary_kana)
    }

    fn ichidan_stem_last(&self) -> Option<char> {
        self.orth_base.strip_suffix('る')?.chars().next_back()
    }

    pub(crate) fn godan_potential_spelling(&self) -> Option<String> {
        if !self.is_godan_potential_verb() {
            return None;
        }
        let lemma = self.lemma_base_untagged();
        let u_row = lemma.chars().next_back()?;
        let e_row = u_row_to_e_row(u_row)?;
        Some(format!("{}{e_row}る", &lemma[..lemma.len() - u_row.len_utf8()]))
    }

    pub fn godan_potential_orthography(&self) -> Option<PotentialOrthography<'_>> {
        if !self.is_godan_potential_verb() || !crate::transfer::lexicon::has_kanji_orth_base_form(self) {
            return None;
        }
        let stem = self.orth_base.strip_suffix('る')?;
        Some(PotentialOrthography { potential: &self.orth_base, base: e_row_end_to_u_row(stem)? })
    }

    pub fn phrase_head_verb(&self) -> Option<&str> {
        let phrase = self.lemma_untagged();
        let verb = self.orth_base.as_ref();
        (!verb.is_empty() && phrase.len() > verb.len() && phrase.ends_with(verb)).then_some(verb)
    }

    pub fn has_potential_spelling_class(&self, classes: &[crate::semantic_class::SemClass]) -> bool {
        self.godan_potential_spelling()
            .is_some_and(|spelling| crate::semantic_class::has_any(&spelling, classes))
    }

    pub fn is_ni_case_or_copula(&self) -> bool {
        self.surface.as_ref() == "に" && (self.is(pos::CASE_PARTICLE) || self.is_da_aux())
    }

    pub fn has_voice_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::VoiceAux.contains_exact(self.lemma.text())
    }

    pub fn is_aspect_transparent_aux(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::AspectTransparentAux.contains_exact(self.lemma.text())
    }

    pub fn is_causative_aux(&self) -> bool {
        self.is(pos::AUX_VERB) && self.has_causative_lemma()
    }

    pub fn has_causative_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::CausativeAux.contains_exact(self.lemma.text())
    }

    pub fn is_passive_aux(&self) -> bool {
        self.is(pos::AUX_VERB) && self.has_passive_lemma()
    }

    pub fn has_passive_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::PassiveAux.contains_exact(self.lemma.text())
    }

    pub fn has_ja_surface(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::JaContractedSurfaces.contains_exact(&self.surface)
    }

    pub fn has_kakawaru_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::KakawaruLemmas.contains_exact(self.lemma.text())
    }

    pub fn has_nai_colloquial_surface(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::NaiColloquialSurfaces.contains_exact(&self.surface)
    }

    pub fn has_nai_spelling(&self) -> bool {
        self.surface.as_ref() == "ない" || self.has_nai_colloquial_surface()
    }

    pub fn is_say_verb(&self) -> bool {
        self.is_lemma(pos::VERB, "言う")
    }

    pub fn is_final_particle_of(&self, class: SemClass) -> bool {
        self.is(pos::FINAL_PARTICLE) && semantic_class::has_exact_lemma(self, class)
    }

    pub fn is_plain_final_particle(&self, class: SemClass) -> bool {
        self.is_final_particle_of(class) && !self.has_wave_dash()
    }

    pub fn has_wave_dash(&self) -> bool {
        self.surface.contains('〜')
    }

    pub fn is_masu(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "ます")
    }

    pub fn is_masu_irrealis(&self) -> bool {
        self.is_masu() && self.form.is_stem_irrealis()
    }

    pub fn is_polite_existence_stem(&self) -> bool {
        self.is(pos::VERB_NON_INDEPENDENT)
            && matches!(
                (self.lemma.as_ref(), self.surface.as_ref()),
                ("有る", "あり") | ("御座る", "ござい")
            )
    }

    pub fn is_masu_mase(&self) -> bool {
        self.is_masu() && self.surface.as_ref() == "ませ"
    }

    pub fn is_zu_n(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "ず") && self.surface.as_ref() == "ん"
    }

    pub fn is_n_negation(&self) -> bool {
        self.is_zu_n() || (self.is_lemma(pos::AUX_VERB, "ない") && self.surface.as_ref() == "ん")
    }

    pub fn is_ja_contracted(&self) -> bool {
        self.is_da_aux() && self.has_ja_surface()
    }

    pub fn is_nai(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "ない") || self.is_nai_adjective()
    }

    pub fn is_nai_adjective(&self) -> bool {
        self.is_lemma_untagged(pos::ADJECTIVE_NON_INDEPENDENT, "無い")
    }

    pub fn has_nai_or_aru_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::NaiAruLemmas.contains_untagged(&self.lemma)
    }

    pub fn has_naru_suru_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::NaruSuruLemmas.contains_exact(self.lemma.text())
    }

    pub fn has_easy_hard_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::EasyHardSuffixes.contains_exact(self.lemma.text())
    }

    pub fn is_nai_or_exist_predicate(&self) -> bool {
        self.is_lemma_untagged(pos::ADJECTIVE, "無い") || self.is_exist_verb()
    }

    pub fn is_go_prefix(&self) -> bool {
        self.is_lemma(pos::PREFIX, "御")
    }

    pub fn has_receive_benefactive_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::ReceiveBenefactiveVerb)
    }

    pub fn is_receive_benefactive_aux(&self) -> bool {
        self.is(pos::VERB_NON_INDEPENDENT) && self.has_receive_benefactive_lemma()
    }

    pub fn has_give_benefactive_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::GiveBenefactiveVerb)
    }

    pub fn is_give_benefactive_aux(&self) -> bool {
        self.is(pos::VERB_NON_INDEPENDENT) && self.has_give_benefactive_lemma()
    }

    pub fn has_permission_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::PermissionHead)
    }

    pub fn has_formal_noun_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::FormalNoun)
    }

    pub fn has_te_mo_permission_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::TeMoPermissionHead)
    }

    pub fn has_permission_or_wide_lemma(&self) -> bool {
        self.has_permission_lemma()
            || crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::PermissionHeadWide)
    }

    pub fn is_formal_noun(&self) -> bool {
        self.is(pos::NOUN) && self.has_formal_noun_lemma()
    }

    pub fn is_nominalizing_no(&self) -> bool {
        self.is_surface(pos::NOMINALIZING_PARTICLE, "の") || self.is_surface(pos::CASE_PARTICLE, "の")
    }

    pub fn is_nominalizer_noun(&self) -> bool {
        self.is(pos::NOUN)
            && crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::NominalizerNoun)
    }

    pub fn has_perceive_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::PerceiveVerb)
    }

    pub fn states_impression(&self) -> bool {
        self.lemma.as_ref() == IMPRESSION_LEMMA
    }

    pub fn has_wish_lemma(&self) -> bool {
        crate::semantic_class::has_sym(self.lemma.sym(), crate::semantic_class::SemClass::WishVerb)
    }

    pub fn is_nai_negation(&self) -> bool {
        semantic_class::has_sym(self.surface.sym(), SemClass::NaiNegationSurface)
            || ((self.is(pos::ADJECTIVE) || self.is(pos::AUX_VERB))
                && semantic_class::has_untagged(&self.lemma, SemClass::NonexistenceAdjective))
    }

    pub fn is_nonexistence_adjective(&self) -> bool {
        self.is(pos::ADJECTIVE) && semantic_class::has_untagged(&self.lemma, SemClass::NonexistenceAdjective)
    }

    pub fn has_exist_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::ExistVerbs.contains_untagged(&self.lemma)
    }

    pub fn is_exist_verb(&self) -> bool {
        self.is(pos::VERB) && self.has_exist_lemma()
    }

    pub fn has_nai_or_exist_lemma(&self) -> bool {
        self.lemma_untagged() == "無い" || self.has_exist_lemma()
    }

    pub fn is_quote_particle(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "と") || self.is_surface(pos::ADVERBIAL_PARTICLE, "って")
    }

    pub fn is_ha_or_mo(&self) -> bool {
        self.is_ha_particle() || self.is_mo_particle()
    }

    pub fn is_predicate_word(&self) -> bool {
        self.is(pos::VERB) || self.is(pos::ADJECTIVE) || self.is(pos::AUX_VERB)
    }

    pub fn is_mo_particle(&self) -> bool {
        self.is_surface(pos::BINDING_PARTICLE, "も")
    }

    pub fn is_noun_or_pronoun(&self) -> bool {
        self.is(pos::NOUN) || self.is(pos::PRONOUN)
    }

    pub fn is_nominal_word(&self) -> bool {
        self.is_noun_or_pronoun() || self.is(pos::SUFFIX_NOMINAL)
    }

    pub fn is_ha_particle(&self) -> bool {
        self.is_lemma(pos::BINDING_PARTICLE, "は")
    }

    pub fn is_ga_case_particle(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "が")
    }

    pub fn is_no_case_particle(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "の")
    }

    pub fn is_na_surface_copula(&self) -> bool {
        self.is_da_aux() && self.surface.as_ref() == "な"
    }

    pub fn is_plain_adnominal_predicate(&self) -> bool {
        self.is_predicate_word() && self.form.is_plain(JaForm::Adnominal) && !self.is_desu_aux()
    }

    pub fn is_plain_adnominal_da(&self) -> bool {
        self.is_da_aux() && self.form.is_plain(JaForm::Adnominal)
    }

    pub fn is_na_final_without_wave_mark(&self) -> bool {
        self.is_lemma(pos::FINAL_PARTICLE, "な") && !self.has_wave_dash()
    }

    pub fn is_ne_final_without_wave_mark(&self) -> bool {
        self.is_lemma(pos::FINAL_PARTICLE, "ね") && !self.has_wave_dash()
    }

    pub fn is_ni_case_particle(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "に")
    }

    pub fn is_to_case_particle(&self) -> bool {
        self.is_surface(pos::CASE_PARTICLE, "と")
    }

    pub fn is_ka_particle(&self) -> bool {
        self.is_lemma(pos::ADVERBIAL_PARTICLE, "か") || self.is_lemma(pos::FINAL_PARTICLE, "か")
    }

    pub fn is_plain_conditional_da(&self) -> bool {
        self.is_da_aux() && self.form.is_plain(JaForm::Conditional)
    }

    pub fn is_tara_aux(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "たら") && self.surface.as_ref() == "たら"
    }

    pub fn is_ta_aux_surface(&self) -> bool {
        self.is_ta_aux() && self.surface.as_ref() == "た"
    }

    pub fn is_suru_verb(&self) -> bool {
        self.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
    }

    pub fn continues_verb_chain(&self) -> bool {
        self.is(pos::VERB) || self.is(pos::AUX_VERB) || self.is_te_de()
    }

    pub fn is_nominal_role_particle(&self) -> bool {
        self.is(pos::CASE_PARTICLE)
            || self.is(pos::BINDING_PARTICLE)
            || self.is(pos::ADVERBIAL_PARTICLE)
    }

    pub fn is_particle_or_aux(&self) -> bool {
        self.is(pos::PARTICLE) || self.is(pos::AUX_VERB)
    }

    pub fn is_te_de_conjunctive_particle(&self) -> bool {
        self.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(self.surface.sym(), SemClass::TeDeSurface)
    }

    pub fn is_soft_final_particle(&self) -> bool {
        self.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(self.surface.sym(), SemClass::FinalNeYoNa)
    }

    pub fn is_tsuu_aux(&self) -> bool {
        self.is_lemma(pos::AUX_VERB, "つう")
    }

    pub fn is_tte_quote(&self) -> bool {
        self.is_surface(pos::ADVERBIAL_PARTICLE, "って") || self.is_tsuu_aux()
    }

    pub fn is_tte_surface_quote(&self) -> bool {
        self.is_surface(pos::ADVERBIAL_PARTICLE, "って") || (self.is_tsuu_aux() && self.surface.as_ref() == "って")
    }

    pub fn is_nante_particle(&self) -> bool {
        self.is_lemma(pos::ADVERBIAL_PARTICLE, "なんて")
    }

    pub fn is_deictic_adverb_surface(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::DeicticAdverbSurfaces.contains_exact(&self.surface)
    }

    pub fn is_deictic_adverb_lemma(&self) -> bool {
        crate::transfer::rewrite_table::CommonList::DeicticAdverbSurfaces.contains_exact(self.lemma.text())
    }

    pub fn is_first_person_pronoun(&self) -> bool {
        semantic_class::has_sym(self.lemma.sym(), SemClass::FirstPersonPronounLemma)
            || self.is_first_person_plural_lemma()
    }

    pub fn is_first_person_plural_lemma(&self) -> bool {
        semantic_class::has_sym(self.lemma.sym(), SemClass::FirstPersonPluralLemma)
    }

    pub fn is_first_person_or_self_surface(&self) -> bool {
        self.is_first_person_pronoun()
            || crate::transfer::rewrite_table::CommonList::FirstPersonSelfTerms.contains_exact(&self.surface)
    }

    pub fn is_deictic_adnominal_surface(&self) -> bool {
        semantic_class::has_sym(self.surface.sym(), SemClass::DeicticAdnominalSurface)
    }

    pub fn is_deictic_adnominal_lemma(&self) -> bool {
        semantic_class::has_exact_lemma(self, SemClass::DeicticAdnominalLemma)
    }

    pub fn is_sentence_end_mark(&self) -> bool {
        matches!(self.surface.as_ref(), "。" | "!" | "?")
    }

    pub fn is_sentence_break_mark(&self) -> bool {
        self.is_sentence_end_mark() || matches!(self.surface.as_ref(), "…" | "\n")
    }

    pub fn is_question_mark(&self) -> bool {
        self.surface.as_ref() == "?"
    }

    pub fn is_question_or_exclaim_mark(&self) -> bool {
        matches!(self.surface.as_ref(), "!" | "?")
    }

    pub fn is_opening_bracket_mark(&self) -> bool {
        matches!(self.surface.as_ref(), "「" | "『" | "(")
    }

    pub fn is_sentence_end_char(character: char) -> bool {
        crate::transfer::context::punct::TERMINAL_MARK_CHARS.contains(character)
    }

    pub fn lemma_base(&self) -> &str {
        self.lemma.without_gloss()
    }

    pub fn lemma_gloss(&self) -> Option<&str> {
        self.lemma.gloss()
    }

    pub fn is_lemma_untagged(&self, class: PosClass, lemma: &str) -> bool {
        self.is(class) && self.lemma_untagged() == lemma
    }

    pub fn lemma_base_untagged(&self) -> &str {
        self.lemma.untagged_without_gloss()
    }

    pub fn lemma_untagged(&self) -> &str {
        self.lemma.untagged()
    }

    pub fn chosen_sense(&self) -> Option<LexicalChoice> {
        self.mark.lexical_choice().filter(|choice| choice.key() == self.lemma.as_str())
    }

    pub fn lemma_before_choice(&self) -> &str {
        if self.chosen_sense().is_some() { self.lemma.sense_free() } else { self.lemma.as_str() }
    }

    pub fn surface_sym(&self) -> SymbolId {
        self.surface.sym()
    }

    pub fn lemma_sym(&self) -> SymbolId {
        self.lemma.sym()
    }
}
