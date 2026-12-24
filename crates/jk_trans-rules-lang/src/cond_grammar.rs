use crate::census;
use crate::cond_ast::{
    AlwaysCheck, CellArm, CellExpr, CellItem, CellLayer, CharRange, ClassCheck,
    ClassItem, ClassItemKind, CondExpr, ContainsCheck, ContainsValue, ContainsValueKind, CountRange,
    Diag, EdgeCheck, EdgeWord, FLAG_VALUE, FaultKind, FieldCheck, FieldValue, FieldValueKind, Flag,
    FlagCheck, GroupCheck, ItemKind, MacroCheck, SameCheck, SlotOperand, TestAlt, TokenCheck, Unread,
};
use crate::cond_parse::{
    CLASS_COUNT_INTEGER_MESSAGE, COUNT_SHAPE_MESSAGE, EMPTY_ALTERNATIVE_MESSAGE, EMPTY_GROUP_MESSAGE,
    FLAG_EQUALS_MESSAGE, LITERAL_END_MARK, NO_EQUALS_MESSAGE, SAME_SIDE_MESSAGE, SAME_WORD_MESSAGE,
    SPAN_AFTER_MESSAGE, STAR_ALWAYS_MESSAGE, UNCLOSED_GROUP_MESSAGE,
};
use crate::cond_profile::Profile;
use crate::cst::SourceSpan;
use crate::format::{
    CELL_SEPARATOR_MESSAGE, CLASS_LITERAL_SPACE_MESSAGE,
    LONE_NONE_MESSAGE, QUOTED_PATTERN_MESSAGE, QUOTED_SPACE_MESSAGE, RESERVED_MARK_MESSAGE, SAME_EQUALS_MESSAGE,
    note_quoted_forms,
};
use crate::grammar_base::{
    Parsed, RangeRule, SLICE_RULE, char_range, culprit_of, describe_at, expect_char, fail_with, ident,
    is_name_char, rest, source_span,
};
use crate::unified::chain_cond_parse::{Input, nested, start_input_with};
use jk_trans_rules_ir::value_text::{
    LEADING_EQUALS_MESSAGE, QUOTE, QuoteFault, ValueError, ValueFault, Written, UNCLOSED_QUOTE_MESSAGE, outside_quotes, quoted, unclosed_quote, written_value,
};
use std::borrow::Cow;
use std::ops::Range;
use winnow::combinator::{alt, cut_err, eof, fail, not, opt, peek, preceded, repeat, separated, terminated};
use winnow::error::{ContextError, ErrMode, StrContext};
use winnow::prelude::*;
use winnow::stream::{Location, Stream};
use winnow::token::{one_of, take_while};

const LIST_MARK: char = '@';
const PREFIX_MARK: char = '^';
const SUFFIX_MARK: char = '$';
const MEMBER_SEPARATOR: char = '|';
const LEN_SUFFIX: &str = ".len";
const SLOT_EQUALS: &str = "==";
const GROUP_OPEN: char = '(';
const GROUP_CLOSE: char = ')';
const CELL_SEPARATOR_WORD: &str = ";";
const MACRO_MARK: char = '%';
const NONE_WORD: &str = "none";
const GLUED_BAR: &str = "|)";
const STAR_WORD: char = '*';

enum KeyTail {
    Field(Vec<FieldValue>),
    Contains(Vec<ContainsValue>),
    Class {
        slice: Option<CharRange>,
        classes: Vec<ClassItem>,
        count: Option<CountRange>,
    },
}

fn word_len_here(i: &Input<'_>) -> usize {
    let text = rest(i);
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    let closing = text[..end].chars().rev().take_while(|c| *c == ')').count();
    end - closing.min(i.state.depth)
}

fn atom_span(i: &Input<'_>) -> Range<usize> {
    let at = i.current_token_start();
    at..at + word_len_here(i)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stop {
    Word,
    Member,
}

struct Run {
    end: usize,
    unclosed: Option<usize>,
}

fn stops_run(c: char, stop: Stop, groups_in_run: usize) -> bool {
    c.is_whitespace()
        || (stop == Stop::Member
            && (c == MEMBER_SEPARATOR || (c == GROUP_CLOSE && groups_in_run == 0)))
}

fn scan_run(text: &str, stop: Stop) -> Run {
    let mut groups_in_run = 0usize;
    let mut end = text.len();
    for (at, c) in outside_quotes(text) {
        if stops_run(c, stop, groups_in_run) {
            end = at;
            break;
        }
        match c {
            GROUP_OPEN => groups_in_run += 1,
            GROUP_CLOSE => groups_in_run = groups_in_run.saturating_sub(1),
            _ => {}
        }
    }
    Run { end, unclosed: unclosed_quote(&text[..end]) }
}

struct Member<'a> {
    text: &'a str,
    value: Cow<'a, str>,
    span: SourceSpan,
    quoted: bool,
}

