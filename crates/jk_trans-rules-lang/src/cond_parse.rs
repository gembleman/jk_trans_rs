use jk_trans_rules_ir::form_set;
use jk_trans_text::table_schema::{is_noun_facet_name, is_wlsp_code, NOUN_CLASS_TAGS};

use crate::head_inventory::{self, HeadInventory};
use crate::rule_literals::{is_normalized_text, literal_detail, unnormalized_error, unnormalized_set_detail};
use crate::rewrite_syntax::token_cond::{
    is_grammar_only_key, Cond, Filter, Key, Kind, Operand, OperandPair, Pat, PatMode, SrcRange, TextKey, CLASS_ANY, CLASS_ASCII, CLASS_DIGIT, CLASS_FEELING, CLASS_HAN, CLASS_HIRA, CLASS_KANJI,
    CLASS_KATA, CLASS_LONG, CLASS_NOHAN, CLASS_SMALL, CLASS_SPACE,
};

mod typed;

pub(crate) use typed::dnf_of_alts;

pub(crate) const MAX_TERMS: usize = 64;

const MAX_ATOMS: usize = 1 << 12;

const TOO_MANY_TERMS_MESSAGE: &str = "expanding the condition into DNF gives too many terms";

const TOO_MANY_ATOMS_MESSAGE: &str = "expanding the condition gives too many atoms (reused conditions multiplied it)";

pub(crate) const SINGLE_TERM_MESSAGE: &str = "this column cannot use alternatives (| or !( ))";
pub(crate) const EMPTY_ALTERNATIVE_MESSAGE: &str = "an alternative before or after `|` is empty (use `_` for always true)";
pub(crate) const EMPTY_GROUP_MESSAGE: &str = "empty parentheses";
pub(crate) const EMPTY_VALUE_MESSAGE: &str = "condition value is empty (write a value before and after `|`)";
pub(crate) const UNCLOSED_GROUP_MESSAGE: &str = "parenthesis is not closed";
pub(crate) const NO_EQUALS_MESSAGE: &str = "condition has no =";
pub(crate) const SPAN_AFTER_MESSAGE: &str = "`:class` must follow the character span `key[a:b]` (e.g. s[1:]:hira)";
pub(crate) const STAR_ALWAYS_MESSAGE: &str = "`*` is not a condition word";
pub(crate) const FLAG_EQUALS_MESSAGE: &str = "the flags `adj`, `ek` and `el` are not written as `adj=y` (in rewrite conditions write the word `adj`)";
pub(crate) const COUNT_SHAPE_MESSAGE: &str = "a character count range takes the form `[a:b]`";
pub(crate) const SAME_WORD_MESSAGE: &str = "a column comparison takes the form `$s==$l` (the only words starting with $ are column comparisons)";
pub(crate) const SAME_SIDE_MESSAGE: &str = "both sides of a column comparison start with `$s`, `$l`, `$lb` or `$k` (e.g. $s==$l)";

pub(crate) const LITERAL_END_MARK: char = '\u{E000}';

pub(crate) const CLASSES: [(&str, u16); 13] = [
    ("kanji", CLASS_KANJI),
    ("han", CLASS_HAN),
    ("hira", CLASS_HIRA),
    ("kata", CLASS_KATA),
    ("kana", CLASS_HIRA | CLASS_KATA),
    ("long", CLASS_LONG),
    ("small", CLASS_SMALL),
    ("ascii", CLASS_ASCII),
    ("digit", CLASS_DIGIT),
    ("nohan", CLASS_NOHAN),
    ("space", CLASS_SPACE),
    ("feeling", CLASS_FEELING),
    ("any", CLASS_ANY),
];

pub(crate) fn filter_suffix(text: &str) -> Option<(Filter, usize)> {
    let word = text.strip_prefix('|')?;
    let name_len = word.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(word.len());
    let filter = word[..name_len].parse::<Filter>().ok()?;
    Some((filter, name_len + 1))
}

