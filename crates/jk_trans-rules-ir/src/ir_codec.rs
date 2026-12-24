use crate::rule_scope::check_rule_ownership;
use crate::rewrite_ir::{
    ActionIR, AnchorField, AnchorIR, CaptureRef, CommonBody, CommonDeclIR, CommonKindIR, CommonView,
    ColumnSide, CompareIR, CompareMode, CondIR, CondRange, ContextColumnIR, ContextIR, EditId, EditPlanIR,
    FieldValueIR, FilterKind, GuardIR, MarkKind, OperandIR, OrderIR, OrthPolicy, OriginId, OriginIR,
    OwnedRewriteIR, PredicateIR, QuantIR, ReadExprIR, ReadSource, RejectAtomIR, RejectIR,
    RelativeToken, RewriteIR, RuleId, RuleIR, Side, SliceId, SlotActionIR, SlotId, SlotIR,
    SpanIR, SpanPair, StageKind, StrId, TermIR, TextCondIR, TextKey, TextPartIR, TextValueIR,
    WriteBase,
};

const MAGIC: [u8; 4] = *b"GRIR";

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;
const NAME_END: u8 = 0xff;

pub(crate) const fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    let mut at = 0;
    while at < bytes.len() {
        hash ^= bytes[at] as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
        at += 1;
    }
    hash
}

pub(crate) const fn mix_name(hash: u64, name: &str) -> u64 {
    fnv(fnv(hash, name.as_bytes()), &[NAME_END])
}

pub(crate) const fn mix_number(hash: u64, number: u64) -> u64 {
    fnv(hash, &number.to_le_bytes())
}

pub(crate) const fn start_hash() -> u64 {
    FNV_OFFSET_BASIS
}

pub fn text_hash<'a>(parts: impl IntoIterator<Item = &'a str>) -> u64 {
    parts.into_iter().fold(start_hash(), mix_name)
}

pub trait IrCodec: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(input: &mut &[u8]) -> Result<Self, String>;
    fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>);
}

pub struct Bounds<'a> {
    pub ir: RewriteIR<'a>,
    pub spans_len: usize,
}

pub trait ArenaLen<T> {
    fn arena_len(&self) -> usize;
}

impl ArenaLen<SpanPair> for Bounds<'_> {
    fn arena_len(&self) -> usize {
        self.spans_len
    }
}

fn check_index(kind: &str, index: u32, arena: &str, len: usize, errors: &mut Vec<String>) {
    if index as usize >= len {
        errors.push(format!("{kind} {index} is out of {arena} ({len} items)"));
    }
}

fn take_bytes<'a>(input: &mut &'a [u8], count: usize) -> Result<&'a [u8], String> {
    if input.len() < count {
        return Err(format!("IR bytes ended early (need {count} bytes, {} bytes left)", input.len()));
    }
    let (head, rest) = input.split_at(count);
    *input = rest;
    Ok(head)
}

macro_rules! codec_int {
    ($($ty:ty),* $(,)?) => {
        $(
            impl IrCodec for $ty {
                fn put(&self, out: &mut Vec<u8>) {
                    out.extend_from_slice(&self.to_le_bytes());
                }
                fn take(input: &mut &[u8]) -> Result<Self, String> {
                    let bytes = take_bytes(input, std::mem::size_of::<$ty>())?;
                    Ok(<$ty>::from_le_bytes(bytes.try_into().expect("the integer width matches")))
                }
                fn check(&self, _bounds: &Bounds<'_>, _errors: &mut Vec<String>) {}
            }
        )*
    };
}

codec_int!(u8, u16, u32, u64, i32);

impl IrCodec for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self as u8);
    }
    fn take(input: &mut &[u8]) -> Result<Self, String> {
        match u8::take(input)? {
            0 => Ok(false),
            1 => Ok(true),
            other => Err(format!("not a bool tag: {other}")),
        }
    }
    fn check(&self, _bounds: &Bounds<'_>, _errors: &mut Vec<String>) {}
}

impl<T: IrCodec> IrCodec for Option<T> {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            None => out.push(0),
            Some(value) => {
                out.push(1);
                value.put(out);
            }
        }
    }
    fn take(input: &mut &[u8]) -> Result<Self, String> {
        match u8::take(input)? {
            0 => Ok(None),
            1 => Ok(Some(T::take(input)?)),
            other => Err(format!("not an Option tag: {other}")),
        }
    }
    fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
        if let Some(value) = self {
            value.check(bounds, errors);
        }
    }
}

