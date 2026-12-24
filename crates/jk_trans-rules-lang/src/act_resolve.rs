use std::ops::Range;

use jk_trans_rules_ir::form_set::FormSet;
use jk_trans_rules_ir::store::Store;
use jk_trans_text::kana_char::is_katakana_spelling;

use crate::act_ast::{
    ActExpr, ActionSyntax, ArgFault, BlankArg, BlankShape, DollarSite, EditBody, EditItem,
    FormCut, HeadWord, NamedCandidate, ReferenceSite, SelfKind, SelfSuffix, SplitPiece, TextSpan,
    ValueExpr,
};
use crate::act_census::{ReadTally, by_form_owner, edit_key_forms, filter_form};
use crate::act_grammar::{TOKEN_EDIT_KEYS, UNCLOSED_TOKEN, UNKNOWN_ACTION};
use crate::cell_parse::{ActSpec, EditSpec, FieldSpec, Piece, Text};
use crate::cond_parse::unknown_form_message;
use jk_trans_rules_ir::value_text::LEADING_EQUALS_MESSAGE;
use crate::grammar_base::char_slice;
use crate::head_inventory::{CONJUGATION_FORM_KIND, CONJUGATION_TYPE_KIND, POS_KIND, check_listed};
use crate::rewrite_syntax::token_cond::CharSlice;
use crate::rewrite_syntax::{Col, Filter, Place, Stage};
use crate::rule_literals::{unnormalized_detail, unnormalized_error};
use crate::syntax::Spanned;

const LOOSE_PAREN: &str = "a parenthesis inside the value is unmatched or extra (wrap in double quotes to use it as text)";
pub(crate) const BLANK_WORDS: &str = "a blank argument is `moved` or `name [moved]`";
pub(crate) const EMPTY_QUOTES: &str = "empty quotes `\"\"` are not used (write an empty value as `key=`)";
pub(crate) const DOLLAR_SHAPE: &str = "$ takes the form $s, $k or $name.column";
pub(crate) const BASE_RANGE: &str = "the merge base slot must be inside the range of merged slots";
pub(crate) const SPAN_COLUMN_MESSAGE: &str = "a character span `[a:b]` is used only on columns s l lb k";
pub(crate) const SLOT_TOO_BIG: &str = "slot number exceeds i32";
pub(crate) const PLACE_SINGLE_ONLY: &str = "$name.column is used only in actions given to a single slot, or in merge";
pub(crate) const COPY_SINGLE_ONLY: &str = "copy can be given to a single slot only";
pub(crate) const PLACE_ONE_TOKEN: &str =
    "part-of-speech and inflection columns (p t f) can be read only from a slot that consumes one token (optional and repeat slots: s l lb k)";
pub(crate) const CONTEXT_STRING_COLUMN: &str = "a context item allows reading columns s l lb k only";
pub(crate) const CONTEXT_NO_INDEX: &str = "do not put [i] on a context item name";
pub(crate) const NAME_NEEDS_COLUMN: &str = "$name needs a .column (s l lb k p t f) after it";
pub(crate) const GODAN_COLUMN: &str = "the conversion suffix `|godan` is used only on the inflection type column (t)";
pub(crate) const FILTER_COLUMN: &str = "the conversion suffixes `|kata`, `|hira`, `|nolong`, `|udan`, `|edan`, `|stretch`, `|row`, `|dict` and `|elbase` are used only on columns s l lb k";
pub(crate) const POS_NO_DOLLAR: &str = "$ is not used in the part-of-speech argument of retag";
pub(crate) const FORM_NO_COLON: &str = "inflected form condition has no :";
pub(crate) const UNKNOWN_FILTER: &str = "`|` right after a reference is a conversion suffix, so a known conversion name must follow (write a literal `|` in quotes: `$name.s\"|\"`)";
pub(crate) const ROW_FILTER_USE: &str = "`|row` is used only on an inflection type value (`t=$name.s|row`)";
pub(crate) const VALUE_DOLLAR_SHAPE: &str = "$ takes the form $s, $k or $relative_position.column (e.g. $-1.k)";
pub(crate) const FIELD_REF_SHAPE: &str = "a $ in a p, t or f value must be one reference forming the whole value, with the same column as the key (e.g. p=$su.p → p=$-1.p; for the inflection type, `t=$name.t|godan` and `t=$name.s|row` also work)";
pub(crate) const TOKEN_ARGS_SHAPE: &str = "token arguments take the form s=… p=… l=… t=… f=… k=… r=…";
pub(crate) const READING_SHAPE: &str = "an r= value must be a non-empty literal written only in katakana (and ー)";
pub(crate) const TOKEN_ARG_LOOSE: &str = "each token argument word is one `key=value` (quote a value containing spaces: `l=\"a b\"`)";
pub(crate) const NO_ORTH_REPEATED: &str = "no_orth is repeated";
pub(crate) const INHERIT_STAGE: &str = "inherit is used only in analysis stage tables";
pub(crate) const INHERIT_REPEATED: &str = "inherit is repeated";
pub(crate) const FRESH_STAGE: &str = "fresh is used only in analysis stage tables";
pub(crate) const FRESH_REPEATED: &str = "fresh is repeated";
pub(crate) const VALUE_IS_EQUALS: &str = "the value = is not used (leave it out to keep the original value)";
pub(crate) const KEY_REPEATED: &str = "token key is repeated";
pub(crate) const INHERIT_WITH_FRESH: &str = "inherit cannot be used with fresh or no_orth";
pub(crate) const KEEP_STAGE: &str = "keep is used only in local retagging tables (lexical)";
pub(crate) const BLANK_COPY_STAGE: &str = "analysis stage tables do not use blank or copy";
pub(crate) const BLANK_ARGS_ONE: &str = "blank does not have exactly 1 argument";
pub(crate) const BLANK_ARG_SHAPE: &str = "the blank argument is moved or `relative_position [moved]`";
pub(crate) const LEMMA_ARGS_ONE: &str = "lemma does not have exactly 1 argument";
pub(crate) const RETAG_ARGS_TWO: &str = "retag does not have exactly 2 arguments";
pub(crate) const INHERIT_SPLIT_ONLY: &str = "inherit is used only in split pieces";
pub(crate) const SPLIT_PIECE_SHAPE: &str = "split piece is not token(...)";
pub(crate) const SPLIT_PIECES_FEW: &str = "fewer than 2 split pieces";
pub(crate) const SPLIT_SURFACE: &str =
    "the surface of a leading split piece must be non-empty text (or a value made only of text and $name.column)";

