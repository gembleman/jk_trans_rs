use crate::form_set::FormSet;
use crate::wire::{Wire, WireReader, WireWriter};
pub use crate::rewrite_ir::TextKey;

#[derive(Clone, Copy, PartialEq, Eq, crate::wire::Wire)]
pub enum Key {
    Text(TextKey),
    Ni,
    EndsKanji,
    Dict,
    DictExact,
    OriginSurface,
    SemClass,
    SemClassSuffix,
    SemClassSurface,
    NounClass,
    NounFacet,
    JoinedNounFacet,
    WlspCode,
    Government,
    Mark,
    FormKind,
    Extern,
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Key::Text(key) => std::fmt::Debug::fmt(key, f),
            Key::Ni => f.write_str("Ni"),
            Key::EndsKanji => f.write_str("EndsKanji"),
            Key::Dict => f.write_str("Dict"),
            Key::DictExact => f.write_str("DictExact"),
            Key::OriginSurface => f.write_str("OriginSurface"),
            Key::SemClass => f.write_str("SemClass"),
            Key::SemClassSuffix => f.write_str("SemClassSuffix"),
            Key::SemClassSurface => f.write_str("SemClassSurface"),
            Key::NounClass => f.write_str("NounClass"),
            Key::NounFacet => f.write_str("NounFacet"),
            Key::JoinedNounFacet => f.write_str("JoinedNounFacet"),
            Key::WlspCode => f.write_str("WlspCode"),
            Key::Government => f.write_str("Government"),
            Key::Mark => f.write_str("Mark"),
            Key::FormKind => f.write_str("FormKind"),
            Key::Extern => f.write_str("Extern"),
        }
    }
}

const NON_TEXT_KEY_NAMES: [(&str, Key); 16] = [
    ("is", Key::Ni),
    ("ek", Key::EndsKanji),
    ("d", Key::Dict),
    ("dx", Key::DictExact),
    ("os", Key::OriginSurface),
    ("sc", Key::SemClass),
    ("scs", Key::SemClassSuffix),
    ("ss", Key::SemClassSurface),
    ("nc", Key::NounClass),
    ("nf", Key::NounFacet),
    ("nj", Key::JoinedNounFacet),
    ("wc", Key::WlspCode),
    ("gov", Key::Government),
    ("mk", Key::Mark),
    ("fk", Key::FormKind),
    ("ex", Key::Extern),
];

impl Key {
    pub fn name(self) -> &'static str {
        match self {
            Key::Text(key) => key.name(),
            other => NON_TEXT_KEY_NAMES
                .iter()
                .find(|(_, key)| *key == other)
                .map_or("", |(name, _)| name),
        }
    }

    pub fn from_name(name: &str) -> Option<Key> {
        TextKey::from_name(name).map(Key::Text).or_else(|| {
            NON_TEXT_KEY_NAMES.iter().find(|(known, _)| *known == name).map(|&(_, key)| key)
        })
    }
}

pub fn is_dict_key(key: Key) -> bool {
    matches!(key, Key::Dict | Key::DictExact)
}

pub fn is_grammar_only_key(key: Key) -> bool {
    matches!(key, Key::Dict | Key::DictExact | Key::OriginSurface | Key::Extern)
}

pub use crate::rewrite_ir::CompareMode as PatMode;

pub const NO_SYMBOL: u32 = u32::MAX;

type SymbolResolver = Box<dyn Fn(&str) -> u32>;

thread_local! {
    static SYMBOL_RESOLVER: std::cell::RefCell<Option<SymbolResolver>> = const { std::cell::RefCell::new(None) };
}

struct RestoreResolver(Option<SymbolResolver>);

impl Drop for RestoreResolver {
    fn drop(&mut self) {
        let previous = self.0.take();
        SYMBOL_RESOLVER.with(|slot| *slot.borrow_mut() = previous);
    }
}

pub fn with_symbol_resolver<R>(resolver: impl Fn(&str) -> u32 + 'static, lowering: impl FnOnce() -> R) -> R {
    let previous = SYMBOL_RESOLVER.with(|slot| slot.borrow_mut().replace(Box::new(resolver)));
    let _restore = RestoreResolver(previous);
    lowering()
}

#[derive(Clone, PartialEq, Eq)]
pub struct Pat<'a> {
    pub text: &'a str,
    pub mode: PatMode,
    pub sym: u32,
}

impl<'a> Pat<'a> {
    pub fn new(text: &'a str, mode: PatMode) -> Self {
        let sym = SYMBOL_RESOLVER.with(|slot| slot.borrow().as_ref().map_or(NO_SYMBOL, |resolve| resolve(text)));
        Pat { text, mode, sym }
    }

    pub fn has_symbol(&self) -> bool {
        self.sym != NO_SYMBOL
    }
}