type ReadMember = for<'a> fn(&'a str) -> Result<(Cow<'a, str>, bool), ValueError>;

fn member<'a>(i: &mut Input<'a>, read: ReadMember) -> Parsed<Member<'a>> {
    let start = i.current_token_start();
    let run = scan_run(rest(i), Stop::Member);
    if let Some(quote_at) = run.unclosed {
        i.next_slice(quote_at);
        return cut_err(fail.context(StrContext::Label(UNCLOSED_QUOTE_MESSAGE))).parse_next(i);
    }
    let text = i.next_slice(run.end);
    let (value, quoted) = match read(text) {
        Ok(read) => read,
        Err(error) => {
            let span = start + error.range.start..start + error.range.end;
            return fail_with(i, error.fault.headline(), span);
        }
    };
    if quoted && (text.contains(char::is_whitespace) || value.contains(char::is_whitespace)) {
        return fail_with(i, QUOTED_SPACE_MESSAGE, start..start + text.len());
    }
    if escapes_reserved_mark(text, &value) {
        return fail_with(i, RESERVED_MARK_MESSAGE, start..start + text.len());
    }
    Ok(Member { text, value, span: source_span(start..start + text.len()), quoted })
}

fn read_unmarked(text: &str) -> Result<(Cow<'_, str>, bool), ValueError> {
    match written_value(text) {
        Ok(Written { quoted, text: read }) => Ok((read, quoted)),
        Err(error) if matches!(error.fault, ValueFault::Empty | ValueFault::LeadingEquals) => Ok((Cow::Borrowed(text), false)),
        Err(error) => Err(error),
    }
}

fn read_marked(text: &str) -> Result<(Cow<'_, str>, bool), ValueError> {
    let unmarked = text.strip_prefix(PREFIX_MARK).unwrap_or(text);
    let core = unmarked.strip_suffix(SUFFIX_MARK).unwrap_or(unmarked);
    let at = text.len() - unmarked.len();
    match written_value(core) {
        Ok(Written { quoted: true, text: read }) => {
            let (front, back) = (&text[..at], &unmarked[core.len()..]);
            Ok((Cow::Owned([front, &read, back].concat()), true))
        }
        Ok(_) => Ok((Cow::Borrowed(text), false)),
        Err(error) if matches!(error.fault, ValueFault::Empty | ValueFault::LeadingEquals) => {
            Ok((Cow::Borrowed(text), false))
        }
        Err(error) => Err(ValueError { range: at + error.range.start..at + error.range.end, ..error }),
    }
}

fn escapes_reserved_mark(raw: &str, value: &str) -> bool {
    value.contains(LITERAL_END_MARK) && !raw.contains(LITERAL_END_MARK)
}

fn marked_members<'a>(i: &mut Input<'a>) -> Parsed<Vec<Member<'a>>> {
    members(i, read_marked)
}

fn unmarked_members<'a>(i: &mut Input<'a>) -> Parsed<Vec<Member<'a>>> {
    members(i, read_unmarked)
}

fn members<'a>(i: &mut Input<'a>, read: ReadMember) -> Parsed<Vec<Member<'a>>> {
    separated(1.., |i: &mut Input<'a>| member(i, read), MEMBER_SEPARATOR).parse_next(i)
}

fn note_value(text: &str) {
    if text.contains(QUOTE) {
        census::form("quoted_value");
    }
    note_quoted_forms(text);
    if outside_quotes(text).any(|(_, c)| c == GROUP_OPEN) {
        census::form("value_paren");
    }
}

fn spells_prefix_and_suffix(text: &str) -> bool {
    text.starts_with(PREFIX_MARK) && text.ends_with(SUFFIX_MARK)
}

fn field_value(member: Member<'_>) -> FieldValue {
    note_value(member.text);
    let kind = if spells_prefix_and_suffix(member.text) {
        FieldValueKind::PrefixAndSuffix
    } else if member.quoted {
        quoted_value_kind(member.text, &member.value)
    } else {
        field_value_kind(member.text)
    };
    FieldValue { span: member.span, kind }
}