pub trait Names<'a> {
    fn words(&self, name: &str) -> Option<Vec<&'a str>>;
    fn cond(&self, name: &str) -> Option<&Vec<Vec<Cond<'a>>>>;
    fn is_pattern(&self, name: &str) -> bool;
    fn is_class(&self, name: &str) -> bool;
    fn extern_guard(&self, name: &str) -> bool;
}

pub(crate) type Lookup<'l, 'a> = &'l dyn Names<'a>;

const WHOLE_LEMMA_KEY: &str = "lx";

pub(crate) const LEMMA_TAG_SEPARATOR: char = '_';

#[derive(Clone, Copy)]
struct FieldShape {
    lemma_key: bool,
    whole_lemma: bool,
    string_key: bool,
    exact_key: bool,
    never_empty: bool,
}

impl FieldShape {
    fn of(name: &str, key: Key) -> Self {
        FieldShape {
            lemma_key: key == Key::Text(TextKey::Lemma),
            whole_lemma: name == WHOLE_LEMMA_KEY,
            string_key: TextKey::from_name(name).is_some_and(TextKey::is_string_key),
            exact_key: matches!(key, Key::Text(TextKey::Pos | TextKey::Form | TextKey::ConjType)),
            never_empty: matches!(key, Key::Text(TextKey::Lemma | TextKey::LemmaBase)),
        }
    }

    fn bare_mode(self) -> PatMode {
        if self.whole_lemma {
            PatMode::Exact
        } else if self.exact_key {
            PatMode::Prefix
        } else {
            PatMode::Equal
        }
    }
}

