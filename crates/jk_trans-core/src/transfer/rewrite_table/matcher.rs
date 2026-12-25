use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use super::*;
use super::guards;
use super::super::token_repair::{elongation_base, strip_elongation};
use crate::lemma::TailKind;
use crate::noun_class;
use crate::noun_facet;
use crate::transfer::cond_eval;
use crate::transfer::grammar;
use crate::transfer::normalize::SourceJoin;

pub const NONE: u32 = u32::MAX;

pub type Offsets = [u32; MAX_SLOTS + 1];
pub const END: usize = MAX_SLOTS;

pub fn slot_tokens(slots: &[Slot], offsets: &Offsets, slot: usize) -> Range<usize> {
    let start = offsets[slot];
    if start == NONE {
        return 0..0;
    }
    let start = start as usize;
    if !slots[slot].quant.is_repeat() {
        return start..start + 1;
    }
    let end = offsets[slot + 1..slots.len()]
        .iter()
        .copied()
        .find(|&next| next != NONE)
        .unwrap_or(offsets[END]);
    start..end as usize
}

pub trait Line {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn token(&self, index: usize) -> &Token;
    fn range(&self, index: usize) -> Range<usize>;
    fn dictionary(&self) -> Option<&Dictionary>;
    fn stretched(&self, _index: usize) -> bool {
        false
    }
    fn original_surface(&self, _index: usize) -> Option<&str> {
        None
    }
    fn head_span(&self, _index: usize) -> Option<Range<usize>> {
        None
    }
    fn dependent_spans(&self, _index: usize) -> Option<Vec<Range<usize>>> {
        None
    }
    fn observe_cell(&self, _index: usize, _probe: Probe, _matched: bool) {}
}

pub struct ClippedLine<'a, L: Line + ?Sized> {
    pub line: &'a L,
    pub len: usize,
}

impl<L: Line + ?Sized> Line for ClippedLine<'_, L> {
    fn len(&self) -> usize {
        self.len
    }

    fn token(&self, index: usize) -> &Token {
        self.line.token(index)
    }

    fn range(&self, index: usize) -> Range<usize> {
        self.line.range(index)
    }

    fn dictionary(&self) -> Option<&Dictionary> {
        self.line.dictionary()
    }

    fn stretched(&self, index: usize) -> bool {
        self.line.stretched(index)
    }

    fn original_surface(&self, index: usize) -> Option<&str> {
        self.line.original_surface(index)
    }

    fn observe_cell(&self, index: usize, probe: Probe, matched: bool) {
        if index < self.len {
            self.line.observe_cell(index, probe, matched);
        }
    }
}

pub struct LexicalLine<'a> {
    tokens: &'a [NormalizedToken],
    stretch: Vec<bool>,
    dictionary: &'a Dictionary,
}

impl<'a> LexicalLine<'a> {
    pub fn new(
        tokens: &'a [NormalizedToken],
        dictionary: &'a Dictionary,
    ) -> Self {
        Self { tokens, stretch: super::super::token_repair::elongation_marks(tokens), dictionary }
    }

    pub fn tokens(&self) -> &'a [NormalizedToken] {
        self.tokens
    }
}

impl Line for LexicalLine<'_> {
    fn len(&self) -> usize {
        self.tokens.len()
    }

    fn token(&self, index: usize) -> &Token {
        &self.tokens[index].token
    }

    fn range(&self, index: usize) -> Range<usize> {
        self.tokens[index].source_range.clone()
    }

    fn dictionary(&self) -> Option<&Dictionary> {
        Some(self.dictionary)
    }

    fn stretched(&self, index: usize) -> bool {
        self.stretch[index]
    }

    fn original_surface(&self, index: usize) -> Option<&str> {
        Some(self.tokens[index].token.surface.as_ref())
    }
}

impl Line for [NormalizedToken] {
    fn len(&self) -> usize {
        <[NormalizedToken]>::len(self)
    }

    fn token(&self, index: usize) -> &Token {
        &self[index].token
    }

    fn range(&self, index: usize) -> Range<usize> {
        self[index].source_range.clone()
    }

    fn dictionary(&self) -> Option<&Dictionary> {
        None
    }

    fn original_surface(&self, index: usize) -> Option<&str> {
        Some(self[index].token.surface.as_ref())
    }
}