fn quoted_value_kind(raw: &str, value: &str) -> FieldValueKind {
    if let Some(after) = value.strip_prefix(PREFIX_MARK).filter(|_| raw.starts_with(PREFIX_MARK)) {
        return FieldValueKind::Prefix(after.to_string());
    }
    match value.strip_suffix(SUFFIX_MARK).filter(|_| raw.ends_with(SUFFIX_MARK)) {
        Some(before) => FieldValueKind::Suffix(before.to_string()),
        None => FieldValueKind::Quoted(value.to_string()),
    }
}

fn field_value_kind(text: &str) -> FieldValueKind {
    if let Some(list) = text.strip_prefix(LIST_MARK) {
        return match list.strip_suffix(SUFFIX_MARK) {
            Some(name) => FieldValueKind::List {
                name: name.to_string(),
                suffix: true,
            },
            None => FieldValueKind::List {
                name: list.to_string(),
                suffix: false,
            },
        };
    }
    if let Some(rest) = text.strip_prefix(PREFIX_MARK) {
        return FieldValueKind::Prefix(rest.to_string());
    }
    match text.strip_suffix(SUFFIX_MARK) {
        Some(rest) => FieldValueKind::Suffix(rest.to_string()),
        None => FieldValueKind::Exact(text.to_string()),
    }
}

fn contains_value(member: Member<'_>) -> ContainsValue {
    note_value(member.text);
    let kind = if member.quoted {
        ContainsValueKind::Quoted(member.value.into_owned())
    } else {
        contains_value_kind(member.text)
    };
    ContainsValue { span: member.span, kind }
}

fn contains_value_kind(text: &str) -> ContainsValueKind {
    match text.strip_prefix(LIST_MARK) {
        Some(name) => ContainsValueKind::List(name.to_string()),
        None => ContainsValueKind::Text(text.to_string()),
    }
}

const COUNT_RULE: RangeRule =
    RangeRule { shape: COUNT_SHAPE_MESSAGE, integer: CLASS_COUNT_INTEGER_MESSAGE, minus: false };

fn slice_range(i: &mut Input<'_>) -> Parsed<CharRange> {
    char_range::<i32, _>(SLICE_RULE, word_len_here)
        .map(|(from, to)| CharRange { from, to })
        .parse_next(i)
}

fn count_range(i: &mut Input<'_>) -> Parsed<CountRange> {
    char_range::<usize, _>(COUNT_RULE, word_len_here)
        .map(|(from, to)| CountRange { from, to })
        .parse_next(i)
}

fn class_item(i: &mut Input<'_>) -> Parsed<ClassItem> {
    alt((
        class_literal,
        take_while(1.., is_name_char).map(|name: &str| ClassItemKind::Name(name.to_string())),
    ))
    .with_span()
    .map(|(kind, span)| ClassItem { span: source_span(span), kind })
    .parse_next(i)
}

fn class_literal(i: &mut Input<'_>) -> Parsed<ClassItemKind> {
    peek(QUOTE).parse_next(i)?;
    let start = i.current_token_start();
    let input = rest(i);
    let read = match quoted(input) {
        Ok(read) => read,
        Err(error) if error.fault == QuoteFault::Unclosed => {
            i.next_slice(input.len());
            return cut_err(fail.context(expect_char(QUOTE))).parse_next(i);
        }
        Err(error) => {
            let span = start + error.range.start..start + error.range.end;
            return fail_with(i, error.fault.headline(), span);
        }
    };
    i.next_slice(read.len);
    census::form("class_literal");
    if read.text.contains(char::is_whitespace) {
        census::form("class_literal_space");
        return fail_with(i, CLASS_LITERAL_SPACE_MESSAGE, start..start + read.len);
    }
    if escapes_reserved_mark(&input[..read.len], &read.text) {
        return fail_with(i, RESERVED_MARK_MESSAGE, start..start + read.len);
    }
    Ok(ClassItemKind::Literal(read.text.into_owned()))
}

fn class_tail(i: &mut Input<'_>) -> Parsed<(Vec<ClassItem>, Option<CountRange>)> {
    (separated(1.., class_item, MEMBER_SEPARATOR), opt(count_range)).parse_next(i)
}

fn sliced_class(i: &mut Input<'_>) -> Parsed<KeyTail> {
    let (slice, span) = slice_range.with_span().parse_next(i)?;
    if opt(':').parse_next(i)?.is_none() {
        return fail_with(i, SPAN_AFTER_MESSAGE, span);
    }
    let (classes, count) = cut_err(class_tail).parse_next(i)?;
    Ok(KeyTail::Class { slice: Some(slice), classes, count })
}