struct ValueCheck {
    key: Key,
    accepts: fn(&str, &dyn Names<'_>) -> bool,
    message: &'static str,
}

const GRAMMAR_ONLY_MESSAGE: &str = "the value of a dictionary condition (d, dx) or source surface condition (os) is non-empty literal text (no ^ or $)";

const SEM_CLASS_MODE_MESSAGE: &str = "the value of a semantic class condition (sc, scs, ss) is a class name exactly as in data/rules/classes/ (no ^ or $; e.g. sc=directive_speech_verb)";

const VALUE_CHECKS: [ValueCheck; 7] = [
    ValueCheck {
        key: Key::NounClass,
        accepts: |text, _| NOUN_CLASS_TAGS.contains(&text),
        message: "the value of a noun class condition (nc) is a class name exactly as in data/korean/noun_class.tsv (no ^ or $; e.g. nc=weather)",
    },
    ValueCheck {
        key: Key::NounFacet,
        accepts: |text, _| is_noun_facet_name(text),
        message: "the value of a noun semantic facet condition (nf) is a facet name exactly as in data/korean/noun_facet_ranges.tsv (no ^ or $; e.g. nf=shop)",
    },
    ValueCheck {
        key: Key::JoinedNounFacet,
        accepts: |text, _| is_noun_facet_name(text),
        message: "the value of a joined headword semantic facet condition (nj) is a facet name exactly as in data/korean/noun_facet_ranges.tsv (no ^ or $; e.g. nj=shop; whether a joined headword row exists is nj=listed)",
    },
    ValueCheck {
        key: Key::WlspCode,
        accepts: |text, _| is_wlsp_code(text),
        message: "the value of a WLSP code condition (wc) is a code in data/korean/wlsp_category.tsv or a 段落 code appearing in wlsp_noun.tsv, exactly (no ^ or $; e.g. wc=1.4030, wc=1.3730.03)",
    },
    ValueCheck {
        key: Key::Mark,
        accepts: |text, _| is_retag_mark_name(text),
        message: "the value of a mark condition (mk) is a retag mark name or collocation, elongated, big_vowel, tokoro_yangbo, hou_person or hou_side, exactly (no ^ or $; e.g. mk=elongated)",
    },
    ValueCheck {
        key: Key::FormKind,
        accepts: |text, _| form_set::is_form_kind_name(text),
        message: "the value of an inflected form nature condition (fk) is plain, fused or classical, exactly (no ^ or $; e.g. f=終止形 !fk=fused)",
    },
    ValueCheck {
        key: Key::Extern,
        accepts: |text, lookup| lookup.extern_guard(text),
        message: "the value of an external check condition (ex) is a name declared by `extern guard` in the stage root file, exactly (no ^ or $; e.g. ex=renyou_noun_verb_listed)",
    },
];

fn unknown_list_message(name: &str) -> String {
    format!("unknown list `{name}`")
}

fn unknown_key_message(name: &str) -> String {
    format!("unknown condition key `{name}`")
}

fn class_key(name: &str) -> Result<TextKey, String> {
    TextKey::from_name(name)
        .filter(|key| key.is_string_key() || *key == TextKey::Form)
        .ok_or_else(|| "a character class (:) is used only on the s l lb k f keys".to_string())
}

fn contains_key(name: &str) -> Result<TextKey, String> {
    TextKey::from_name(name).ok_or_else(|| "containment (~) is used only on the s l lb k p t f keys".to_string())
}

const CONTAINS_TEXT_MESSAGE: &str = "a containment (~) value is non-empty text (no ^ prefix notation)";

fn contains_text(value: &str) -> Result<&str, String> {
    if value.starts_with('^') {
        return Err(CONTAINS_TEXT_MESSAGE.to_string());
    }
    contains_literal(value)
}

fn contains_literal(value: &str) -> Result<&str, String> {
    if value.is_empty() {
        return Err(CONTAINS_TEXT_MESSAGE.to_string());
    }
    Ok(value)
}

fn field_key(name: &str, is_only_value: impl Fn(&str) -> bool) -> Option<Key> {
    if name == WHOLE_LEMMA_KEY {
        return Some(Key::Text(TextKey::Lemma));
    }
    Key::from_name(name).filter(|&key| only_value(key).is_none_or(is_only_value))
}

fn only_value(key: Key) -> Option<&'static str> {
    match key {
        Key::Ni => Some("ni"),
        Key::EndsKanji => Some("y"),
        Key::Government => Some("ni"),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum ValueSpec<'a> {
    Bare(&'a str),
    Prefix(&'a str),
    PrefixAndSuffix,
    Suffix(&'a str),
    List { name: &'a str, suffix: bool },
}

const PREFIX_AND_SUFFIX_MESSAGE: &str = "^ and $ are not used together (^value$ is key=value)";

const EMPTY_AFFIX_VALUE_MESSAGE: &str = "prefix comparison (^) value is empty";

const LEMMA_TAG_AFFIX_MESSAGE: &str = "a lemma prefix (^) or suffix ($) value cannot use the sense tag `_` (write a prefix with only one at the end, as in `^value_`)";

const EMPTY_LEMMA_VALUE_MESSAGE: &str = "an empty value in an l or lb condition matches no token (a base form is never empty). Write a value";

const EMPTY_PREFIX_VALUE_MESSAGE: &str = "an empty value (empty alternative or empty ^) in a p f t condition matches every value. Write a value";

fn value_pats<'a>(spec: ValueSpec<'a>, shape: FieldShape, lookup: Lookup<'_, 'a>) -> Result<Vec<Pat<'a>>, String> {
    if shape.exact_key && matches!(spec, ValueSpec::Bare("") | ValueSpec::Prefix("")) {
        return Err(EMPTY_PREFIX_VALUE_MESSAGE.to_string());
    }
    let anchored = matches!(
        spec,
        ValueSpec::Bare("")
            | ValueSpec::Prefix(_)
            | ValueSpec::PrefixAndSuffix
            | ValueSpec::Suffix(_)
            | ValueSpec::List { suffix: true, .. }
    );
    if shape.whole_lemma && anchored {
        return Err("the value of an exact lemma condition (lx) is non-empty text and takes no ^ or $ (e.g. lx=なる)".to_string());
    }
    if shape.never_empty && matches!(spec, ValueSpec::Bare("")) {
        return Err(EMPTY_LEMMA_VALUE_MESSAGE.to_string());
    }
    let pats = match spec {
        ValueSpec::List { name, suffix } => list_pats(name, suffix, shape, lookup)?,
        ValueSpec::Prefix(text) => vec![prefix_pat(text)?],
        ValueSpec::PrefixAndSuffix => return Err(PREFIX_AND_SUFFIX_MESSAGE.to_string()),
        ValueSpec::Suffix(text) => vec![suffix_pat(text, shape)?],
        ValueSpec::Bare(text) => vec![Pat::new(text, shape.bare_mode())],
    };
    if shape.lemma_key && pats.iter().any(|pat| lemma_affix_has_tag(pat.mode, pat.text)) {
        return Err(LEMMA_TAG_AFFIX_MESSAGE.to_string());
    }
    Ok(pats)
}

fn lemma_affix_has_tag(mode: PatMode, text: &str) -> bool {
    let tagged = text.contains(LEMMA_TAG_SEPARATOR);
    let headword_tail = text
        .strip_suffix(LEMMA_TAG_SEPARATOR)
        .is_some_and(|head| !head.is_empty() && !head.contains(LEMMA_TAG_SEPARATOR));
    match mode {
        PatMode::Prefix => tagged && !headword_tail,
        PatMode::Suffix => tagged,
        PatMode::Equal | PatMode::Exact => false,
    }
}

fn list_pats<'a>(list: &'a str, suffix: bool, shape: FieldShape, lookup: Lookup<'_, 'a>) -> Result<Vec<Pat<'a>>, String> {
    if suffix && !shape.string_key {
        return Err("end comparison ($) is used only on the s l lb k keys".to_string());
    }
    let Some(words) = lookup.words(list) else {
        return Err(unknown_list_message(list));
    };
    if suffix && words.iter().any(|word| word.is_empty()) {
        return Err("end comparison ($) value is empty".to_string());
    }
    let mode = if suffix { PatMode::Suffix } else { shape.bare_mode() };
    Ok(words.iter().map(|&text| Pat::new(text, mode)).collect())
}

fn prefix_pat(text: &str) -> Result<Pat<'_>, String> {
    if text.is_empty() {
        return Err(EMPTY_AFFIX_VALUE_MESSAGE.to_string());
    }
    Ok(Pat::new(text, PatMode::Prefix))
}