impl<'a> Wire<'a> for Pat<'a> {
    fn put(&self, out: &mut WireWriter<'_>) {
        self.text.put(out);
        self.mode.put(out);
        let sym = if self.has_symbol() { self.sym } else { out.symbol(self.text) };
        sym.put(out);
    }

    fn take(input: &mut WireReader<'a>) -> Self {
        Pat { text: Wire::take(input), mode: Wire::take(input), sym: Wire::take(input) }
    }
}

impl std::fmt::Debug for Pat<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pat").field("text", &self.text).field("mode", &self.mode).finish()
    }
}

struct LegacyPat<'a, 'p>(Key, &'a Pat<'p>);

impl std::fmt::Debug for LegacyPat<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let by_key = matches!(self.0, Key::Text(TextKey::Pos | TextKey::Form | TextKey::ConjType));
        f.debug_struct("Pat")
            .field("text", &self.1.text)
            .field("prefix", &(self.1.mode == PatMode::Prefix && !by_key))
            .field("suffix", &(self.1.mode == PatMode::Suffix))
            .field("exact", &(self.1.mode == PatMode::Exact))
            .finish()
    }
}

pub const CLASS_KANJI: u16 = 1;
pub const CLASS_HAN: u16 = 2;
pub const CLASS_HIRA: u16 = 4;
pub const CLASS_KATA: u16 = 8;
pub const CLASS_LONG: u16 = 16;
pub const CLASS_SMALL: u16 = 32;
pub const CLASS_ANY: u16 = 64;
pub const CLASS_ASCII: u16 = 128;
pub const CLASS_DIGIT: u16 = 256;
pub const CLASS_NOHAN: u16 = 512;
pub const CLASS_SPACE: u16 = 1024;
pub const CLASS_FEELING: u16 = 2048;

pub fn class_char(mask: u16, c: char) -> bool {
    mask & CLASS_ANY != 0
        || (mask & CLASS_KANJI != 0 && (matches!(c, '\u{4E00}'..='\u{9FFF}') || c == '々'))
        || (mask & CLASS_HAN != 0 && matches!(c, '\u{4E00}'..='\u{9FFF}'))
        || (mask & CLASS_HIRA != 0 && matches!(c, '\u{3041}'..='\u{3096}'))
        || (mask & CLASS_KATA != 0 && matches!(c, '\u{30A1}'..='\u{30FA}'))
        || (mask & CLASS_LONG != 0 && "っッー〜~ぁぃぅぇぉァィゥェォ".contains(c))
        || (mask & CLASS_SMALL != 0 && "ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮ".contains(c))
        || (mask & CLASS_ASCII != 0 && c.is_ascii_alphabetic())
        || (mask & CLASS_DIGIT != 0 && c.is_ascii_digit())
        || (mask & CLASS_NOHAN != 0 && !matches!(c, '\u{4E00}'..='\u{9FFF}'))
        || (mask & CLASS_SPACE != 0 && c.is_whitespace())
        || (mask & CLASS_FEELING != 0 && crate::char_class::is_feeling_mark(c))
}

pub fn class_hit(text: &str, mask: u16, min: usize, max: usize) -> bool {
    class_hit_by(text, |c| class_char(mask, c), min, max)
}

pub fn class_set_hit(text: &str, mask: u16, set: &str, min: usize, max: usize) -> bool {
    class_hit_by(text, |c| class_char(mask, c) || set.contains(c), min, max)
}

pub fn class_value_hit(value: &str, mask: u16, set: &str, min: usize, max: usize, span: Option<CharSlice>) -> bool {
    match (span, set.is_empty()) {
        (None, true) => class_hit(value, mask, min, max),
        (None, false) => class_set_hit(value, mask, set, min, max),
        (Some(span), true) => class_span_hit(value, span.from, span.to, mask, min, max),
        (Some(span), false) => class_span_set_hit(value, span.from, span.to, mask, set, min, max),
    }
}

fn class_hit_by(text: &str, accept: impl Fn(char) -> bool, min: usize, max: usize) -> bool {
    let mut count = 0usize;
    for c in text.chars() {
        count += 1;
        if count >= max || !accept(c) {
            return false;
        }
    }
    count >= min
}

pub use crate::rewrite_ir::SpanIR as CharSlice;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct SrcRange {
    pub start: usize,
    pub end: usize,
}

pub fn class_span_hit(text: &str, from: Option<i32>, to: Option<i32>, mask: u16, min: usize, max: usize) -> bool {
    class_span_by(text, from, to, |c| class_char(mask, c), min, max)
}

pub fn class_span_set_hit(text: &str, from: Option<i32>, to: Option<i32>, mask: u16, set: &str, min: usize, max: usize) -> bool {
    class_span_by(text, from, to, |c| class_char(mask, c) || set.contains(c), min, max)
}