pub struct GrammarLine<'a> {
    pub line: DocumentLine<'a>,
    pub dictionary: &'a Dictionary,
    pub tree: Option<BranchTreeView<'a>>,
}

impl Line for GrammarLine<'_> {
    fn len(&self) -> usize {
        self.line.tokens().len()
    }

    fn token(&self, index: usize) -> &Token {
        &self.line.tokens()[index]
    }

    fn range(&self, index: usize) -> Range<usize> {
        self.line.source_start(index)..self.line.source_end(index)
    }

    fn dictionary(&self) -> Option<&Dictionary> {
        Some(self.dictionary)
    }

    fn original_surface(&self, index: usize) -> Option<&str> {
        Some(self.line.original_surface(index))
    }

    fn head_span(&self, index: usize) -> Option<Range<usize>> {
        self.tree.as_ref()?.head_span(index)
    }

    fn dependent_spans(&self, index: usize) -> Option<Vec<Range<usize>>> {
        self.tree.as_ref()?.dependent_spans(index)
    }
}

impl<L: Line + ?Sized> noun_facet::TokenRun for L {
    fn token_at(&self, index: usize) -> &Token {
        self.token(index)
    }
}

pub struct At<'a, L: Line + ?Sized> {
    line: &'a L,
    index: usize,
}

impl<L: Line + ?Sized> Clone for At<'_, L> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<L: Line + ?Sized> Copy for At<'_, L> {}

impl<'a, L: Line + ?Sized> At<'a, L> {
    pub fn new(line: &'a L, index: usize) -> Option<Self> {
        (index < line.len()).then_some(Self { line, index })
    }

    fn token(&self) -> &'a Token {
        self.line.token(self.index)
    }

    pub(super) fn adjacent(&self) -> bool {
        let start = self.line.range(self.index).start;
        let previous_end = self
            .index
            .checked_sub(1)
            .map_or(0, |previous| self.line.range(previous).end);
        SourceJoin::between(previous_end, start) == SourceJoin::Touching
    }
}

pub trait CondHit {
    fn hit<L: Line + ?Sized>(&self, at: Option<At<L>>) -> bool;
    fn hit_token(&self, token: &Token) -> bool;
    fn hit_text(&self, values: &TextValues) -> bool;
}

impl CondHit for Cond {
    #[inline]
    fn hit<L: Line + ?Sized>(&self, at: Option<At<L>>) -> bool {
        cond_eval::atom_on(at, matches!(self.kind, Kind::Edge), self.neg, |at| match &self.kind {
            Kind::Field(key @ (Key::Dict | Key::DictExact), pats) => {
                dict_hit(*key, pats, at.token(), at.line.dictionary())
            }
            Kind::Field(Key::OriginSurface, pats) => at
                .line
                .original_surface(at.index)
                .is_some_and(|surface| pats.iter().any(|pat| pat.text == surface)),
            Kind::Field(Key::WlspCode, pats) => {
                wlsp_code_hit(pats, at.line, at.index)
            }
            Kind::Field(Key::JoinedNounFacet, pats) => joined_noun_facet_hit(pats, at.line, at.index),
            Kind::Field(key, pats) => field_hit(*key, pats, at.token()),
            Kind::SemClassIds(key, ids) => sem_class_hit(*key, ids, at.token()),
            Kind::Lemma(pats) => lemma_hit(pats, at.token()),
            Kind::Contains(key, texts) => contains_hit(*key, texts, at.token()),
            Kind::Class { key, mask, set, min, max, span } => {
                class_cond_hit(*key, *mask, set, *min, *max, *span, at.token())
            }
            Kind::Form(set) => at.token().form.is_in(*set),
            Kind::NounFacet(ids) => {
                noun_facet::token_has_noun_facet(at.line, at.index, ids)
            }
            Kind::Same(pair) => same_hit(&pair.left, &pair.right, at.token()),
            Kind::Adjacent => at.adjacent(),
            Kind::Stretch => at.line.stretched(at.index),
            Kind::Edge => false,
            Kind::Vacant => is_vacant_slot(at.token()),
            Kind::Extern(ids) => at.line.dictionary().is_some_and(|dictionary| {
                let near = |offset: isize| {
                    let index = at.index.checked_add_signed(offset)?;
                    (index < at.line.len()).then(|| at.line.token(index))
                };
                ids.iter().any(|&id| guards::token_guard_by_id(id, at.token(), &near, dictionary))
            }),
        })
    }