fn suffix_pat(text: &str, shape: FieldShape) -> Result<Pat<'_>, String> {
    if !shape.string_key && !shape.exact_key {
        return Err("end comparison ($) is used only on the s l lb k keys, exact comparison ($) only on the p f t keys".to_string());
    }
    if text.is_empty() {
        return Err("end comparison ($) value is empty".to_string());
    }
    Ok(Pat::new(text, if shape.exact_key { PatMode::Exact } else { PatMode::Suffix }))
}

fn check_values<'a>(key: Key, pats: &[Pat<'a>], lookup: Lookup<'_, 'a>) -> Result<(), String> {
    if is_grammar_only_key(key) && pats.iter().any(|pat| pat.mode != PatMode::Equal || pat.text.is_empty()) {
        return Err(GRAMMAR_ONLY_MESSAGE.to_string());
    }
    if matches!(key, Key::SemClass | Key::SemClassSuffix | Key::SemClassSurface) {
        return check_class_names(pats, lookup);
    }
    if let Key::Text(text_key) = key {
        return pats.iter().try_for_each(|pat| check_text_value(text_key, pat));
    }
    let Some(check) = VALUE_CHECKS.iter().find(|check| check.key == key) else {
        return Ok(());
    };
    for pat in pats {
        if pat.mode != PatMode::Equal || !(check.accepts)(pat.text, lookup) {
            return Err(check.message.to_string());
        }
    }
    Ok(())
}

fn check_text_value(key: TextKey, pat: &Pat<'_>) -> Result<(), String> {
    match key {
        TextKey::Pos => check_listed_head(head_inventory::POS_KIND, pat),
        TextKey::ConjType => check_listed_head(head_inventory::CONJUGATION_TYPE_KIND, pat),
        _ => check_normalized(key, pat.text),
    }
}