pub(crate) trait RefScope {
    fn first(&self) -> usize;
    fn last(&self) -> usize;
    fn merge(&self) -> bool;
    fn single(&self, text: &str) -> Result<usize, Spanned>;
    fn is_one_token(&self, slot: usize) -> bool;
    fn has_slot_name(&self, name: &str) -> bool;
    fn context_item(&self, name: &str) -> Option<(bool, usize)>;
    fn is_reject_context(&self, name: &str) -> bool;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotRole {
    Copy,
    Place,
}

pub(crate) fn checked_slot(
    scope: &dyn RefScope,
    name: &str,
    role: SlotRole,
) -> Result<usize, Spanned> {
    if role == SlotRole::Copy && scope.first() != scope.last() {
        return Err(Spanned::new(0, name.len(), COPY_SINGLE_ONLY));
    }
    if role == SlotRole::Place && scope.first() != scope.last() && !scope.merge() {
        return Err(Spanned::new(0, name.len(), PLACE_SINGLE_ONLY));
    }
    let source = scope.single(name)?;
    if !scope.is_one_token(source) {
        let what = match role {
            SlotRole::Copy => "copy and blank(name)",
            SlotRole::Place => "this reference",
        };
        return Err(Spanned::new(
            0,
            name.len(),
            format!("{what} cannot point to an optional (`?`) or repeat (`*`) slot (if it is empty there is no token to read)"),
        ));
    }
    Ok(source)
}

pub(crate) fn slot_ref(scope: &dyn RefScope, text: &str) -> Result<i32, String> {
    let role = if scope.merge() { SlotRole::Place } else { SlotRole::Copy };
    let source = checked_slot(scope, text, role).map_err(|error| error.message)?;
    if scope.merge() && !(scope.first()..=scope.last()).contains(&source) {
        return Err(BASE_RANGE.to_string());
    }
    i32::try_from(source).map_err(|_| SLOT_TOO_BIG.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FreshInherit {
    Allowed,
    Refused,
}

#[derive(Clone, Copy)]
pub(crate) struct ActProfile {
    keep: bool,
    blank_copy: bool,
    fresh_inherit: FreshInherit,
}

impl ActProfile {
    pub(crate) fn of(stage: Stage) -> Self {
        ActProfile {
            keep: stage == Stage::Lexical,
            blank_copy: stage != Stage::Analysis,
            fresh_inherit: if stage == Stage::Analysis {
                FreshInherit::Allowed
            } else {
                FreshInherit::Refused
            },
        }
    }
}

pub(crate) struct ActFault {
    pub message: String,
    pub at: Option<TextSpan>,
}

type Resolved<T> = Result<T, ActFault>;

fn written_values<'x>(field: &FieldSpec<'x>) -> impl Iterator<Item = &'x str> {
    let (one, other) = match field {
        FieldSpec::Set(text) => (Some(*text), None),
        FieldSpec::ByForm { yes, no, .. } => (Some(*yes), Some(*no)),
        _ => (None, None),
    };
    one.into_iter().chain(other)
}

fn filter_column_ok(col: Col, filter: Filter) -> bool {
    if filter == Filter::Godan { col == Col::ConjType } else { col.is_string_key() }
}

fn text_filter_ok(col: Col, filter: Filter) -> bool {
    filter != Filter::Row && filter_column_ok(col, filter)
}

fn neutral_parts(value: &ValueExpr, form: Option<FormCut>) -> Vec<Range<usize>> {
    let references = value.sites.iter().map(|cut| {
        let marked = if cut.site.self_marker.is_some() { 2 } else { 1 };
        cut.at as usize..cut.named_end.unwrap_or(cut.at + marked) as usize
    });
    let separators = form.into_iter().flat_map(|form| std::iter::once(form.question).chain(form.colon));
    references.chain(separators.map(|at| at as usize..at as usize + 1)).collect()
}

fn self_column(marker: SelfKind) -> (&'static str, Col) {
    match marker {
        SelfKind::Surface => ("s", Col::Surface),
        SelfKind::Kana => ("k", Col::Kana),
    }
}

fn self_unknown_suffix_message(marker: SelfKind) -> String {
    let (letter, _) = self_column(marker);
    format!("do not put `|` right after `${letter}` (it takes no conversion suffix; quote a literal `|`, as in `${letter}\"|\"`)")
}

fn self_suffix_message(marker: SelfKind, filter: Filter, word: &str) -> String {
    let (letter, col) = self_column(marker);
    let literal = format!("`${letter}\"|{word}\"`");
    if text_filter_ok(col, filter) {
        format!("`${letter}` takes no conversion suffix (name the slot and write `$name.{letter}|{word}`; for literal text use {literal})")
    } else {
        format!("`${letter}` takes no conversion suffix (for literal text use {literal})")
    }
}

struct Found {
    place: Place,
    col: Col,
    slice: Option<CharSlice>,
    filters: Vec<Filter>,
}

struct Binder<'a> {
    scope: &'a dyn RefScope,
    source: &'a str,
    tally: &'a ReadTally,
}