    fn hit_token(&self, token: &Token) -> bool {
        let sense_depends_on_previous = matches!(
            &self.kind,
            Kind::NounFacet(_) | Kind::Field(Key::WlspCode | Key::JoinedNounFacet, _)
        );
        if sense_depends_on_previous && noun_facet::may_be_bound_after_noun(token) {
            return true;
        }
        let found = match &self.kind {
            Kind::Field(key, pats) => field_hit(*key, pats, token),
            Kind::SemClassIds(key, ids) => sem_class_hit(*key, ids, token),
            Kind::Lemma(pats) => lemma_hit(pats, token),
            Kind::Contains(key, texts) => contains_hit(*key, texts, token),
            Kind::Class { key, mask, set, min, max, span } => {
                class_cond_hit(*key, *mask, set, *min, *max, *span, token)
            }
            Kind::Form(set) => token.form.is_in(*set),
            Kind::NounFacet(ids) => noun_facet::token_has_noun_facet(token, 0, ids),
            Kind::Adjacent | Kind::Stretch | Kind::Edge | Kind::Vacant | Kind::Same(..) | Kind::Extern(_) => false,
        };
        found != self.neg
    }

    fn hit_text(&self, values: &TextValues) -> bool {
        let found = match &self.kind {
            Kind::Field(Key::Text(key), pats) => {
                values.get(*key).is_some_and(|value| pats_hit(pats, value))
            }
            Kind::Field(..) => false,
            Kind::Lemma(pats) => values
                .get(Col::Lemma)
                .is_some_and(|value| pats.iter().any(|lemma| pats_hit(std::slice::from_ref(&lemma.pat), value))),
            Kind::Contains(key, texts) => {
                values.get(*key).is_some_and(|value| contains_value_hit(texts, value))
            }
            Kind::Class { key, mask, set, min, max, span } => values
                .get(*key)
                .is_some_and(|value| class_value_hit(value, *mask, set, *min, *max, *span)),
            Kind::Form(_) | Kind::NounFacet(_) | Kind::Adjacent | Kind::Stretch | Kind::Edge | Kind::Vacant | Kind::Same(..)
            | Kind::Extern(_) | Kind::SemClassIds(..) => false,
        };
        found != self.neg
    }
}

pub fn shape_read<'a>(
    text: Cow<'a, str>,
    span: Option<rewrite_syntax::token_cond::CharSlice>,
    filters: &[rewrite_syntax::Filter],
) -> Cow<'a, str> {
    let mut text = match (span, text) {
        (None, text) => text,
        (Some(span), Cow::Borrowed(text)) => {
            Cow::Borrowed(rewrite_syntax::token_cond::slice_chars(text, span.from, span.to))
        }
        (Some(span), Cow::Owned(mut text)) => {
            let bytes = rewrite_syntax::token_cond::char_slice_bytes(&text, span.from, span.to);
            text.truncate(bytes.end);
            text.drain(..bytes.start);
            Cow::Owned(text)
        }
    };
    for &filter in filters {
        text = Cow::Owned(apply_filter(filter, &text));
    }
    text
}

struct TokenRead<'a> {
    token: &'a Token,
}

impl<'a> ReadBindings<'a> for TokenRead<'a> {
    fn token_field(&self, col: Col) -> Cow<'a, str> {
        match_text(self.token, col)
    }
}

fn same_hit(
    left: &rewrite_syntax::token_cond::Operand,
    right: &rewrite_syntax::token_cond::Operand,
    token: &Token,
) -> bool {
    let reads = TokenRead { token };
    ReadMeasure::of(left).equal(&eval_read(left, &reads), &eval_read(right, &reads))
}

pub fn class_cond_hit(
    key: Col,
    mask: u16,
    set: &str,
    min: usize,
    max: usize,
    span: Option<rewrite_syntax::token_cond::CharSlice>,
    token: &Token,
) -> bool {
    if matches!(key, Col::Pos | Col::ConjType) {
        return false;
    }
    class_value_hit(&match_text(token, key), mask, set, min, max, span)
}