fn key_tail(i: &mut Input<'_>) -> Parsed<KeyTail> {
    alt((
        preceded('=', cut_err(marked_members))
            .map(|values| KeyTail::Field(values.into_iter().map(field_value).collect())),
        preceded('~', cut_err(unmarked_members))
            .map(|values| KeyTail::Contains(values.into_iter().map(contains_value).collect())),
        preceded(':', cut_err(class_tail)).map(|(classes, count)| KeyTail::Class {
            slice: None,
            classes,
            count,
        }),
        preceded(peek('['), cut_err(sliced_class)),
    ))
    .parse_next(i)
}

fn spells_flag(key: &str, tail: &KeyTail) -> bool {
    let KeyTail::Field(values) = tail else { return false };
    let is_flag_key = Flag::ALL.iter().any(|(_, name)| *name == key);
    is_flag_key && matches!(values.as_slice(), [FieldValue { kind: FieldValueKind::Exact(text), .. }] if text == FLAG_VALUE)
}

fn bare_equals(tail: &KeyTail, text: &str, at: usize) -> Option<(&'static str, Range<usize>)> {
    let spans: Vec<SourceSpan> = match tail {
        KeyTail::Field(values) => values.iter().map(|value| value.span).collect(),
        KeyTail::Contains(values) => values.iter().map(|value| value.span).collect(),
        KeyTail::Class { .. } => Vec::new(),
    };
    spans.into_iter().find_map(|span| {
        let range = span.start as usize..span.end as usize;
        let raw = text.get(range.start - at..range.end - at)?;
        let rest = raw.strip_prefix(PREFIX_MARK).unwrap_or(raw).strip_prefix('=')?;
        let message = if rest.starts_with('$') { SAME_EQUALS_MESSAGE } else { LEADING_EQUALS_MESSAGE };
        Some((message, range))
    })
}

fn key_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    let at = i.current_token_start();
    let text = rest(i);
    let ((negated, key, tail), range) = (opt('!'), ident, key_tail).with_span().parse_next(i)?;
    if let Some((message, value)) = bare_equals(&tail, text, at) {
        return fail_with(i, message, value);
    }
    if spells_flag(key, &tail) {
        census::form("flag_equals_y");
        return fail_with(i, FLAG_EQUALS_MESSAGE, range);
    }
    let span = source_span(range);
    let negated = negated.is_some();
    let key = key.to_string();
    Ok(match tail {
        KeyTail::Field(values) => TokenCheck::Field(FieldCheck { span, negated, key, values }),
        KeyTail::Contains(values) => TokenCheck::Contains(ContainsCheck { span, negated, key, values }),
        KeyTail::Class { slice, classes, count } => {
            TokenCheck::Class(ClassCheck { span, negated, key, slice, classes, count })
        }
    })
}

fn slot_operand(i: &mut Input<'_>) -> Parsed<SlotOperand> {
    (
        ident,
        opt(slice_range),
        repeat(0.., preceded(MEMBER_SEPARATOR, ident)),
        opt(LEN_SUFFIX),
    )
        .map(
            |(key, slice, filters, len): (&str, _, Vec<&str>, Option<&str>)| SlotOperand {
                key: key.to_string(),
                slice,
                filters: filters.into_iter().map(str::to_string).collect(),
                len: len.is_some(),
            },
        )
        .parse_next(i)
}

fn same_operands(atom: Range<usize>) -> impl FnMut(&mut Input<'_>) -> Parsed<(SlotOperand, SlotOperand)> {
    move |i| {
        let left = cut_err(slot_operand).parse_next(i)?;
        if opt(SLOT_EQUALS).parse_next(i)?.is_none() {
            return fail_with(i, SAME_WORD_MESSAGE, atom.clone());
        }
        if opt('$').parse_next(i)?.is_none() {
            return fail_with(i, SAME_SIDE_MESSAGE, atom.clone());
        }
        let right = cut_err(slot_operand).parse_next(i)?;
        Ok((left, right))
    }
}

fn same_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    let atom = atom_span(i);
    (opt('!'), '$', same_operands(atom))
        .with_span()
        .map(|((negated, _, (left, right)), span)| {
            TokenCheck::Same(SameCheck {
                span: source_span(span),
                negated: negated.is_some(),
                left,
                right,
            })
        })
        .parse_next(i)
}