impl IrCodec for SpanPair {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
        self.1.put(out);
    }
    fn take(input: &mut &[u8]) -> Result<Self, String> {
        Ok((u32::take(input)?, u32::take(input)?))
    }
    fn check(&self, _bounds: &Bounds<'_>, _errors: &mut Vec<String>) {}
}

impl IrCodec for StrId {
    fn put(&self, out: &mut Vec<u8>) {
        let StrId { start, len } = self;
        start.put(out);
        len.put(out);
    }
    fn take(input: &mut &[u8]) -> Result<Self, String> {
        Ok(StrId { start: u32::take(input)?, len: u32::take(input)? })
    }
    fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
        let pool = bounds.ir.pool;
        let (start, end) = (self.start as u64, self.start as u64 + self.len as u64);
        if end > pool.len() as u64 {
            errors.push(format!("StrId {start}+{} exceeds the text pool ({} bytes)", self.len, pool.len()));
        } else if !pool.is_char_boundary(start as usize) || !pool.is_char_boundary(end as usize) {
            errors.push(format!("StrId {start}+{} is not on a UTF-8 boundary", self.len));
        }
    }
}

impl<T> IrCodec for SliceId<T>
where
    for<'a> Bounds<'a>: ArenaLen<T>,
{
    fn put(&self, out: &mut Vec<u8>) {
        self.start.put(out);
        self.len.put(out);
    }
    fn take(input: &mut &[u8]) -> Result<Self, String> {
        Ok(SliceId::new(u32::take(input)?, u32::take(input)?))
    }
    fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
        let arena_len = <Bounds<'_> as ArenaLen<T>>::arena_len(bounds);
        if self.start as u64 + self.len as u64 > arena_len as u64 {
            errors.push(format!("SliceId {}+{} exceeds the arena ({arena_len} items)", self.start, self.len));
        }
    }
}

macro_rules! codec_newtype {
    ($shape:ident; $($name:ident($inner:ty) $(in $arena:literal $len:expr)?),* $(,)?) => {
        pub(crate) const $shape: u64 = {
            let mut hash = start_hash();
            $(
                hash = mix_name(hash, stringify!($name));
                hash = mix_name(hash, stringify!($inner));
                hash = mix_number(hash, std::mem::size_of::<$name>() as u64);
            )*
            hash
        };

        $(
            impl IrCodec for $name {
                fn put(&self, out: &mut Vec<u8>) {
                    let $name(inner) = self;
                    inner.put(out);
                }
                fn take(input: &mut &[u8]) -> Result<Self, String> {
                    Ok($name(<$inner>::take(input)?))
                }
                fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
                    let $name(inner) = self;
                    inner.check(bounds, errors);
                    $(
                        let len: usize = ($len)(bounds);
                        check_index(stringify!($name), *inner as u32, $arena, len, errors);
                    )?
                }
            }
        )*
    };
}

macro_rules! codec_struct {
    ($shape:ident; $($name:ident { $($field:ident),* $(,)? })*) => {
        pub(crate) const $shape: u64 = {
            let mut hash = start_hash();
            $(
                hash = mix_name(hash, stringify!($name));
                $(hash = mix_name(hash, stringify!($field));)*
                hash = mix_number(hash, std::mem::size_of::<$name>() as u64);
            )*
            hash
        };

        $(
            impl IrCodec for $name {
                fn put(&self, out: &mut Vec<u8>) {
                    let $name { $($field),* } = self;
                    $($field.put(out);)*
                }
                fn take(input: &mut &[u8]) -> Result<Self, String> {
                    Ok($name { $($field: IrCodec::take(input)?),* })
                }
                fn check(&self, bounds: &Bounds<'_>, errors: &mut Vec<String>) {
                    let $name { $($field),* } = self;
                    $($field.check(bounds, errors);)*
                }
            }
        )*
    };
}