pub fn contains_hit(key: Col, texts: &[&str], token: &Token) -> bool {
    contains_value_hit(texts, &match_text(token, key))
}

fn contains_value_hit(texts: &[&str], value: &str) -> bool {
    texts.iter().any(|text| value.contains(text))
}

fn pats_hit(pats: &[Pat], value: &str) -> bool {
    pats.iter().any(|pat| match pat.mode {
        PatMode::Equal | PatMode::Exact => value == pat.text,
        PatMode::Prefix => value.starts_with(pat.text),
        PatMode::Suffix => value.ends_with(pat.text),
    })
}

fn dict_hit(key: Key, pats: &[Pat], token: &Token, dictionary: Option<&Dictionary>) -> bool {
    let Some(dictionary) = dictionary else { return false };
    let surface = surface_for_match(token);
    pats.iter().any(|pat| match key {
        Key::Dict => dictionary.lookup(&surface, pat.text).is_some(),
        _ => dictionary.has_exact_pos_entry(&surface, pat.text),
    })
}

pub fn surface_has_class(token: &Token, class: semantic_class::SemClass) -> bool {
    match surface_for_match(token) {
        Cow::Owned(base) => semantic_class::has(&base, class),
        Cow::Borrowed(_) => semantic_class::has_sym(token.surface.sym(), class),
    }
}

pub fn wlsp_code_hit(
    pats: &[Pat],
    run: &(impl noun_facet::TokenRun + ?Sized),
    index: usize,
) -> bool {
    let mut codes = noun_facet::token_wlsp_codes(run, index);
    codes.any(|code| pats.iter().any(|pat| code.starts_with(pat.text)))
}

pub fn joined_noun_facet_hit(
    pats: &[Pat],
    run: &(impl noun_facet::TokenRun + ?Sized),
    index: usize,
) -> bool {
    let facets = noun_facet::facet_ids(pats.iter().map(|pat| pat.text));
    noun_facet::token_has_joined_noun_facet(run, index, &facets)
}

fn row_has_any(sym: SymbolId, mut classes: impl Iterator<Item = semantic_class::SemClass>) -> bool {
    semantic_class::row_of_sym(sym).is_some_and(|row| classes.any(|class| row.has(class)))
}

fn any_class_of_key(
    key: Key,
    token: &Token,
    mut classes: impl Iterator<Item = semantic_class::SemClass>,
) -> bool {
    match key {
        Key::SemClass => row_has_any(token.lemma.sym(), classes),
        Key::SemClassSuffix => {
            let surface = surface_for_match(token);
            classes.any(|class| semantic_class::ends_with_class(&surface, class))
        }
        Key::SemClassSurface => match surface_for_match(token) {
            Cow::Owned(base) => classes.any(|class| semantic_class::has(&base, class)),
            Cow::Borrowed(_) => row_has_any(token.surface.sym(), classes),
        },
        _ => unreachable!("sense class conditions use only the three keys sc, scs and ss"),
    }
}

pub fn sem_class_hit(key: Key, ids: &[u32], token: &Token) -> bool {
    let classes = ids.iter().filter_map(|&id| semantic_class::SemClass::from_index(id));
    any_class_of_key(key, token, classes)
}

pub fn field_hit(key: Key, pats: &[Pat], token: &Token) -> bool {
    let value = match key {
        Key::Dict | Key::DictExact | Key::OriginSurface | Key::Extern => return false,
        Key::SemClass | Key::SemClassSuffix | Key::SemClassSurface => {
            let classes = pats.iter().filter_map(|pat| semantic_class::class_by_name(pat.text));
            return any_class_of_key(key, token, classes);
        }
        Key::NounClass => {
            let classes = noun_class::token_noun_classes(token);
            return pats.iter().any(|pat| noun_class::class_named(pat.text).is_some_and(|class| classes.contains(&class)));
        }
        Key::Government => return grammar::token_may_govern_ni(token),
        Key::NounFacet => unreachable!("sense facet conditions are lowered to the facet number table, by rewrite at load and by table_eval's run_field_hit for every table cell"),
        Key::WlspCode => {
            return wlsp_code_hit(pats, token, 0);
        }
        Key::JoinedNounFacet => {
            return joined_noun_facet_hit(pats, token, 0);
        }
        Key::Mark => {
            return pats.iter().any(|pat| token.mark.is_named(pat.text));
        }
        Key::Ni => return token.is_ni_case_or_copula(),
        Key::EndsKanji => {
            return surface_for_match(token)
                .chars()
                .next_back()
                .is_some_and(is_unified_kanji_or_repeat_mark);
        }
        Key::FormKind => unreachable!("conjugated form kind conditions are lowered to FormSet conditions at load"),
        Key::Text(Col::Form) => unreachable!("conjugated form conditions are lowered to FormSet conditions at load"),
        Key::Text(Col::Lemma) => return lemma_pats_hit(pats, token),
        Key::Text(Col::Surface) => return surface_pats_hit(pats, token),
        Key::Text(col) => col_text(token, col),
    };
    pats_hit(pats, value)
}