impl Binder<'_> {
    fn name_with_index<'s>(&'s self, site: &DollarSite) -> &'s str {
        let end = site.index.map_or(site.name.end, |index| index.end);
        &self.source[site.name.start as usize..end as usize]
    }

    fn check_ref_tail(named: &NamedCandidate) -> Result<(), String> {
        let col = named.col.0;
        match &named.slice {
            Err(fault) => {
                if let Some(counted) = fault.counted {
                    counted.count();
                }
                return Err(fault.message.clone());
            }
            Ok(Some(_)) if !col.is_string_key() => return Err(SPAN_COLUMN_MESSAGE.to_string()),
            Ok(_) => {}
        }
        for &(filter, _) in &named.filters {
            if !filter_column_ok(col, filter) {
                let message = if filter == Filter::Godan { GODAN_COLUMN } else { FILTER_COLUMN };
                return Err(message.to_string());
            }
        }
        if named.unknown_suffix {
            return Err(UNKNOWN_FILTER.to_string());
        }
        Ok(())
    }

    fn place(&self, site: &DollarSite) -> Result<Option<Place>, String> {
        let scope = self.scope;
        let bare = &self.source[site.name.range()];
        let name = self.name_with_index(site);
        let known = scope.has_slot_name(bare);
        let ctx_item = scope.context_item(bare).filter(|_| !known);
        let single_only = || -> Result<(), String> {
            if scope.first() != scope.last() && !scope.merge() {
                return Err(PLACE_SINGLE_ONLY.to_string());
            }
            Ok(())
        };
        let named = site.named.as_ref();
        match (known, ctx_item, named) {
            (true, _, Some(named)) => {
                let col = named.col.0;
                single_only()?;
                let slot = scope.single(name).map_err(|error| error.message)?;
                if !scope.is_one_token(slot) && !col.is_string_key() {
                    return Err(PLACE_ONE_TOKEN.to_string());
                }
                Self::check_ref_tail(named)?;
                let slot = i32::try_from(slot).map_err(|_| SLOT_TOO_BIG.to_string())?;
                Ok(Some(Place::Slot(slot)))
            }
            (false, Some((is_left, index)), Some(named)) => {
                if !named.col.0.is_string_key() {
                    return Err(CONTEXT_STRING_COLUMN.to_string());
                }
                if name != bare {
                    return Err(CONTEXT_NO_INDEX.to_string());
                }
                single_only()?;
                Self::check_ref_tail(named)?;
                let item = u8::try_from(index)
                    .map_err(|_| format!("context item number exceeds u8: {index}"))?;
                Ok(Some(if is_left { Place::Left(item) } else { Place::Right(item) }))
            }
            (true, _, None) if !matches!(bare, "s" | "k") => Err(NAME_NEEDS_COLUMN.to_string()),
            (false, None, Some(_)) if scope.is_reject_context(bare) => {
                Err(format!("{bare} is an item of the reject context column, so it cannot be read as $name.column"))
            }
            (false, None, Some(_)) if !name.is_empty() && !matches!(name, "s" | "k") => {
                Err(format!("unknown name: {name}"))
            }
            _ if site.self_marker.is_none() => Err(DOLLAR_SHAPE.to_string()),
            _ => Ok(None),
        }
    }

    fn found_ref(&self, site: &DollarSite) -> Result<Option<Found>, String> {
        let Some(place) = self.place(site)? else { return Ok(None) };
        let Some(named) = &site.named else { return Ok(None) };
        let col = named.col.0;
        if !matches!(place, Place::Slot(_)) && !col.is_string_key() {
            return Ok(None);
        }
        let slice = match &named.slice {
            Ok(Some(cut)) => {
                let slice = char_slice(cut.from, cut.to)?;
                self.tally.form("ref_slice");
                Some(slice)
            }
            Ok(None) => None,
            Err(fault) => return Err(fault.message.clone()),
        };
        let text_col = col.is_string_key();
        let mut filters = Vec::with_capacity(named.filters.len());
        for &(filter, _) in &named.filters {
            let godan = filter == Filter::Godan;
            if text_col == godan || (godan && col != Col::ConjType) {
                return Ok(None);
            }
            self.tally.form(filter_form(filter));
            filters.push(filter);
        }
        self.tally.form("dollar_named");
        Ok(Some(Found { place, col, slice, filters }))
    }
}