macro_rules! codec_enum {
    ($shape:ident; $($name:ident {
        $($tag:literal => $variant:ident
            $(($($tuple:ident),* $(,)?))?
            $({$($field:ident),* $(,)?})?
        ),* $(,)?
    })*) => {
        pub(crate) const $shape: u64 = {
            let mut hash = start_hash();
            $(
                hash = mix_name(hash, stringify!($name));
                $(
                    hash = fnv(hash, &[$tag]);
                    hash = mix_name(hash, stringify!($variant));
                    $($(hash = mix_name(hash, stringify!($tuple));)*)?
                    $($(hash = mix_name(hash, stringify!($field));)*)?
                )*
                hash = mix_number(hash, std::mem::size_of::<$name>() as u64);
            )*
            hash
        };

        $(
            impl IrCodec for $name {
                fn put(&self, out: &mut Vec<u8>) {
                    match self {
                        $(
                            $name::$variant $(($($tuple),*))? $({$($field),*})? => {
                                out.push($tag);
                                $($($tuple.put(out);)*)?
                                $($($field.put(out);)*)?
                            }
                        )*
                    }
                }
                fn take(input: &mut &[u8]) -> Result<Self, String> {
                    match u8::take(input)? {
                        $(
                            $tag => Ok($name::$variant
                                $(($({ let $tuple = IrCodec::take(input)?; $tuple }),*))?
                                $({$($field: IrCodec::take(input)?),*})?),
                        )*
                        other => Err(format!("not a {} tag: {other}", stringify!($name))),
                    }
                }
                fn check(&self, _bounds: &Bounds<'_>, _errors: &mut Vec<String>) {
                    match self {
                        $(
                            $name::$variant $(($($tuple),*))? $({$($field),*})? => {
                                $($($tuple.check(_bounds, _errors);)*)?
                                $($($field.check(_bounds, _errors);)*)?
                            }
                        )*
                    }
                }
            }
        )*
    };
}

codec_newtype!(
    NEWTYPE_SHAPE;
    RuleId(u32),
    SlotId(u32) in "slots" |bounds: &Bounds<'_>| bounds.ir.slots.len(),
    EditId(u32) in "edits" |bounds: &Bounds<'_>| bounds.ir.edits.len(),
    OriginId(u32) in "origins" |bounds: &Bounds<'_>| bounds.ir.origins.len(),
    RelativeToken(i32),
);

codec_struct! {
    STRUCT_SHAPE;
    SpanIR { from, to }
    CompareIR { mode, text }
    CondRange { start, end }
    OperandIR { key, span, filters, len }
    CondIR { pred, neg, range }
    TermIR { conds }
    SlotIR { quant, terms }
    RejectAtomIR { at, conds }
    RejectIR { atoms }
    ContextColumnIR { side, reject, items, next, repeat }
    ContextIR { columns, lazy }
    EditPlanIR { surface, pos, lemma, conj_type, form, kana, reading, write, orth }
    SlotActionIR { action, marks, guard, later }
    TextCondIR { parts, trim, strip, terms }
    OrderIR { from, to, perm }
    OriginIR { line }
    RuleIR {
        stage, id, block_id, band, join, pass, source_order, origin, anchor, left, slots, right,
        rejects, ctx, texts, actions, order
    }
    CommonDeclIR { kind, name, line, span, name_span, body_spans, body }
}