fn check_listed_head(kind: &str, pat: &Pat<'_>) -> Result<(), String> {
    if HeadInventory::shared()?.matches(kind, pat.text, pat.mode) {
        return Ok(());
    }
    Err(head_inventory::unlisted_message(kind, pat.text))
}

fn check_normalized(key: TextKey, text: &str) -> Result<(), String> {
    match literal_detail(key, text).filter(|_| is_normalized_text(key)) {
        Some(detail) => Err(unnormalized_error(&detail)),
        None => Ok(()),
    }
}

pub(crate) fn unknown_form_message(text: &str) -> String {
    format!("unknown inflected form `{text}` (see data/ja_form.tsv)")
}

fn check_normalized_set(key: TextKey, set: &str) -> Result<(), String> {
    match unnormalized_set_detail(set).filter(|_| is_normalized_text(key)) {
        Some(detail) => Err(unnormalized_error(&detail)),
        None => Ok(()),
    }
}

const DEAD_FORM_CLASS_MESSAGE: &str = "the inflected form character class condition (f:) matches no form in data/ja_form.tsv";

fn dead_form_test(kind: &Kind<'_>) -> Result<(), String> {
    match kind {
        Kind::Field(Key::Text(TextKey::Form), pats) => {
            match pats.iter().find(|&pat| form_set::FormSet::of_patterns(std::slice::from_ref(pat)).is_empty()) {
                Some(pat) => Err(unknown_form_message(pat.text)),
                None => Ok(()),
            }
        }
        Kind::Contains(TextKey::Form, texts) => {
            let names_none = |text: &&str| form_set::FormSet::matching(|spelling| spelling.contains(*text)).is_empty();
            match texts.iter().copied().find(names_none) {
                Some(text) => Err(unknown_form_message(text)),
                None => Ok(()),
            }
        }
        Kind::Class { key: TextKey::Form, .. } if form_set::FormSet::of_condition(kind).is_some_and(form_set::FormSet::is_empty) => {
            Err(DEAD_FORM_CLASS_MESSAGE.to_string())
        }
        _ => Ok(()),
    }
}

pub(crate) fn undeclared_class(name: &str) -> String {
    format!("semantic class {name} is not declared in data/rules/classes/")
}

fn check_class_names<'a>(pats: &[Pat<'a>], lookup: Lookup<'_, 'a>) -> Result<(), String> {
    for pat in pats {
        if pat.mode != PatMode::Equal {
            return Err(SEM_CLASS_MODE_MESSAGE.to_string());
        }
        if !lookup.is_class(pat.text) {
            return Err(undeclared_class(pat.text));
        }
    }
    Ok(())
}

fn is_retag_mark_name(name: &str) -> bool {
    name == jk_trans_rules_ir::rewrite_ir::BIG_VOWEL_MARK_NAME
        || name == jk_trans_rules_ir::rewrite_ir::TOKORO_YANGBO_MARK_NAME
        || crate::cell_parse::parse_mark(name, name).is_ok_and(|mark| mark.is_readable_by_condition())
}

fn span_class_key(name: &str) -> Result<TextKey, String> {
    TextKey::from_name(name)
        .filter(|key| key.is_string_key())
        .ok_or_else(|| "a character span `key[a:b]` is used only on the s l lb k keys".to_string())
}

const SAME_OPERAND_SHAPE_MESSAGE: &str = "both sides of a column comparison take the form `$column[a:b]|conversion.len` (conversions: kata hira nolong udan edan stretch dict elbase)";

const SAME_OPERAND_KEY_MESSAGE: &str = "the columns of a column comparison are s l lb k only";

fn same_operand_key(name: &str) -> Result<TextKey, String> {
    TextKey::from_name(name).filter(|key| key.is_string_key()).ok_or_else(|| SAME_OPERAND_KEY_MESSAGE.to_string())
}