fn whole_hit(pat: &Pat, sym: SymbolId, value: &str) -> bool {
    if pat.has_symbol() {
        return pat.sym == sym.raw();
    }
    value == pat.text
}

fn surface_pats_hit(pats: &[Pat], token: &Token) -> bool {
    if let Cow::Owned(base) = surface_for_match(token) {
        return pats_hit(pats, &base);
    }
    pats.iter().any(|pat| match pat.mode {
        PatMode::Equal | PatMode::Exact => whole_hit(pat, token.surface.sym(), &token.surface),
        _ => pats_hit(std::slice::from_ref(pat), &token.surface),
    })
}

fn lemma_hit(pats: &[LemmaPat], token: &Token) -> bool {
    let lemma = &token.lemma;
    pats.iter().any(|lemma_pat| {
        let pat = &lemma_pat.pat;
        match lemma_pat.test {
            LemmaTest::Headword if pat.has_symbol() => pat.sym == lemma.untagged_sym().raw(),
            LemmaTest::Headword => lemma.untagged() == pat.text,
            LemmaTest::Whole => whole_hit(pat, lemma.text().sym(), lemma.as_str()),
            LemmaTest::HeadwordWithTail => {
                lemma.tail_kind() != TailKind::None
                    && if lemma_pat.has_head_symbol() {
                        lemma_pat.head_sym == lemma.untagged_sym().raw()
                    } else {
                        lemma.untagged().len() + 1 == pat.text.len() && pat.text.starts_with(lemma.untagged())
                    }
            }
            LemmaTest::Affix => pats_hit(std::slice::from_ref(pat), lemma.as_str()),
        }
    })
}

fn lemma_pats_hit(pats: &[Pat], token: &Token) -> bool {
    pats.iter().any(|pat| match pat.mode {
        PatMode::Equal if pat.has_symbol() => {
            pat.sym == token.lemma.text().sym().raw() || pat.sym == token.lemma.untagged_sym().raw()
        }
        PatMode::Equal => token.lemma.as_ref() == pat.text || token.lemma_untagged() == pat.text,
        PatMode::Exact => whole_hit(pat, token.lemma.text().sym(), token.lemma.as_str()),
        _ => pats_hit(std::slice::from_ref(pat), token.lemma.as_str()),
    })
}

pub fn group_hit<L: Line + ?Sized>(group: &[Cond], at: Option<At<L>>) -> bool {
    group.iter().all(|cond| cond.hit(at))
}

#[inline]
pub fn alts_hit<L: Line + ?Sized>(alts: &[Vec<Cond>], at: Option<At<L>>) -> bool {
    cond_eval::dnf(alts, |cond| cond.hit(at))
}

#[inline]
pub fn alts_token_hit(alts: &[Vec<Cond>], token: &Token) -> bool {
    cond_eval::any_term(alts, |cond| cond.hit_token(token))
}

#[inline]
pub fn alts_text_hit(alts: &[Vec<Cond>], values: &TextValues) -> bool {
    cond_eval::any_term(alts, |cond| cond.hit_text(values))
}

pub struct Origin<'a> {
    slot: usize,
    tokens: [Option<&'a Token>; MAX_SLOTS],
    runs: Vec<Option<Vec<&'a Token>>>,
    left: Vec<Vec<&'a Token>>,
    right: Vec<Vec<&'a Token>>,
}