pub(crate) fn audit(
    syntax: &ActionSyntax,
    raw: &str,
    scope: &dyn RefScope,
) -> Result<(), Spanned> {
    let silent = ReadTally::silent();
    let binder = Binder { scope, source: syntax.view.text(), tally: &silent };
    let word_error = |word: TextSpan, error: Spanned| error.shifted(word.start as usize);
    let mut cursor = 0u32;
    for reference in &syntax.references {
        match *reference {
            ReferenceSite::CopySource(word) | ReferenceSite::BlankSource(word) => {
                let name = &raw[word.range()];
                checked_slot(scope, name, SlotRole::Copy)
                    .map_err(|error| word_error(word, error))?;
            }
            ReferenceSite::MergeBase(word) => {
                let name = &raw[word.range()];
                let slot = checked_slot(scope, name, SlotRole::Place)
                    .map_err(|error| word_error(word, error))?;
                if slot < scope.first() || slot > scope.last() {
                    return Err(Spanned::new(word.start as usize, word.len(), BASE_RANGE));
                }
            }
            ReferenceSite::Dollar(index) => {
                let site = &syntax.dollars[index as usize];
                if site.at < cursor {
                    continue;
                }
                match binder.place(site) {
                    Err(message) => {
                        let len = if message == DOLLAR_SHAPE {
                            1
                        } else {
                            1 + binder.name_with_index(site).len()
                        };
                        let shown = syntax.view.raw_range(TextSpan::of(
                            site.at as usize,
                            site.at as usize + len,
                        ));
                        return Err(Spanned::new(shown.start as usize, shown.len(), message));
                    }
                    Ok(None) => cursor = site.at + 2,
                    Ok(Some(_)) => {
                        let used = site.named.as_ref().map_or(0, |named| named.used);
                        cursor = site.at + 1 + used;
                    }
                }
            }
        }
    }
    Ok(())
}

fn untouched<'x>() -> EditSpec<'x> {
    EditSpec {
        surface: Text::Keep,
        pos: FieldSpec::Keep,
        lemma: Text::Keep,
        conj_type: FieldSpec::Keep,
        form: FieldSpec::Keep,
        kana: Text::Keep,
        reading: None,
        fresh: None,
        inherit: false,
        no_orth: false,
    }
}

fn claimed_before(seen: &mut [bool], key: u8) -> bool {
    let slot = TOKEN_EDIT_KEYS.iter().position(|&candidate| candidate == key);
    std::mem::replace(&mut seen[slot.unwrap_or(0)], true)
}

pub(crate) struct Resolution<'a, 'x> {
    syntax: &'a ActionSyntax,
    source: &'x str,
    binder: Binder<'a>,
    store: Store<'x>,
    profile: ActProfile,
}