codec_enum! {
    ENUM_SHAPE;
    StageKind { 0 => Lexical, 1 => Analysis, 2 => Grammar, 3 => Branch }
    TextKey {
        0 => Surface, 1 => Lemma, 2 => LemmaBase, 3 => Kana, 4 => Pos, 5 => Form, 6 => ConjType,
        7 => LemmaKana
    }
    Side { 0 => Left, 1 => Right }
    ColumnSide { 0 => Left, 1 => Right, 2 => Head, 3 => Dep }
    QuantIR {
        0 => One, 1 => Opt, 2 => Greedy, 3 => GreedyBounded(limit), 4 => Lazy,
        5 => LazyBounded(limit)
    }
    CompareMode { 0 => Equal, 1 => Prefix, 2 => Suffix, 3 => Exact }
    FilterKind {
        0 => Kata, 1 => Hira, 2 => NoLong, 3 => Udan, 4 => Edan, 5 => Stretch, 6 => Godan,
        7 => Row, 8 => Dict, 9 => ElongBase
    }
    MarkKind {
        0 => MoveVerb, 1 => DerivedNominal, 2 => Cognition, 3 => SaidVerb, 4 => RenyouNoun,
        5 => Colloquial, 6 => Polite, 7 => ReSuDesu, 8 => OldManJa, 9 => DeSuru,
        10 => EmbeddedNegation, 11 => Elongated, 12 => IndirectQuestion, 13 => MovedComma,
        14 => DropMeiwaku, 15 => DropTto, 16 => DropMergeTail, 17 => KanaName,
        18 => CauseTe, 19 => Collocation, 20 => ElongationTilde, 21 => HouPerson, 22 => HouSide,
        23 => HouUnknown, 24 => Literary, 25 => PostpositionFrame, 26 => ShopHost,
        27 => PersonHost, 28 => AlternationClose, 29 => StatedNoun, 30 => Wondering
    }
    PredicateIR {
        0 => Compare { key, values },
        1 => Contains { key, needles },
        2 => Class { key, mask, set, min, max, span },
        3 => Same(left, right),
        4 => Adjacent,
        5 => Stretch,
        6 => MissingToken,
        7 => EndsKanji { values },
        8 => Ni { values },
        9 => Dict { exact, values },
        10 => SemClass { values },
        11 => Mark { values },
        12 => OriginSurface { values },
        13 => FormKind { values },
        14 => Extern { values },
        15 => NounClass { values },
        16 => SemClassSuffix { values },
        17 => NounFacet { values },
        18 => WlspCode { values },
        19 => SemClassSurface { values },
        20 => Vacant,
        21 => Government { values },
        22 => JoinedNounFacet { values }
    }
    CaptureRef {
        0 => Slot(slot),
        1 => Context { side, item },
        2 => RelativeToken(distance)
    }
    ReadExprIR {
        0 => Literal(text),
        1 => SelfSurface,
        2 => SelfKana,
        3 => Field { at, col, span, filters }
    }
    TextValueIR { 0 => Keep, 1 => Literal(text), 2 => Template(pieces) }
    FieldValueIR {
        0 => Keep,
        1 => Set(text),
        2 => ByForm { prefix, yes, no },
        3 => Ref { at, col },
        4 => RefGodan { at },
        5 => RefRow { at, col }
    }
    WriteBase { 0 => Clone, 1 => Fresh { goshu } }
    OrthPolicy { 0 => Default, 1 => Inherit, 2 => Clear }
    ReadSource { 0 => SelfToken, 1 => Named(at), 2 => LastMerged }
    ActionIR {
        0 => Keep,
        1 => Blank { moved, from },
        2 => Edit(id),
        3 => Copy { from, edit },
        4 => Merge { last, base, edit },
        5 => Split { last, pieces }
    }
    GuardIR {
        0 => Cond { slot, terms },
        1 => Consumed { slot },
        2 => ContextCond { side, item, terms },
        3 => ContextTaken { side, item }
    }
    TextPartIR { 0 => Slots { from, to }, 1 => Context { side, item } }
    AnchorField { 0 => Surface, 1 => Lemma }
    AnchorIR { 0 => Scan, 1 => Indexed { field, slot, members } }
    CommonKindIR { 0 => List, 1 => Cond, 2 => Pattern }
    CommonBody {
        0 => List { words },
        1 => Cond { terms },
        2 => Pattern { slots }
    }
}

pub fn put_slice<T: IrCodec>(items: &[T], out: &mut Vec<u8>) {
    u32::try_from(items.len()).expect("IR arena exceeds the u32 range").put(out);
    for item in items {
        item.put(out);
    }
}

fn take_count(input: &mut &[u8]) -> Result<usize, String> {
    let count = u32::take(input)? as usize;
    if count > input.len() {
        return Err(format!("IR array length {count} is larger than the {} bytes left", input.len()));
    }
    Ok(count)
}

pub fn take_byte_vec(input: &mut &[u8]) -> Result<Vec<u8>, String> {
    let count = take_count(input)?;
    Ok(take_bytes(input, count)?.to_vec())
}

pub fn take_vec<T: IrCodec>(input: &mut &[u8]) -> Result<Vec<T>, String> {
    let count = take_count(input)?;
    let mut items = Vec::with_capacity(count);
    for _ in 0..count {
        items.push(T::take(input)?);
    }
    Ok(items)
}

pub const fn wire_shape() -> u64 {
    let mut hash = start_hash();
    hash = mix_number(hash, NEWTYPE_SHAPE);
    hash = mix_number(hash, STRUCT_SHAPE);
    hash = mix_number(hash, ENUM_SHAPE);
    hash = mix_name(hash, "common:decls,spans");
    hash
}