fn slot_filter(filter: Filter) -> Result<Filter, String> {
    if matches!(filter, Filter::Godan | Filter::Row) {
        return Err("godan and row conversions are used only on inflection type values (`t=$name.t|godan`, `t=$name.s|row`)".to_string());
    }
    Ok(filter)
}

fn same_cond<'a>(left: Operand, right: Operand, neg: bool) -> Result<Cond<'a>, String> {
    if left.len != right.len {
        return Err("a column comparison must compare text on both sides (`$s==$l`) or character counts on both sides (`$s.len==$l.len`)".to_string());
    }
    Ok(Cond::new(Kind::Same(Box::new(OperandPair { left, right })), neg))
}

#[derive(Clone, Copy)]
enum ClassPart<'a> {
    Name(&'a str),
    Literal(&'a str),
}

#[derive(Default)]
struct ClassMembers<'a> {
    mask: u16,
    set: &'a str,
}

impl<'a> ClassMembers<'a> {
    fn add(&mut self, part: ClassPart<'a>) -> Result<(), String> {
        match part {
            ClassPart::Literal(literal) => {
                if literal.is_empty() {
                    return Err("character set literal is empty".to_string());
                }
                if literal.contains('"') {
                    return Err("a character set literal cannot contain a quote".to_string());
                }
                if !self.set.is_empty() {
                    return Err("a character set literal is used only once per class alternative".to_string());
                }
                self.set = literal;
            }
            ClassPart::Name(name) => match CLASSES.iter().find(|(known, _)| *known == name) {
                Some(&(_, bits)) => self.mask |= bits,
                None => return Err("unknown character class (kanji han hira kata kana long small any; a character set is \"…\")".to_string()),
            },
        }
        Ok(())
    }
}

pub(crate) const CLASS_COUNT_INTEGER_MESSAGE: &str = "a and b of a character count range are integers of 0 or more";

fn class_bits(name: &str) -> Vec<u32> {
    let mask = CLASSES.iter().find(|(known, _)| *known == name).map_or(0, |(_, bits)| *bits);
    (0..u16::BITS).filter(|bit| mask >> bit & 1 == 1).collect()
}

fn class_count(from: Option<usize>, to: Option<usize>) -> Result<(usize, usize), String> {
    if from.is_none() && to.is_none() {
        return Err("character count range is empty (`[:]`)".to_string());
    }
    let (low, high) = (from.unwrap_or(0), to.unwrap_or(usize::MAX));
    if low >= high {
        return Err("a of the character count range is b or more".to_string());
    }
    if high <= 1 {
        return Err("a class condition needs at least one character, so this range is always false".to_string());
    }
    Ok((low.max(1), high))
}