fn edge_word(i: &mut Input<'_>) -> Parsed<EdgeWord> {
    alt((
        "BOS".value(EdgeWord::Bos),
        "EOS".value(EdgeWord::Eos),
        "VACANT".value(EdgeWord::Vacant),
    ))
    .parse_next(i)
}

fn edge_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    (opt('!'), edge_word, not(one_of(is_name_char)))
        .with_span()
        .map(|((negated, word, _), span)| {
            TokenCheck::Edge(EdgeCheck {
                span: source_span(span),
                negated: negated.is_some(),
                word,
            })
        })
        .parse_next(i)
}

fn macro_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    (opt('!'), preceded('%', cut_err(ident)))
        .with_span()
        .map(|((negated, name), span)| {
            TokenCheck::Macro(MacroCheck {
                span: source_span(span),
                negated: negated.is_some(),
                name: name.to_string(),
            })
        })
        .parse_next(i)
}

fn underscore_word(i: &mut Input<'_>) -> Parsed<()> {
    if !i.state.profile.underscore {
        return fail.parse_next(i);
    }
    terminated('_', not(one_of(is_name_char)))
        .map(|_| census::form("underscore"))
        .parse_next(i)
}

fn star_word(i: &mut Input<'_>) -> Parsed<()> {
    let span = STAR_WORD.span().parse_next(i)?;
    census::form("star_word");
    fail_with(i, STAR_ALWAYS_MESSAGE, span)
}

fn always_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    alt((star_word, underscore_word))
        .with_span()
        .map(|((), span)| TokenCheck::Always(AlwaysCheck { span: source_span(span) }))
        .parse_next(i)
}

fn flag_word(i: &mut Input<'_>) -> Parsed<Flag> {
    alt(("adj".value(Flag::Adj), "ek".value(Flag::Ek), "el".value(Flag::El))).parse_next(i)
}

fn flag_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    if !i.state.profile.bare_flags {
        return fail.parse_next(i);
    }
    (
        opt('!'),
        flag_word,
        not(one_of(is_name_char)),
        peek(word_end),
    )
        .with_span()
        .map(|((negated, flag, _, _), span)| {
            census::form("bare_flag");
            TokenCheck::Flag(FlagCheck { span: source_span(span), negated: negated.is_some(), flag })
        })
        .parse_next(i)
}

fn group_body(start: usize) -> impl FnMut(&mut Input<'_>) -> Parsed<Vec<TestAlt>> {
    move |i| {
        if opt(peek(')')).parse_next(i)?.is_some() {
            let close = i.current_token_start() + 1;
            return fail_with(i, EMPTY_GROUP_MESSAGE, start..close);
        }
        alts(i)
    }
}

fn group_opener(i: &Input<'_>) -> Range<usize> {
    let start = i.current_token_start();
    let negation = usize::from(rest(i).starts_with('!'));
    start..start + negation + '('.len_utf8()
}

fn is_gap_char(c: char) -> bool {
    c.is_whitespace()
}

fn multispace0<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    take_while(0.., is_gap_char).parse_next(i)
}

fn multispace1<'a>(i: &mut Input<'a>) -> Parsed<&'a str> {
    take_while(1.., is_gap_char).parse_next(i)
}

fn word_end(i: &mut Input<'_>) -> Parsed<()> {
    alt((multispace1.void(), eof.void(), ')'.void())).parse_next(i)
}

fn note_gap(i: &mut Input<'_>, at: usize) {
    if i.state.first_gap.is_none() {
        i.state.first_gap = Some(at);
    }
}

fn gap1(i: &mut Input<'_>) -> Parsed<()> {
    let at = i.current_token_start();
    multispace1.parse_next(i)?;
    note_gap(i, at);
    Ok(())
}

fn gap0(i: &mut Input<'_>) -> Parsed<bool> {
    let at = i.current_token_start();
    let before = rest(i).len();
    multispace0.parse_next(i)?;
    let crossed = rest(i).len() < before;
    if crossed {
        note_gap(i, at);
    }
    Ok(crossed)
}

fn group_close(opener: Range<usize>) -> impl FnMut(&mut Input<'_>) -> Parsed<bool> {
    move |i| {
        let close_gap = gap0(i)?;
        if opt(eof.void()).parse_next(i)?.is_some() {
            return fail_with(i, UNCLOSED_GROUP_MESSAGE, opener.clone());
        }
        let closed: Parsed<()> = cut_err(')'.context(expect_char(')'))).void().parse_next(i);
        closed.map(|()| close_gap)
    }
}