fn put_header(out: &mut Vec<u8>) {
    out.extend_from_slice(&MAGIC);
    RewriteIR::schema_fingerprint().put(out);
}

fn take_header(input: &mut &[u8]) -> Result<(), String> {
    if take_bytes(input, MAGIC.len())? != MAGIC {
        return Err("not the header of IR bytes".to_string());
    }
    let found = u64::take(input)?;
    let expected = RewriteIR::schema_fingerprint();
    if found != expected {
        return Err(format!("shape hash {found:#018x} of the IR bytes differs from {expected:#018x} of the code"));
    }
    Ok(())
}

fn take_end(input: &[u8]) -> Result<(), String> {
    if input.is_empty() {
        return Ok(());
    }
    Err(format!("{} bytes left at the end of the IR bytes", input.len()))
}

const MAX_REPORTED_ERRORS: usize = 20;

fn verdict(module: &str, errors: Vec<String>) -> Result<(), String> {
    if errors.is_empty() {
        return Ok(());
    }
    let shown: Vec<String> = errors.iter().take(MAX_REPORTED_ERRORS).map(|e| format!("{module}: {e}")).collect();
    Err(format!("{} IR static generation check failures:\n{}", errors.len(), shown.join("\n")))
}

fn check_rule_count(ir: &RewriteIR<'_>, errors: &mut Vec<String>) {
    if u16::try_from(ir.rules.len()).is_err() {
        errors.push(format!("rule count exceeds u16: {}", ir.rules.len()));
    }
}

pub fn validate_stage(module: &str, ir: &RewriteIR<'_>) -> Result<(), String> {
    let mut errors = Vec::new();
    check_rule_count(ir, &mut errors);
    ir.check_arenas(&Bounds { ir: *ir, spans_len: 0 }, &mut errors);
    if errors.is_empty() {
        check_rule_ownership(ir, &mut errors);
    }
    verdict(module, errors)
}

pub fn validate_common(common: &CommonView<'_>) -> Result<(), String> {
    let mut errors = Vec::new();
    check_rule_count(&common.ir, &mut errors);
    let bounds = Bounds { ir: common.ir, spans_len: common.spans.len() };
    common.ir.check_arenas(&bounds, &mut errors);
    for decl in common.decls {
        decl.check(&bounds, &mut errors);
    }
    if errors.is_empty() {
        check_rule_ownership(&common.ir, &mut errors);
    }
    verdict("common", errors)
}

pub fn encode_stage(ir: &RewriteIR<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    put_header(&mut out);
    ir.put_arenas(&mut out);
    out
}

pub fn decode_validated_stage(bytes: &[u8]) -> Result<OwnedRewriteIR, String> {
    let mut input = bytes;
    take_header(&mut input)?;
    let ir = OwnedRewriteIR::take_arenas(&mut input)?;
    take_end(input)?;
    Ok(ir)
}

pub fn decode_stage(bytes: &[u8]) -> Result<OwnedRewriteIR, String> {
    let ir = decode_validated_stage(bytes)?;
    validate_stage("stage", &ir.view())?;
    Ok(ir)
}

pub struct OwnedCommonView {
    pub ir: OwnedRewriteIR,
    pub decls: Vec<CommonDeclIR>,
    pub spans: Vec<SpanPair>,
}

impl OwnedCommonView {
    pub fn view(&self) -> CommonView<'_> {
        CommonView { ir: self.ir.view(), decls: &self.decls, spans: &self.spans }
    }
}

pub fn encode_common(common: &CommonView<'_>) -> Vec<u8> {
    let mut out = Vec::new();
    put_header(&mut out);
    common.ir.put_arenas(&mut out);
    put_slice(common.decls, &mut out);
    put_slice(common.spans, &mut out);
    out
}

pub fn decode_common(bytes: &[u8]) -> Result<OwnedCommonView, String> {
    let mut input = bytes;
    take_header(&mut input)?;
    let ir = OwnedRewriteIR::take_arenas(&mut input)?;
    let decls = take_vec(&mut input)?;
    let spans = take_vec(&mut input)?;
    take_end(input)?;
    let common = OwnedCommonView { ir, decls, spans };
    validate_common(&common.view())?;
    Ok(common)
}