pub fn slice_chars(text: &str, from: Option<i32>, to: Option<i32>) -> &str {
    &text[char_slice_bytes(text, from, to)]
}

pub fn char_slice_bytes(text: &str, from: Option<i32>, to: Option<i32>) -> std::ops::Range<usize> {
    let count = text.chars().count() as i64;
    let place = |bound: Option<i32>, default: i64| match bound {
        None => default,
        Some(index) if index < 0 => (count + i64::from(index)).max(0),
        Some(index) => i64::from(index).min(count),
    };
    let (start, end) = (place(from, 0) as usize, place(to, count) as usize);
    if start >= end {
        return 0..0;
    }
    let byte = |nth: usize| text.char_indices().nth(nth).map_or(text.len(), |(at, _)| at);
    byte(start)..byte(end)
}

fn class_span_by(text: &str, from: Option<i32>, to: Option<i32>, accept: impl Fn(char) -> bool, min: usize, max: usize) -> bool {
    let part = slice_chars(text, from, to);
    !part.is_empty() && class_hit_by(part, accept, min, max)
}

pub use crate::rewrite_ir::FilterKind as Filter;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operand {
    pub key: TextKey,
    pub span: Option<CharSlice>,
    pub filters: Vec<Filter>,
    pub len: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct OperandPair {
    pub left: Operand,
    pub right: Operand,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LemmaTest {
    Headword,
    Whole,
    HeadwordWithTail,
    Affix,
}

#[derive(Clone, PartialEq, Eq)]
pub struct LemmaPat<'a> {
    pub pat: Pat<'a>,
    pub test: LemmaTest,
    pub head_sym: u32,
}

impl LemmaPat<'_> {
    pub fn has_head_symbol(&self) -> bool {
        self.head_sym != NO_SYMBOL
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Kind<'a> {
    Field(Key, Vec<Pat<'a>>),
    SemClassIds(Key, Vec<u32>),
    Lemma(Vec<LemmaPat<'a>>),
    Same(Box<OperandPair>),
    Class { key: TextKey, mask: u16, set: &'a str, min: usize, max: usize, span: Option<CharSlice> },
    Contains(TextKey, Vec<&'a str>),
    Form(FormSet),
    NounFacet(Vec<u16>),
    Extern(Vec<u16>),
    Adjacent,
    Stretch,
    Edge,
    Vacant,
}

impl std::fmt::Debug for Kind<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Kind::Field(key, pats) => {
                let pats: Vec<LegacyPat> = pats.iter().map(|pat| LegacyPat(*key, pat)).collect();
                f.debug_tuple("Field").field(key).field(&pats).finish()
            }
            Kind::SemClassIds(key, ids) => f.debug_tuple("SemClassIds").field(key).field(ids).finish(),
            Kind::Lemma(pats) => {
                let pats: Vec<(LemmaTest, &Pat)> = pats.iter().map(|lemma| (lemma.test, &lemma.pat)).collect();
                f.debug_tuple("Lemma").field(&pats).finish()
            }
            Kind::Same(pair) => f.debug_tuple("Same").field(&pair.left).field(&pair.right).finish(),
            Kind::Class { key, mask, set, min, max, span } => {
                f.debug_struct("Class").field("key", key).field("mask", mask).field("set", set).field("min", min).field("max", max).field("span", span).finish()
            }
            Kind::Contains(key, texts) => f.debug_tuple("Contains").field(key).field(texts).finish(),
            Kind::Form(set) => f.debug_tuple("Form").field(set).finish(),
            Kind::NounFacet(ids) => f.debug_tuple("NounFacet").field(ids).finish(),
            Kind::Extern(ids) => f.debug_tuple("Extern").field(ids).finish(),
            Kind::Adjacent => f.write_str("Adjacent"),
            Kind::Stretch => f.write_str("Stretch"),
            Kind::Edge => f.write_str("Edge"),
            Kind::Vacant => f.write_str("Vacant"),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Cond<'a> {
    pub kind: Kind<'a>,
    pub neg: bool,
    pub range: SrcRange,
}

impl<'a> Cond<'a> {
    pub fn new(kind: Kind<'a>, neg: bool) -> Self {
        Cond { kind, neg, range: SrcRange::default() }
    }
}

pub fn conds_see_vacant(conds: &[Cond]) -> bool {
    conds.iter().any(|cond| matches!(cond.kind, Kind::Vacant))
}

pub fn alts_see_vacant(alts: &[Vec<Cond>]) -> bool {
    alts.iter().any(|alt| conds_see_vacant(alt))
}

impl std::fmt::Debug for Cond<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cond").field("kind", &self.kind).field("neg", &self.neg).finish()
    }
}