fn group_check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    let start = i.current_token_start();
    let opener = group_opener(i);
    let open_gap = rest(i)
        .get(opener.end - opener.start..)
        .is_some_and(|after| after.starts_with(is_gap_char));
    (
        opt('!'),
        nested(
            ('(', gap0).void(),
            (cut_err(group_body(start)), group_close(opener)),
        ),
    )
        .with_span()
        .map(|((negated, (alts, close_gap)), span)| {
            TokenCheck::Group(GroupCheck {
                span: source_span(span),
                negated: negated.is_some(),
                alts,
                open_gap,
                close_gap,
            })
        })
        .parse_next(i)
}

fn check_form(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    alt((
        macro_check,
        group_check,
        always_check,
        same_check,
        edge_check,
        flag_check,
        key_check,
    ))
    .parse_next(i)
}

const KEY_TAIL_MARKS: [char; 4] = ['=', '~', ':', '['];

fn lacks_key_tail(text: &str) -> bool {
    let body = text.strip_prefix('!').unwrap_or(text);
    let name = body.find(|c: char| !is_name_char(c)).unwrap_or(body.len());
    name > 0 && !body[name..].starts_with(KEY_TAIL_MARKS)
}

fn quoted_reference(word: &str) -> bool {
    let body = word.strip_prefix('!').unwrap_or(word);
    body.strip_prefix(QUOTE).is_some_and(|quoted| quoted.starts_with(MACRO_MARK))
}

fn check(i: &mut Input<'_>) -> Parsed<TokenCheck> {
    let atom = atom_span(i);
    let word = &rest(i)[..atom.len()];
    let lacks_tail = lacks_key_tail(rest(i));
    let lone_none = i.state.layer == CellLayer::On && word == NONE_WORD;
    match check_form.parse_next(i) {
        Err(ErrMode::Backtrack(_)) if lone_none => fail_with(i, LONE_NONE_MESSAGE, atom),
        Err(ErrMode::Backtrack(_)) if lacks_tail => fail_with(i, NO_EQUALS_MESSAGE, atom),
        Err(ErrMode::Backtrack(_)) if word == CELL_SEPARATOR_WORD => {
            fail_with(i, CELL_SEPARATOR_MESSAGE, atom)
        }
        Err(ErrMode::Backtrack(_)) if quoted_reference(word) => {
            fail_with(i, QUOTED_PATTERN_MESSAGE, atom)
        }
        other => other,
    }
}

fn test_alt(i: &mut Input<'_>) -> Parsed<TestAlt> {
    (check, repeat(0.., preceded(gap1, check)))
        .with_span()
        .map(|((first, more), span): ((TokenCheck, Vec<TokenCheck>), _)| {
            let tests = std::iter::once(first).chain(more).collect();
            TestAlt { span: source_span(span), tests }
        })
        .parse_next(i)
}

fn bar_word(i: &mut Input<'_>) -> Parsed<Range<usize>> {
    terminated(MEMBER_SEPARATOR, peek(word_end)).span().parse_next(i)
}

fn empty_alternative_span(previous_bar: Option<Range<usize>>, bar: Range<usize>) -> Range<usize> {
    let from = previous_bar.map_or(bar.start, |previous| previous.start);
    from..bar.end
}

fn alternative(i: &mut Input<'_>, previous: Option<Range<usize>>) -> Parsed<TestAlt> {
    if let Some(next) = opt(peek(bar_word)).parse_next(i)? {
        return fail_with(i, EMPTY_ALTERNATIVE_MESSAGE, empty_alternative_span(previous, next));
    }
    if let Some(bar) = previous
        && opt(peek(alt((eof.void(), ')'.void())))).parse_next(i)?.is_some()
    {
        return fail_with(i, EMPTY_ALTERNATIVE_MESSAGE, bar);
    }
    test_alt(i)
}

pub(crate) fn alts(i: &mut Input<'_>) -> Parsed<Vec<TestAlt>> {
    let _reading = census::reading("chain", "");
    let mut found = vec![alternative(i, None)?];
    while let Some(bar) = opt(preceded(gap1, bar_word)).parse_next(i)? {
        gap0.parse_next(i)?;
        found.push(alternative(i, Some(bar))?);
    }
    Ok(found)
}

fn reserved_mark(text: &str) -> Option<Diag> {
    let at = text.find(LITERAL_END_MARK)?;
    census::form("u_e000");
    Some(Diag {
        span: source_span(at..at + LITERAL_END_MARK.len_utf8()),
        message: RESERVED_MARK_MESSAGE.to_string(),
    })
}

struct Fault {
    diag: Diag,
    reason: FaultKind,
}