impl<'a> Origin<'a> {
    pub fn new<L: Line + ?Sized>(
        line: &'a L,
        row: &Row,
        offsets: &Offsets,
        slot: usize,
    ) -> Self {
        let mut tokens = [None; MAX_SLOTS];
        for (place, &offset) in tokens.iter_mut().zip(offsets) {
            if offset != NONE {
                *place = Some(line.token(offset as usize));
            }
        }
        let mut origin = Self {
            slot, tokens, runs: Vec::new(), left: Vec::new(), right: Vec::new(),
        };
        let collect = |range: Range<usize>| -> Vec<&'a Token> {
            range.map(|index| line.token(index)).collect()
        };
        if row.reads.runs {
            origin.runs = (0..row.slots.len())
                .map(|index| {
                    (row.slots[index].quant != Quant::One)
                        .then(|| collect(slot_tokens(&row.slots, offsets, index)))
                })
                .collect();
        }
        if let Some(ctx) = &row.ctx {
            let (start, end) = (pattern_start(offsets), offsets[END] as usize);
            if row.reads.left {
                origin.left = ctx_ranges(line, &ctx.left, true, start as i64 - 1)
                    .into_iter().map(collect).collect();
            }
            if row.reads.right {
                origin.right = ctx_ranges(line, &ctx.right, false, end as i64)
                    .into_iter().map(collect).collect();
            }
        }
        origin
    }

    pub fn token(&self, relative: i32) -> &'a Token {
        usize::try_from(self.slot as i64 + i64::from(relative))
            .ok()
            .and_then(|target| self.tokens.get(target).copied().flatten())
            .expect("a reference points only to a slot that consumes one token (the parser checks this)")
    }

    pub fn text(&self, place: Place, col: Col) -> Cow<'a, str> {
        let joined = |tokens: &[&'a Token]| -> Cow<'a, str> {
            Cow::Owned(concat_col(tokens.iter().copied(), col))
        };
        match place {
            Place::Slot(relative) => {
                let run = usize::try_from(self.slot as i64 + i64::from(relative))
                    .ok()
                    .and_then(|target| self.runs.get(target))
                    .and_then(Option::as_ref);
                match run {
                    Some(tokens) => joined(tokens),
                    None => Cow::Borrowed(col_text(self.token(relative), col)),
                }
            }
            Place::Left(item) => joined(&self.left[usize::from(item)]),
            Place::Right(item) => joined(&self.right[usize::from(item)]),
        }
    }
}

pub fn pattern_start(offsets: &Offsets) -> usize {
    offsets[..END].iter().copied().filter(|&offset| offset != NONE)
        .min().unwrap_or(offsets[END]) as usize
}

pub fn ctx_ranges<L: Line + ?Sized>(
    tokens: &L,
    items: &[Slot],
    left: bool,
    edge: i64,
) -> Vec<Range<usize>> {
    ctx_spans(tokens, items, left, edge).into_iter().map(|(range, _)| range).collect()
}

pub fn ctx_spans<L: Line + ?Sized>(
    tokens: &L,
    items: &[Slot],
    left: bool,
    edge: i64,
) -> Vec<(Range<usize>, i64)> {
    let dir = if left { Dir::Back } else { Dir::Forward };
    let len = tokens.len() as i64;
    let mut ranges: Vec<(Range<usize>, i64)> = vec![(0..0, edge); items.len()];
    let mut next = edge;
    for walked in 0..items.len() {
        let index = dir.index(items.len(), walked);
        let slot = &items[index];
        if slot.quant.is_lazy() {
            unreachable!("a context column that holds a lazy repetition cannot be referenced");
        }
        let skip = CONTEXT_SKIP.unless_reading_vacant(slot.sees_vacant);
        let tested = slot.quant != Quant::One;
        let eaten = eat(tokens, dir, skip, next, slot.quant.max_cells(), |at| {
            !tested || (0 <= at && at < len && hit_at(tokens, &slot.alts, at))
        });
        let (low, high) =
            if left { (eaten.end + 1, eaten.begin + 1) } else { (eaten.begin, eaten.end) };
        let (low, high) = (low.clamp(0, len), high.clamp(0, len));
        ranges[index] = (if low < high { low as usize..high as usize } else { 0..0 }, eaten.begin);
        next = eaten.end;
    }
    ranges
}