impl<'a, 'x: 'a> Resolution<'a, 'x> {
    pub(crate) fn new(
        syntax: &'a ActionSyntax,
        source: &'x str,
        scope: &'a dyn RefScope,
        profile: ActProfile,
        store: Store<'x>,
        tally: &'a ReadTally,
    ) -> Self {
        let binder = Binder { scope, source, tally };
        Resolution { syntax, source, binder, store, profile }
    }

    fn tally(&self) -> &ReadTally {
        self.binder.tally
    }

    fn tally_quoting(&self, span: TextSpan) {
        if self.tally().active() {
            self.tally().quoting(self.syntax.view.run(span));
        }
    }

    fn note_value(&self, span: TextSpan, neutral: &[Range<usize>]) -> Resolved<()> {
        self.tally_quoting(span);
        let run = self.syntax.view.run(span);
        if run.has_bare_equals() {
            return self.fault(LEADING_EQUALS_MESSAGE, span);
        }
        if let Some(paren) = run.loose_paren() {
            return self.fault(LOOSE_PAREN, paren);
        }
        match run.mixed_piece(neutral) {
            Some((fault, found)) => self.fault(fault.headline(), found),
            None => Ok(()),
        }
    }

    fn scope(&self) -> &dyn RefScope {
        self.binder.scope
    }

    fn fault<T>(&self, message: impl Into<String>, at: TextSpan) -> Resolved<T> {
        Err(ActFault { message: message.into(), at: Some(self.syntax.view.raw_range(at)) })
    }

    fn whole(&self) -> TextSpan {
        self.syntax.view.whole()
    }

    fn text_of(&self, span: TextSpan) -> &'x str {
        &self.source[span.range()]
    }

    fn slot_of(&self, word: TextSpan) -> Resolved<i32> {
        slot_ref(self.scope(), self.text_of(word)).or_else(|message| self.fault(message, word))
    }

    fn literal(&self, span: TextSpan, from: u32, to: u32) -> &'x str {
        let start = span.start as usize;
        &self.source[start + from as usize..start + to as usize]
    }

    fn whole_literal(&self, span: TextSpan) -> &'x str {
        self.text_of(span)
    }

    fn listed(&self, kind: &str, text: &str, at: TextSpan) -> Resolved<()> {
        check_listed(Some(kind), text).or_else(|message| self.fault(message, at))
    }

    fn listed_field(&self, kind: &str, field: &FieldSpec<'x>, at: TextSpan) -> Resolved<()> {
        let mut named = written_values(field).filter(|text| !text.is_empty());
        named.try_for_each(|text| self.listed(kind, text, at))
    }

    fn listed_form(&self, field: &FieldSpec<'x>, at: TextSpan) -> Resolved<()> {
        match field {
            FieldSpec::ByForm { prefix, .. } if FormSet::prefixed(prefix).is_empty() => {
                self.fault(unknown_form_message(prefix), at)
            }
            _ => self.listed_field(CONJUGATION_FORM_KIND, field, at),
        }
    }

    fn listed_pos(&self, spec: &EditSpec<'x>, at: TextSpan) -> Resolved<()> {
        if !matches!(spec.conj_type, FieldSpec::Keep | FieldSpec::Set("")) {
            return Ok(());
        }
        written_values(&spec.pos).try_for_each(|text| self.listed(POS_KIND, text, at))
    }

    fn surface_value(&self, value: &ValueExpr) -> Resolved<Text<'x>> {
        let text = self.text_value(value)?;
        match text {
            Text::Lit(literal) => match unnormalized_detail(literal) {
                Some(detail) => self.fault(unnormalized_error(&detail), value.span),
                None => Ok(text),
            },
            _ => Ok(text),
        }
    }

    fn by_form(&self, value: &ValueExpr, owner: &'static str) -> Resolved<FieldSpec<'x>> {
        let len = value.span.len() as u32;
        match value.form {
            Some(FormCut { question, colon }) => {
                self.tally().form(owner);
                let Some(colon) = colon else { return self.fault(FORM_NO_COLON, value.span) };
                Ok(FieldSpec::ByForm {
                    prefix: self.literal(value.span, 0, question),
                    yes: self.literal(value.span, question + 1, colon),
                    no: self.literal(value.span, colon + 1, len),
                })
            }
            None => Ok(FieldSpec::Set(self.whole_literal(value.span))),
        }
    }

    fn retag_pos(&self, value: &ValueExpr) -> Resolved<FieldSpec<'x>> {
        self.note_value(value.span, &neutral_parts(value, value.form))?;
        if self.text_of(value.span) == "=" {
            self.tally().form("field_equals_keep");
            return Ok(FieldSpec::Keep);
        }
        if !value.sites.is_empty() {
            return self.fault(POS_NO_DOLLAR, value.span);
        }
        self.by_form(value, "by_form_retag")
    }

    fn reference_field(&self, value: &ValueExpr, col: Col) -> Resolved<FieldSpec<'x>> {
        let Some(first) = value.sites.first().filter(|cut| cut.at == 0) else {
            return self.fault(FIELD_REF_SHAPE, value.span);
        };
        let found = match self.binder.found_ref(&first.site) {
            Ok(found) => found,
            Err(message) => return self.fault(message, value.span),
        };
        let whole_value = first.named_end == Some(value.span.len() as u32);
        match found {
            Some(Found { place: Place::Slot(relative), col: found, slice: None, filters })
                if filters.is_empty() && found == col && whole_value =>
            {
                self.tally().form("new_field_ref");
                Ok(FieldSpec::Ref(relative, found))
            }
            Some(Found { place: Place::Slot(relative), col: Col::ConjType, slice: None, filters })
                if col == Col::ConjType && matches!(filters[..], [Filter::Godan]) && whole_value =>
            {
                self.tally().form("new_field_ref_godan");
                Ok(FieldSpec::RefGodan(relative))
            }
            Some(Found { place: Place::Slot(relative), col: found, slice: None, filters })
                if col == Col::ConjType
                    && found.is_string_key()
                    && matches!(filters[..], [Filter::Row])
                    && whole_value =>
            {
                self.tally().form("new_field_ref_row");
                Ok(FieldSpec::RefRow(relative, found))
            }
            _ => self.fault(FIELD_REF_SHAPE, value.span),
        }
    }

    fn new_field(&self, value: &ValueExpr, col: Col) -> Resolved<FieldSpec<'x>> {
        self.note_value(value.span, &neutral_parts(value, value.form))?;
        if value.sites.is_empty() {
            return self.by_form(value, by_form_owner(col));
        }
        self.reference_field(value, col)
    }

    fn template(&self, value: &ValueExpr) -> Resolved<Text<'x>> {
        let len = value.span.len() as u32;
        let mut parts: Vec<Piece<'x>> = Vec::new();
        let mut cursor = 0u32;
        for cut in &value.sites {
            if cut.at < cursor {
                continue;
            }
            if cut.at > cursor {
                parts.push(Piece::Lit(self.literal(value.span, cursor, cut.at)));
            }
            let site = &cut.site;
            let (piece, next) = match self.binder.found_ref(site) {
                Ok(Some(found)) if found.filters.contains(&Filter::Row) => {
                    return self.fault(ROW_FILTER_USE, value.span);
                }
                Ok(Some(found)) => {
                    let filters = self.store.slice(&found.filters);
                    let piece = Piece::Ref(found.place, found.col, found.slice, filters);
                    (piece, cut.named_end.unwrap_or(cut.at + 1))
                }
                Ok(None) => match (site.self_marker, &site.self_suffix) {
                    (Some(marker), Some(SelfSuffix::Filter(suffix))) => {
                        let word = self.text_of(suffix.word);
                        let message = self_suffix_message(marker, suffix.filter, word);
                        return self.fault(message, value.span);
                    }
                    (Some(marker), Some(SelfSuffix::Unknown)) => {
                        return self.fault(self_unknown_suffix_message(marker), value.span);
                    }
                    (Some(SelfKind::Surface), None) => {
                        self.tally().form("dollar_self_surface");
                        (Piece::Surface, cut.at + 2)
                    }
                    (Some(SelfKind::Kana), None) => {
                        self.tally().form("dollar_self_kana");
                        (Piece::Kana, cut.at + 2)
                    }
                    (None, _) => return self.fault(VALUE_DOLLAR_SHAPE, value.span),
                },
                Err(message) => return self.fault(message, value.span),
            };
            parts.push(piece);
            cursor = next;
        }
        if cursor < len {
            parts.push(Piece::Lit(self.literal(value.span, cursor, len)));
        }
        Ok(Text::Tpl(self.store.slice(&parts)))
    }

    fn text_value(&self, value: &ValueExpr) -> Resolved<Text<'x>> {
        self.note_value(value.span, &neutral_parts(value, None))?;
        if self.text_of(value.span) == "=" {
            self.tally().form("value_equals_keep");
            return Ok(Text::Keep);
        }
        if value.sites.is_empty() {
            return Ok(Text::Lit(self.whole_literal(value.span)));
        }
        self.template(value)
    }

    fn reading_literal(&self, value: &ValueExpr) -> Resolved<&'x str> {
        self.note_value(value.span, &neutral_parts(value, None))?;
        let literal = value.sites.is_empty().then(|| self.whole_literal(value.span));
        match literal {
            Some(text) if is_katakana_spelling(text) => Ok(text),
            _ => self.fault(READING_SHAPE, value.span),
        }
    }

    fn edit(&self, body: &EditBody, fresh_inherit: FreshInherit) -> Resolved<EditSpec<'x>> {
        let items = match &body.items {
            Ok(items) => items,
            Err(ArgFault::NotKeyFirst(span)) => return self.fault(TOKEN_ARGS_SHAPE, *span),
            Err(ArgFault::LooseWord(span)) => return self.fault(TOKEN_ARG_LOOSE, *span),
        };
        let mut spec = untouched();
        let mut seen = [false; TOKEN_EDIT_KEYS.len()];
        let mut pos_at = None;
        for item in items {
            match item {
                EditItem::NoOrth(span) => self.set_no_orth(&mut spec, *span)?,
                EditItem::Inherit(span) => self.set_inherit(&mut spec, *span, fresh_inherit)?,
                EditItem::Fresh { span, value } => {
                    self.set_fresh(&mut spec, *span, *value, fresh_inherit)?;
                }
                EditItem::Field { key, span, value } => {
                    self.note_field_key(*key, value);
                    if self.text_of(value.span) == "=" {
                        return self.fault(VALUE_IS_EQUALS, *span);
                    }
                    if claimed_before(&mut seen, *key) {
                        return self.fault(KEY_REPEATED, *span);
                    }
                    self.set_field(&mut spec, *key, value)?;
                    if *key == b'p' {
                        pos_at = Some(value.span);
                    }
                }
            }
        }
        if spec.inherit && (spec.fresh.is_some() || spec.no_orth) {
            return self.fault(INHERIT_WITH_FRESH, body.span);
        }
        if let Some(at) = pos_at {
            self.listed_pos(&spec, at)?;
        }
        Ok(spec)
    }

    fn set_no_orth(&self, spec: &mut EditSpec<'x>, span: TextSpan) -> Resolved<()> {
        self.tally().form("key_no_orth");
        if spec.no_orth {
            return self.fault(NO_ORTH_REPEATED, span);
        }
        spec.no_orth = true;
        Ok(())
    }

    fn set_inherit(
        &self,
        spec: &mut EditSpec<'x>,
        span: TextSpan,
        fresh_inherit: FreshInherit,
    ) -> Resolved<()> {
        self.tally().form("key_inherit");
        if fresh_inherit == FreshInherit::Refused {
            return self.fault(INHERIT_STAGE, span);
        }
        if spec.inherit {
            return self.fault(INHERIT_REPEATED, span);
        }
        spec.inherit = true;
        Ok(())
    }

    fn set_fresh(
        &self,
        spec: &mut EditSpec<'x>,
        span: TextSpan,
        value: Option<TextSpan>,
        fresh_inherit: FreshInherit,
    ) -> Resolved<()> {
        self.tally().form(if value.is_some() { "key_fresh_value" } else { "key_fresh" });
        if value.is_some_and(|value| value.len() == 0) {
            self.tally().form("empty_fresh_value");
        }
        if fresh_inherit == FreshInherit::Refused {
            return self.fault(FRESH_STAGE, span);
        }
        if spec.fresh.is_some() {
            return self.fault(FRESH_REPEATED, span);
        }
        spec.fresh = Some(match value {
            Some(value) => {
                self.note_value(value, &[])?;
                self.whole_literal(value)
            }
            None => "",
        });
        Ok(())
    }

    fn note_field_key(&self, key: u8, value: &ValueExpr) {
        let (key_form, empty_form) = edit_key_forms(key);
        self.tally().form(key_form);
        if value.span.len() == 0 {
            self.tally().form(empty_form);
        }
    }

    fn set_field(&self, spec: &mut EditSpec<'x>, key: u8, value: &ValueExpr) -> Resolved<()> {
        match key {
            b's' => spec.surface = self.surface_value(value)?,
            b'p' => spec.pos = self.new_field(value, Col::Pos)?,
            b'l' => spec.lemma = self.text_value(value)?,
            b't' => {
                spec.conj_type = self.new_field(value, Col::ConjType)?;
                self.listed_field(CONJUGATION_TYPE_KIND, &spec.conj_type, value.span)?;
            }
            b'f' => {
                spec.form = self.new_field(value, Col::Form)?;
                self.listed_form(&spec.form, value.span)?;
            }
            b'r' => spec.reading = Some(self.reading_literal(value)?),
            _ => spec.kana = self.text_value(value)?,
        }
        Ok(())
    }

    fn blank(&self, args: &[BlankArg]) -> Resolved<ActSpec<'x>> {
        if !self.syntax.head.open {
            self.tally().form("head_blank");
            return Ok(ActSpec::Blank { moved: false, from: None });
        }
        let [arg] = args else { return self.fault(BLANK_ARGS_ONE, self.whole()) };
        let (place, moved) = match arg.shape {
            BlankShape::Moved => {
                self.tally().form("head_blank_moved");
                return Ok(ActSpec::Blank { moved: true, from: None });
            }
            BlankShape::Named { place, moved } => (place, moved),
            BlankShape::Malformed => return self.fault(BLANK_ARG_SHAPE, arg.span),
        };
        self.tally().form(if moved { "head_blank_name_moved" } else { "head_blank_name" });
        let name = self.text_of(place);
        let relative = slot_ref(self.scope(), name).or_else(|message| self.fault(message, arg.span))?;
        Ok(ActSpec::Blank { moved, from: Some(relative) })
    }

    pub(crate) fn action(&self) -> Resolved<ActSpec<'x>> {
        let head = &self.syntax.head;
        let whole = self.whole();
        if matches!(self.syntax.action, Ok(ActExpr::Keep)) {
            self.tally().form("head_keep");
            if !self.profile.keep {
                return self.fault(KEEP_STAGE, whole);
            }
            return Ok(ActSpec::Keep);
        }
        let blank_or_copy = head.blank_prefix || (head.word == HeadWord::Copy && head.open);
        if !self.profile.blank_copy && blank_or_copy {
            return self.fault(BLANK_COPY_STAGE, whole);
        }
        let expr = match &self.syntax.action {
            Ok(expr) => expr,
            Err(message) => {
                self.tally().form(if *message == UNCLOSED_TOKEN { "head_token" } else { "head_unknown" });
                return self.fault(*message, whole);
            }
        };
        match expr {
            ActExpr::Blank(args) => self.blank(args),
            ActExpr::Copy { source, edit } => {
                self.tally().form("head_copy");
                let relative = self.slot_of(*source)?;
                let edit = edit.as_ref().map(|body| self.edit(body, FreshInherit::Refused)).transpose()?;
                Ok(ActSpec::Copy { relative, edit: edit.map(Box::new) })
            }
            ActExpr::Lemma { args } => {
                self.tally().form("head_lemma");
                let [lemma] = &args[..] else { return self.fault(LEMMA_ARGS_ONE, whole) };
                let lemma = self.text_value(lemma)?;
                Ok(ActSpec::Edit(Box::new(EditSpec { lemma, ..untouched() })))
            }
            ActExpr::Retag { args } => {
                self.tally().form("head_retag");
                let [pos, lemma] = &args[..] else { return self.fault(RETAG_ARGS_TWO, whole) };
                let at = pos.span;
                let (pos, lemma) = (self.retag_pos(pos)?, self.text_value(lemma)?);
                let spec = EditSpec { pos, lemma, ..untouched() };
                self.listed_pos(&spec, at)?;
                Ok(ActSpec::Edit(Box::new(spec)))
            }
            ActExpr::Token(body) => {
                self.tally().form("head_token");
                let spec = self.edit(body, self.profile.fresh_inherit)?;
                if spec.inherit {
                    return self.fault(INHERIT_SPLIT_ONLY, body.span);
                }
                Ok(ActSpec::Edit(Box::new(spec)))
            }
            ActExpr::Keep | ActExpr::Merge { .. } | ActExpr::Split { .. } | ActExpr::Order { .. } => {
                self.tally().form("head_unknown");
                self.fault(UNKNOWN_ACTION, whole)
            }
        }
    }

    pub(crate) fn rebuild(&self, last: usize) -> Resolved<Option<ActSpec<'x>>> {
        match &self.syntax.action {
            Ok(ActExpr::Merge { base, edit: body }) => {
                let base = base.map(|word| self.slot_of(word)).transpose()?;
                self.tally().form(if base.is_some() { "head_merge_base" } else { "head_merge" });
                let spec = self.edit(body, FreshInherit::Allowed)?;
                if spec.inherit {
                    return self.fault(INHERIT_SPLIT_ONLY, body.span);
                }
                Ok(Some(ActSpec::Merge { last, base, edit: Box::new(spec) }))
            }
            Ok(ActExpr::Split { pieces }) => self.split(pieces, last).map(Some),
            _ => Ok(None),
        }
    }

    fn split(&self, pieces: &[SplitPiece], last: usize) -> Resolved<ActSpec<'x>> {
        self.tally().form("head_split");
        let mut edits: Vec<EditSpec<'x>> = Vec::with_capacity(pieces.len());
        for piece in pieces {
            match piece {
                SplitPiece::NotToken(span) => return self.fault(SPLIT_PIECE_SHAPE, *span),
                SplitPiece::Token(body) => edits.push(self.edit(body, FreshInherit::Allowed)?),
            }
        }
        if edits.len() < 2 {
            return self.fault(SPLIT_PIECES_FEW, self.whole());
        }
        for edit in &edits[..edits.len() - 1] {
            let cut_ok = match edit.surface {
                Text::Lit(cut) => !cut.is_empty(),
                Text::Tpl(parts) => {
                    parts.iter().all(|part| matches!(part, Piece::Lit(_) | Piece::Ref(..)))
                }
                Text::Keep => false,
            };
            if !cut_ok {
                return self.fault(SPLIT_SURFACE, self.whole());
            }
        }
        Ok(ActSpec::Split { last, pieces: edits })
    }
}