enum Tree<'a> {
    Lit(Cond<'a>),
    And(Vec<Tree<'a>>),
    Or(Vec<Tree<'a>>),
    Not(Box<Tree<'a>>),
}

fn sorted_text(values: impl Iterator<Item = String>) -> String {
    let mut values: Vec<String> = values.collect();
    values.sort_unstable();
    values.dedup();
    values.join(",")
}

fn kind_meaning(kind: &Kind) -> String {
    match kind {
        Kind::Field(key, pats) => {
            format!("{key:?}={}", sorted_text(pats.iter().map(|pat| format!("{:?}{:?}", pat.mode, pat.text))))
        }
        Kind::Contains(key, texts) => {
            format!("{key:?}~{}", sorted_text(texts.iter().map(|text| format!("{text:?}"))))
        }
        Kind::Class { key, mask, set, min, max, span } => {
            let characters = sorted_text(set.chars().map(String::from));
            format!("{key:?}:{mask:?} {characters:?} {min} {max} {span:?}")
        }
        other => format!("{other:?}"),
    }
}

impl Tree<'_> {
    fn meaning(&self, negated: bool) -> String {
        let (items, all) = match self {
            Tree::Lit(cond) => {
                return format!("{}{}", if cond.neg == negated { "" } else { "!" }, kind_meaning(&cond.kind));
            }
            Tree::Not(inner) => return inner.meaning(!negated),
            Tree::And(items) => (items, !negated),
            Tree::Or(items) => (items, negated),
        };
        match items.as_slice() {
            [only] => only.meaning(negated),
            items => {
                let joined = sorted_text(items.iter().map(|item| item.meaning(negated)));
                format!("{}({joined})", if all { "all" } else { "any" })
            }
        }
    }
}

fn expand_macro<'a>(lookup: Lookup<'_, 'a>, name: &str, range: SrcRange, neg: bool) -> Result<Tree<'a>, String> {
    let Some(terms) = lookup.cond(name) else {
        if lookup.is_pattern(name) {
            return Err("a pattern is several slots, so it is called only from a rewrite slot line (use cond where a condition goes)".to_string());
        }
        return Err(format!("unknown condition `%{name}`"));
    };
    let located = |cond: &Cond<'a>| Tree::Lit(Cond { range, ..cond.clone() });
    let tree = Tree::Or(terms.iter().map(|term| Tree::And(term.iter().map(located).collect())).collect());
    Ok(if neg { Tree::Not(Box::new(tree)) } else { tree })
}

fn atom_count(terms: &[Vec<Cond>]) -> usize {
    terms.iter().map(Vec::len).sum()
}

fn expansion_atoms(left: &[Vec<Cond>], right: &[Vec<Cond>]) -> usize {
    atom_count(left).saturating_mul(right.len()).saturating_add(atom_count(right).saturating_mul(left.len()))
}

fn product<'a>(left: &[Vec<Cond<'a>>], right: &[Vec<Cond<'a>>]) -> Result<Vec<Vec<Cond<'a>>>, String> {
    if left.len().saturating_mul(right.len()) > MAX_TERMS {
        return Err(TOO_MANY_TERMS_MESSAGE.to_string());
    }
    if expansion_atoms(left, right) > MAX_ATOMS {
        return Err(TOO_MANY_ATOMS_MESSAGE.to_string());
    }
    let mut out = Vec::with_capacity(left.len() * right.len());
    for a in left {
        for b in right {
            out.push(a.iter().chain(b).cloned().collect());
        }
    }
    Ok(out)
}

fn dnf<'a>(tree: &Tree<'a>, neg: bool) -> Result<Vec<Vec<Cond<'a>>>, String> {
    match tree {
        Tree::Lit(cond) => {
            let mut cond = cond.clone();
            cond.neg ^= neg;
            Ok(vec![vec![cond]])
        }
        Tree::Not(inner) => dnf(inner, !neg),
        Tree::And(items) | Tree::Or(items) => {
            let is_and = matches!(tree, Tree::And(_));
            let multiplies = is_and != neg;
            if multiplies {
                let mut acc = vec![Vec::new()];
                for item in items {
                    acc = product(&acc, &dnf(item, neg)?)?;
                }
                Ok(acc)
            } else {
                let mut acc = Vec::new();
                for item in items {
                    acc.extend(dnf(item, neg)?);
                    if acc.len() > MAX_TERMS {
                        return Err(TOO_MANY_TERMS_MESSAGE.to_string());
                    }
                    if atom_count(&acc) > MAX_ATOMS {
                        return Err(TOO_MANY_ATOMS_MESSAGE.to_string());
                    }
                }
                Ok(acc)
            }
        }
    }
}

pub(crate) const ALWAYS_FALSE_MESSAGE: &str = "condition is always false";
pub(crate) const ALWAYS_TRUE_MESSAGE: &str = "condition is always true (an alternative and its negation are in the same list)";
pub(crate) const REPEATED_CHECK_MESSAGE: &str = "the same condition is already in this place (write it once)";
pub(crate) const REPEATED_ALTERNATIVE_MESSAGE: &str = "the same alternative is already in this place (write it once)";

fn solve<'a>(tree: &Tree<'a>) -> Result<Vec<Vec<Cond<'a>>>, String> {
    let terms = dnf(tree, false)?;
    if terms.is_empty() {
        return Err(ALWAYS_FALSE_MESSAGE.to_string());
    }
    Ok(terms)
}