impl Fault {
    fn grammar(diag: Diag) -> Self {
        Fault { diag, reason: FaultKind::Grammar }
    }
}

struct Reading<'a> {
    text: &'a str,
    i: Input<'a>,
    fault: Option<Diag>,
}

impl<'a> Reading<'a> {
    fn new(text: &'a str, profile: Profile, layer: CellLayer) -> Self {
        let mut i = start_input_with(text, profile);
        i.state.layer = layer;
        Reading { text, i, fault: None }
    }

    fn at(&self) -> usize {
        self.i.current_token_start()
    }

    fn ahead(&self) -> &'a str {
        rest(&self.i)
    }

    fn advance(&mut self, len: usize) {
        self.i.next_slice(len);
    }

    fn note(&mut self, diag: Diag) {
        if self.fault.is_none() {
            self.fault = Some(diag);
        }
    }

    fn generic_at(&self, at: usize) -> Diag {
        describe_at(&ContextError::new(), at, self.text)
    }

    fn skip_gap(&mut self) {
        let gap = self.ahead().len() - self.ahead().trim_start_matches(is_gap_char).len();
        self.advance(gap);
    }

    fn at_bar(&self) -> bool {
        self.ahead()
            .strip_prefix(MEMBER_SEPARATOR)
            .is_some_and(|after| after.chars().next().is_none_or(char::is_whitespace))
    }

    fn take_bar(&mut self) -> Option<SourceSpan> {
        if !self.at_bar() {
            return None;
        }
        let at = self.at();
        self.advance(MEMBER_SEPARATOR.len_utf8());
        Some(source_span(at..at + MEMBER_SEPARATOR.len_utf8()))
    }

    fn at_none_word(&self) -> bool {
        self.ahead()
            .strip_prefix(NONE_WORD)
            .is_some_and(|after| after.chars().next().is_none_or(char::is_whitespace))
    }

    fn close_item(&mut self) -> Result<(), Fault> {
        let at = self.at();
        match self.ahead().chars().next() {
            Some(c) if !is_gap_char(c) => Err(Fault::grammar(self.generic_at(at))),
            _ => Ok(()),
        }
    }

    fn glued_bar_fault(&self, first_in_arm: bool, previous_bar: Option<SourceSpan>) -> Fault {
        let at = self.at();
        let bar = at..at + MEMBER_SEPARATOR.len_utf8();
        let span = if first_in_arm {
            empty_alternative_span(previous_bar.map(span_range), bar)
        } else {
            bar
        };
        let diag = Diag { span: source_span(span), message: EMPTY_ALTERNATIVE_MESSAGE.to_string() };
        Fault { diag, reason: FaultKind::GluedBar }
    }

    fn check_fault(&self, error: ErrMode<ContextError>, first_in_arm: bool, start: usize) -> Fault {
        match error {
            ErrMode::Cut(error) => {
                let reason = match culprit_of(&error) {
                    Some(culprit) if culprit.message == LONE_NONE_MESSAGE => FaultKind::NoneInGroup,
                    _ => FaultKind::Grammar,
                };
                Fault { diag: describe_at(&error, self.at(), self.text), reason }
            }
            ErrMode::Backtrack(error) if first_in_arm => {
                Fault::grammar(describe_at(&error, self.at(), self.text))
            }
            ErrMode::Backtrack(_) | ErrMode::Incomplete(_) => Fault::grammar(self.generic_at(start)),
        }
    }

    fn attempt_item(
        &mut self,
        first_in_arm: bool,
        previous_bar: Option<SourceSpan>,
    ) -> Result<(ItemKind, Option<String>), Fault> {
        let start = self.at();
        let ahead = self.ahead();
        if ahead.starts_with(GLUED_BAR) {
            return Err(self.glued_bar_fault(first_in_arm, previous_bar));
        }
        if let Some(bar) = previous_bar.filter(|_| first_in_arm && ahead.starts_with(')')) {
            return Err(Fault::grammar(Diag { span: bar, message: EMPTY_ALTERNATIVE_MESSAGE.to_string() }));
        }
        if self.i.state.layer == CellLayer::On && self.at_none_word() {
            self.advance(NONE_WORD.len());
            self.note(Diag { span: source_span(start..start + NONE_WORD.len()), message: NO_EQUALS_MESSAGE.to_string() });
            return self.close_item().map(|()| (ItemKind::None_, None));
        }
        match check.parse_next(&mut self.i) {
            Ok(found) => {
                self.close_item()?;
                let reference = match &found {
                    TokenCheck::Macro(MacroCheck { negated: false, name, .. }) => Some(name.clone()),
                    _ => None,
                };
                Ok((ItemKind::Check(found), reference))
            }
            Err(error) => Err(self.check_fault(error, first_in_arm, start)),
        }
    }

    fn unread(&mut self, start: usize, fault: Fault) -> CellItem {
        let ahead = self.ahead();
        let run = scan_run(ahead, Stop::Word);
        let first = ahead.chars().next().map_or(0, char::len_utf8);
        let len = run.end.max(first);
        self.advance(len);
        let consumed = source_span(start..start + len);
        let open_quote = run
            .unclosed
            .map(|at| source_span(start + at..start + at + QUOTE.len_utf8()));
        let reference = ahead[..len].strip_prefix(MACRO_MARK).map(str::to_string);
        self.note(fault.diag.clone());
        let unread = Unread { consumed, fault: fault.diag, reason: fault.reason, open_quote };
        CellItem { span: consumed, head: consumed, reference, kind: ItemKind::Unread(unread) }
    }

    fn read_item(&mut self, first_in_arm: bool, previous_bar: Option<SourceSpan>) -> CellItem {
        let start = self.at();
        let begin = self.i.checkpoint();
        self.i.state.first_gap = None;
        self.i.state.depth = 0;
        let outcome = self.attempt_item(first_in_arm, previous_bar);
        let first_gap = self.i.state.first_gap.take();
        match outcome {
            Ok((kind, reference)) => {
                let end = self.at();
                let head_end = first_gap.filter(|gap| (start + 1..end).contains(gap)).unwrap_or(end);
                CellItem { span: source_span(start..end), head: source_span(start..head_end), reference, kind }
            }
            Err(fault) => {
                self.i.reset(&begin);
                self.i.state.depth = 0;
                self.unread(start, fault)
            }
        }
    }

    fn note_missing_arm(&mut self, bar: Option<SourceSpan>, next_bar: Option<SourceSpan>) {
        let diag = |span: Range<usize>| Diag {
            span: source_span(span),
            message: EMPTY_ALTERNATIVE_MESSAGE.to_string(),
        };
        match (bar, next_bar) {
            (previous, Some(next)) => {
                self.note(diag(empty_alternative_span(previous.map(span_range), span_range(next))));
            }
            (Some(previous), None) => self.note(diag(span_range(previous))),
            (None, None) => {
                if let Err(ErrMode::Backtrack(error) | ErrMode::Cut(error)) = check.parse_next(&mut self.i) {
                    let found = describe_at(&error, self.at(), self.text);
                    self.note(found);
                }
            }
        }
    }

    fn read_arm(&mut self, bar: Option<SourceSpan>) -> (Vec<CellItem>, Option<SourceSpan>) {
        let mut items: Vec<CellItem> = Vec::new();
        loop {
            if bar.is_some() || !items.is_empty() {
                self.skip_gap();
            }
            if self.ahead().is_empty() || self.at_bar() {
                break;
            }
            let item = self.read_item(items.is_empty(), bar);
            items.push(item);
        }
        let next_bar = self.take_bar();
        if items.is_empty() {
            self.note_missing_arm(bar, next_bar);
        }
        (items, next_bar)
    }

    fn read_arms(&mut self) -> Vec<CellArm> {
        let mut arms = Vec::new();
        let mut bar: Option<SourceSpan> = None;
        loop {
            let (items, next_bar) = self.read_arm(bar);
            arms.push(CellArm { bar, items });
            match next_bar {
                Some(next) => bar = Some(next),
                None => return arms,
            }
        }
    }
}

fn span_range(span: SourceSpan) -> Range<usize> {
    span.start as usize..span.end as usize
}

pub(crate) fn cell_expr(text: &str, profile: Profile, layer: CellLayer) -> CellExpr {
    let mut reading = Reading::new(text, profile, layer);
    let arms = reading.read_arms();
    let strict = reserved_mark(text)
        .or_else(|| reading.fault.take());
    CellExpr {
        span: source_span(0..text.len()),
        arms,
        lead_sigil: text.starts_with(MACRO_MARK),
        strict,
    }
}

pub(crate) fn cell(text: &str, profile: Profile) -> Result<CondExpr, Diag> {
    cell_expr(text, profile, CellLayer::Off).into_test()
}

pub(crate) fn slot_cell(text: &str, profile: Profile) -> CellExpr {
    cell_expr(text, profile, CellLayer::On)
}