pub fn col_text(token: &Token, col: Col) -> &str {
    match col {
        Col::Surface => &token.surface,
        Col::Lemma => token.lemma.as_str(),
        Col::LemmaBase => token.lemma_base(),
        Col::Kana => &token.kana,
        Col::LemmaKana => &token.lemma_kana,
        Col::Pos => token.pos.as_str(),
        Col::ConjType => token.conjugation_type.as_str(),
        Col::Form => token.form.as_str(),
    }
}

pub fn surface_for_match(token: &Token) -> Cow<'_, str> {
    let base = token.mark.elongated.then(|| elongation_base(&token.surface)).flatten();
    match base {
        Some(base) => Cow::Owned(base),
        None => Cow::Borrowed(token.surface.as_str()),
    }
}

pub fn match_text(token: &Token, col: Col) -> Cow<'_, str> {
    match col {
        Col::Surface => surface_for_match(token),
        other => Cow::Borrowed(col_text(token, other)),
    }
}

pub fn concat_match_text_into<'t>(
    out: &mut String,
    tokens: impl Iterator<Item = &'t Token>,
    col: Col,
) {
    tokens.for_each(|token| out.push_str(&match_text(token, col)));
}

fn concat_col<'t>(tokens: impl Iterator<Item = &'t Token>, col: Col) -> String {
    let mut out = String::new();
    concat_col_into(&mut out, tokens, col);
    out
}

pub fn concat_col_into<'t>(
    out: &mut String,
    tokens: impl Iterator<Item = &'t Token>,
    col: Col,
) {
    out.extend(tokens.map(|token| col_text(token, col)));
}

const UDAN_FROM: &str = "きぎしちにびみりい";
const UDAN_TO: &str = "くぐすつぬぶむるう";
const EDAN_FROM: &str = "えけげせてねべめれ";
const EDAN_TO: &str = "うくぐすつぬぶむる";

pub(crate) fn apply_filter(filter: rewrite_syntax::Filter, text: &str) -> String {
    use super::super::token_repair::katakana_to_hiragana;
    use jk_trans_text::kana_char::hiragana_to_katakana;
    match filter {
        rewrite_syntax::Filter::Kata => text.chars().map(hiragana_to_katakana).collect(),
        rewrite_syntax::Filter::Hira => text.chars().map(katakana_to_hiragana).collect(),
        rewrite_syntax::Filter::NoLong => {
            strip_elongation(text).unwrap_or_else(|| text.to_string())
        }
        rewrite_syntax::Filter::ElongBase => {
            elongation_base(text).unwrap_or_else(|| text.to_string())
        }
        rewrite_syntax::Filter::Udan => {
            let mut chars: Vec<char> = text.chars().collect();
            if let Some(last) = chars.last_mut()
                && let Some(at) = UDAN_FROM.chars().position(|c| c == *last)
            {
                *last = UDAN_TO.chars().nth(at).unwrap_or(*last);
            }
            chars.into_iter().collect()
        }
        rewrite_syntax::Filter::Edan => {
            let mut chars: Vec<char> = text.chars().collect();
            if let Some(last) = chars.last_mut()
                && let Some(at) = EDAN_FROM.chars().position(|c| c == *last)
            {
                *last = EDAN_TO.chars().nth(at).unwrap_or(*last);
            }
            chars.into_iter().collect()
        }
        rewrite_syntax::Filter::Godan => crate::ja_head::godan_of(text).to_owned(),
        rewrite_syntax::Filter::Row => {
            crate::ja_head::conj_row_of(text).unwrap_or_default().to_owned()
        }
        rewrite_syntax::Filter::Dict => {
            crate::ja_head::dictionary_form_of(text).unwrap_or_else(|| text.to_owned())
        }
        rewrite_syntax::Filter::Stretch => text
            .chars()
            .filter(|&ch| ch != 'ー')
            .map(|ch| match ch {
                'あ' => 'ぁ',
                'い' => 'ぃ',
                'う' => 'ぅ',
                'え' => 'ぇ',
                'お' => 'ぉ',
                'ウ' => 'ゥ',
                other => other,
            })
            .collect(),
    }
}
