use std::hash::Hash;

use crate::data_table::{self, DataTable, Row};
use crate::fast_hash::HashMap;
use crate::hangul::{jong, last_syllable, set_last_jong};
use crate::table_schema::KANA_LITERAL;
use crate::transfer::table_eval::{self, handle};
use crate::transfer::table_eval::static_tables::{KANA_LOAN_REF, KanaLoanRow, KanaLoanRowProbe};
use jk_trans_rules_ir::affix_data::{LoanRule, LoanRuleScope};
use jk_trans_rules_ir::table_ref::col;
use jk_trans_text::kana_char::katakana_to_hiragana;

pub mod learned;
pub mod loan_gloss;
pub mod sound_word;

const LONG_MARK: char = '\u{30FC}';

#[derive(Clone, Copy)]
enum KanaChar {
    Long,
    Base(char),
}

fn normalize_kana_char(ch: char) -> Option<KanaChar> {
    if ch == LONG_MARK {
        return Some(KanaChar::Long);
    }
    let code = ch as u32;
    if (0x3041..=0x3096).contains(&code) {
        return Some(KanaChar::Base(ch));
    }
    if (0x30A1..=0x30F6).contains(&code) {
        return Some(KanaChar::Base(katakana_to_hiragana(ch)));
    }
    None
}

const LITERAL_KIND_COLUMN: usize = 0;
const LITERAL_KEY_COLUMN: usize = 1;
const LITERAL_VALUE_COLUMN: usize = 2;
const BASE_KIND: &str = "base";
const YOUON_KIND: &str = "youon";
const FOREIGN_KIND: &str = "foreign";
const SMALL_KIND: &str = "small";

type CharPair = (char, char);

#[derive(Default)]
pub struct KanaLiteral {
    base: HashMap<char, &'static str>,
    combos: HashMap<CharPair, &'static str>,
    small: HashMap<char, &'static str>,
}

fn key_chars<const COUNT: usize>(row: &Row<'static>) -> Result<[char; COUNT], String> {
    let chars: Vec<char> = row.cell(LITERAL_KEY_COLUMN).chars().collect();
    chars.try_into().map_err(|_| row.cell_error(LITERAL_KEY_COLUMN, "the key length does not match the kind"))
}

fn insert_literal<K: Eq + Hash>(
    entries: &mut HashMap<K, &'static str>,
    key: K,
    row: &Row<'static>,
) -> Result<(), String> {
    match entries.insert(key, row.cell(LITERAL_VALUE_COLUMN)) {
        None => Ok(()),
        Some(_) => Err(row.cell_error(LITERAL_KEY_COLUMN, "an earlier row has the same key")),
    }
}

fn load_literal() -> Result<KanaLiteral, String> {
    let mut literal = KanaLiteral::default();
    for row in data_table::load_rows(&KANA_LITERAL)? {
        match row.cell(LITERAL_KIND_COLUMN) {
            BASE_KIND => {
                let [kana] = key_chars::<1>(&row)?;
                insert_literal(&mut literal.base, kana, &row)?;
            }
            SMALL_KIND => {
                let [kana] = key_chars::<1>(&row)?;
                insert_literal(&mut literal.small, kana, &row)?;
            }
            YOUON_KIND | FOREIGN_KIND => {
                let [base, small] = key_chars::<2>(&row)?;
                insert_literal(&mut literal.combos, (base, small), &row)?;
            }
            _ => return Err(row.cell_error(LITERAL_KIND_COLUMN, "unknown kind")),
        }
    }
    Ok(literal)
}

pub static LITERAL_TABLE: DataTable<KanaLiteral> = DataTable::new(load_literal);

pub fn is_kana_digraph(base: char, small: char) -> bool {
    LITERAL_TABLE.get().combos.contains_key(&(base, small))
}

fn apply_kana_char(result: &mut String, ch: char) -> bool {
    if let Some(syllable) = LITERAL_TABLE.get().small.get(&ch) {
        result.push_str(syllable);
        return true;
    }
    match ch {
        'っ' => {
            if let Some(syllable) = last_syllable(result)
                && syllable.jong == jong::NONE
            {
                *result = set_last_jong(result, jong::S);
            }
        }
        'ん' => {
            if let Some(syllable) = last_syllable(result)
                && syllable.jong == jong::NONE
            {
                *result = set_last_jong(result, jong::N);
            } else {
                result.push('응');
            }
        }
        _ => return false,
    }
    true
}

fn normalize_kana_text(text: &str) -> Option<Vec<KanaChar>> {
    text.chars().map(normalize_kana_char).collect()
}

fn transliterate_step(normalized: &[KanaChar], i: usize, result: &mut String) -> Option<usize> {
    let KanaChar::Base(current) = normalized[i] else {
        return Some(i + 1);
    };
    let literal = LITERAL_TABLE.get();
    if let Some(KanaChar::Base(next)) = normalized.get(i + 1).copied()
        && let Some(combo) = literal.combos.get(&(current, next))
    {
        result.push_str(combo);
        return Some(i + 2);
    }
    if !apply_kana_char(result, current) {
        result.push_str(literal.base.get(&current)?);
    }
    Some(i + 1)
}

pub fn transliterate_kana(text: &str) -> Option<String> {
    let normalized = normalize_kana_text(text)?;
    let mut result = String::new();
    let mut i = 0;
    while i < normalized.len() {
        i = transliterate_step(&normalized, i, &mut result)?;
    }
    Some(result)
}

fn hiragana_base(ch: char) -> Option<char> {
    match normalize_kana_char(ch)? {
        KanaChar::Base(base) => Some(base),
        KanaChar::Long => None,
    }
}

fn continues_long_vowel(previous: char, current: char) -> bool {
    matches!(
        (crate::analysis::hiragana_vowel(previous), current),
        (Some('う' | 'お'), 'う') | (Some('お'), 'お')
    )
}

fn attaches_to_previous_kana(ch: char) -> bool {
    is_small_kana_char(ch) && !matches!(ch, 'っ' | 'ッ')
}

fn kana_vowel(ch: char) -> Option<char> {
    hiragana_base(ch).and_then(crate::analysis::hiragana_vowel)
}

fn pronounced_long_vowels(text: &[char], pron: &str) -> Option<Vec<bool>> {
    let spoken = normalize_kana_text(pron)?;
    if spoken.len() != text.len() {
        return None;
    }
    let aligned = text.iter().zip(&spoken).all(|(&written, &said)| match said {
        KanaChar::Long => true,
        KanaChar::Base(base) => kana_vowel(written) == crate::analysis::hiragana_vowel(base),
    });
    aligned.then(|| spoken.iter().map(|said| matches!(said, KanaChar::Long)).collect())
}

pub fn without_name_long_vowels(text: &str, pron: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.windows(2).all(|pair| pair[0] == pair[1]) {
        return text.to_owned();
    }
    let pronounced_long = pronounced_long_vowels(&chars, pron);
    let mut kept = String::with_capacity(text.len());
    let mut previous: Option<char> = None;
    for (index, &ch) in chars.iter().enumerate() {
        let current = hiragana_base(ch);
        let continues = previous.zip(current).is_some_and(|(p, c)| continues_long_vowel(p, c));
        let is_long = continues && pronounced_long.as_deref().is_none_or(|long| long[index]);
        let next = chars.get(index + 1).copied();
        if is_long && !next.is_some_and(attaches_to_previous_kana) {
            previous = None;
            continue;
        }
        kept.push(ch);
        previous = current;
    }
    kept
}

pub fn transliterate_name(text: &str, pron: &str) -> Option<String> {
    transliterate_kana(&without_name_long_vowels(text, pron))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LoanScope<'a> {
    Plain,
    Glossed(&'a str),
    ForeignUnglossed,
}

impl LoanScope<'_> {
    pub fn has_foreign_evidence(self) -> bool {
        !matches!(self, LoanScope::Plain)
    }

    fn has_gloss(self) -> bool {
        matches!(self, LoanScope::Glossed(_))
    }

    fn aligns_to_word_tail(self, normalized: &[KanaChar]) -> bool {
        match self {
            LoanScope::Plain | LoanScope::ForeignUnglossed => false,
            LoanScope::Glossed(gloss) => loan_gloss::aligns_to_word_tail(normalized, gloss),
        }
    }

    fn placements(self, normalized: &[KanaChar]) -> Option<Vec<loan_gloss::Placement>> {
        match self {
            LoanScope::Plain | LoanScope::ForeignUnglossed => None,
            LoanScope::Glossed(gloss) => loan_gloss::plan(normalized, gloss),
        }
    }
}

#[derive(Clone, Copy)]
enum RuleEvidence {
    Any,
    ForeignOrGlossed,
    GlossedOnly,
}

impl RuleEvidence {
    fn is_met_by(self, scope: LoanScope<'_>) -> bool {
        match self {
            RuleEvidence::Any => true,
            RuleEvidence::ForeignOrGlossed => scope.has_foreign_evidence(),
            RuleEvidence::GlossedOnly => scope.has_gloss(),
        }
    }
}

fn coda_jong(jamo: char) -> Option<u8> {
    Some(match jamo {
        'ㄱ' => jong::G,
        'ㄴ' => jong::N,
        'ㄹ' => jong::L,
        'ㅁ' => jong::M,
        'ㅂ' => jong::B,
        'ㅅ' => jong::S,
        'ㅇ' => jong::NG,
        _ => return None,
    })
}

fn loan_rule_usable(scope: LoanRuleScope, long_word: bool, loan_scope: LoanScope<'_>) -> bool {
    let (evidence, any_length) = match scope {
        LoanRuleScope::Gloss => (RuleEvidence::ForeignOrGlossed, false),
        LoanRuleScope::GlossAny => (RuleEvidence::ForeignOrGlossed, true),
        LoanRuleScope::GlossOnly => (RuleEvidence::GlossedOnly, false),
        LoanRuleScope::Plain => (RuleEvidence::Any, false),
    };
    (long_word || any_length) && evidence.is_met_by(loan_scope)
}

fn apply_loan_rule(rule: &LoanRule, result: &mut String) -> bool {
    if let Some(jamo) = rule.coda {
        let Some(coda) = coda_jong(jamo) else { return false };
        match last_syllable(result) {
            Some(syllable) if syllable.jong == jong::NONE => {
                *result = set_last_jong(result, coda);
            }
            _ => return false,
        }
    }
    result.push_str(rule.text);
    true
}

handle::expect_column!(KanaLoanRow::PATTERN: col::Text<col::Prefix>);

fn matched_loan_rule(rest: &str, long_word: bool, scope: LoanScope<'_>, result: &mut String) -> Option<usize> {
    let probe = KanaLoanRowProbe { pattern: Some(rest) };
    table_eval::matching(KANA_LOAN_REF, &probe).find_map(|row| {
        let rule = row.out();
        let usable = loan_rule_usable(rule.scope, long_word, scope) && apply_loan_rule(&rule, result);
        usable.then(|| row.longest_text_match(KanaLoanRow::PATTERN, rest))
    })
}

fn kana_key_text(normalized: &[KanaChar]) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(normalized.len() * LONG_MARK.len_utf8());
    let mut starts = Vec::with_capacity(normalized.len());
    for kana in normalized {
        starts.push(text.len());
        text.push(match kana {
            KanaChar::Long => LONG_MARK,
            KanaChar::Base(ch) => *ch,
        });
    }
    (text, starts)
}

fn apply_placement(
    placement: loan_gloss::Placement,
    normalized: &[KanaChar],
    i: usize,
    result: &mut String,
) -> Option<usize> {
    match placement {
        loan_gloss::Placement::Epenthetic(epenthetic, coda) => epenthetic.apply(coda, result),
        loan_gloss::Placement::Dropped => {}
        loan_gloss::Placement::NasalCoda(coda) => match last_syllable(result) {
            Some(syllable) if syllable.jong == jong::NONE => *result = set_last_jong(result, coda),
            _ => return transliterate_step(normalized, i, result),
        },
        loan_gloss::Placement::Adjusted(adjustment) => {
            adjustment.add_coda(result);
            let next = transliterate_step(normalized, i, result)?;
            adjustment.shift_vowel(result);
            return Some(next);
        }
        loan_gloss::Placement::Unmarked => return transliterate_step(normalized, i, result),
    }
    Some(i + 1)
}

const MIN_LOANWORD_LETTERS: usize = 4;
const MIN_FOREIGN_UNGLOSSED_LETTERS: usize = 3;
const MIN_GLOSSED_SHORT_LETTERS: usize = 2;

pub fn has_gloss_plan(text: &str, scope: LoanScope<'_>) -> bool {
    normalize_kana_text(text).is_some_and(|normalized| {
        scope.placements(&normalized).is_some() || scope.aligns_to_word_tail(&normalized)
    })
}

pub fn transliterate_loanword(text: &str, scope: LoanScope<'_>) -> Option<String> {
    let normalized = normalize_kana_text(text)?;
    let letters = normalized.iter().filter(|c| matches!(c, KanaChar::Base(_))).count();
    let mut placements = scope.placements(&normalized);
    let min_letters = match scope {
        LoanScope::ForeignUnglossed => MIN_FOREIGN_UNGLOSSED_LETTERS,
        LoanScope::Plain | LoanScope::Glossed(_) => MIN_LOANWORD_LETTERS,
    };
    let long_word = letters >= min_letters;
    if !long_word {
        let usable = |plan: &Vec<loan_gloss::Placement>| {
            let usable_codas = loan_gloss::usable_in_short_word(plan, &normalized, letters);
            letters >= MIN_GLOSSED_SHORT_LETTERS && usable_codas
        };
        placements = placements.filter(usable);
    }
    let (key_text, starts) = kana_key_text(&normalized);
    let mut result = String::new();
    let mut i = 0;
    while i < normalized.len() {
        let placement = placements.as_ref().map_or(loan_gloss::Placement::Unmarked, |p| p[i]);
        if placement.overrides_rules() {
            i = apply_placement(placement, &normalized, i, &mut result)?;
            continue;
        }
        let matched = matched_loan_rule(&key_text[starts[i]..], long_word, scope, &mut result);
        i = match matched {
            Some(length) => i + length,
            None => apply_placement(placement, &normalized, i, &mut result)?,
        };
    }
    Some(if scope.has_foreign_evidence() { loan_gloss::simplify_affricates(&result) } else { result })
}

const LICK_WORD: &str = "낼름";
const LONG_LICK_WORD: &str = "낼르름";
const SLURP_WORD: &str = "후루룩";
const SLIME_WORD: &str = "질퍽";

pub fn wet_sound(text: &str) -> Option<String> {
    let chars: Vec<char> = kana_to_hiragana(text).chars().collect();
    let mut i = 0;
    let mut result = String::new();
    if chars.first() == Some(&'ん') {
        result.push_str("응 ");
        i = 1;
    }
    let plain_hiragana = kana_to_hiragana(text) == text;
    let mut units = 0;
    while i < chars.len() {
        let after_nasal = i == 1 && units == 0;
        let (next, word) = match chars[i] {
            'れ' => {
                let (next, elongated) = lick_re_unit(&chars, i, plain_hiragana)?;
                (next, if elongated { LONG_LICK_WORD } else { LICK_WORD })
            }
            'る' => (lick_ru_unit(&chars, i, after_nasal)?, LICK_WORD),
            'ず' if plain_hiragana => (slurp_unit(&chars, i)?, SLURP_WORD),
            'ぬ' if plain_hiragana => (slime_unit(&chars, i)?, SLIME_WORD),
            _ => return None,
        };
        i = next;
        while chars.get(i).is_some_and(|&ch| is_lick_tail_char(ch)) {
            i += 1;
        }
        result.push_str(word);
        units += 1;
    }
    (units > 0).then_some(result)
}

fn lick_re_unit(chars: &[char], start: usize, plain_hiragana: bool) -> Option<(usize, bool)> {
    let mut i = start + 1;
    if matches!(chars.get(i), Some('ぉ' | 'お' | 'う')) && plain_hiragana {
        return Some((i + 1, false));
    }
    while matches!(chars.get(i), Some('ぇ' | 'え' | 'ぉ')) {
        i += 1;
    }
    let core = *chars.get(i)?;
    match core {
        'ろ' | 'る' => i += 1,
        'り' if chars.get(i + 1) == Some(&'ゅ') => i += 2,
        'ち' | 'じ' | 'ぢ' if matches!(chars.get(i + 1), Some('ゃ' | 'ゅ' | 'ょ')) => {
            i = past_trailing_ru(chars, i + 2)
        }
        'ぷ' => i += 1,
        _ => return None,
    }
    let mut elongated = false;
    while matches!(core, 'ろ' | 'る') && chars.get(i) == Some(&core) {
        elongated = true;
        i += 1;
    }
    Some((i, elongated))
}

fn lick_ru_unit(chars: &[char], start: usize, after_nasal: bool) -> Option<usize> {
    let echoes = chars[start + 1..].iter().take_while(|&&ch| matches!(ch, 'ろ' | 'る')).count();
    let echoes_with_ro = chars.get(start + 1) == Some(&'ろ');
    (echoes_with_ro || after_nasal).then_some(start + 1 + echoes)
}

fn slurp_unit(chars: &[char], start: usize) -> Option<usize> {
    let echoes = chars[start + 1..].iter().take_while(|&&ch| matches!(ch, 'ぞ' | 'ず' | 'る')).count();
    let slurp_echo = chars.get(start + 1) == Some(&'ぞ');
    (echoes > 1 || slurp_echo).then_some(start + 1 + echoes)
}

fn slime_unit(chars: &[char], start: usize) -> Option<usize> {
    match (chars.get(start + 1)?, chars.get(start + 2)) {
        ('ち' | 'ぢ' | 'り', Some('ゅ')) => Some(past_trailing_ru(chars, start + 3)),
        ('ぶ' | 'ぷ' | 'ろ', _) => Some(start + 2),
        _ => None,
    }
}

fn past_trailing_ru(chars: &[char], at: usize) -> usize {
    at + usize::from(chars.get(at) == Some(&'る'))
}

fn is_lick_tail_char(ch: char) -> bool {
    matches!(ch, 'ぅ' | 'ぉ' | 'お' | 'う' | 'ぁ' | 'っ' | 'ん' | 'ー' | '〜' | '～')
}

pub fn append_kana_tail(buffer: &str, tail: &str) -> Option<String> {
    let mut result = buffer.to_owned();
    for ch in tail.chars() {
        match normalize_kana_char(ch)? {
            KanaChar::Long => {}
            KanaChar::Base(base) => {
                if !apply_kana_char(&mut result, base) {
                    return None;
                }
            }
        }
    }
    Some(result)
}

pub fn is_small_kana_run(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_small_kana_char)
}

pub fn is_small_kana_char(ch: char) -> bool {
    matches!(
        ch,
        'ぁ' | 'ぃ'
            | 'ぅ'
            | 'ぇ'
            | 'ぉ'
            | 'っ'
            | 'ゃ'
            | 'ゅ'
            | 'ょ'
            | 'ゎ'
            | 'ァ'
            | 'ィ'
            | 'ゥ'
            | 'ェ'
            | 'ォ'
            | 'ッ'
            | 'ャ'
            | 'ュ'
            | 'ョ'
            | 'ヮ'
    )
}

pub fn is_kana_char(ch: char) -> bool {
    matches!(normalize_kana_char(ch), Some(KanaChar::Base(_)))
}

pub fn is_reduplicated_kana(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let half = chars.len() / 2;
    half >= 2
        && chars.len() == half * 2
        && chars[..half] == chars[half..]
        && chars
            .iter()
            .all(|c| matches!(c, 'ァ'..='ヺ' | 'ぁ'..='ゖ' | 'ー'))
}

pub fn kana_to_hiragana(text: &str) -> String {
    text.chars()
        .map(|ch| match normalize_kana_char(ch) {
            Some(KanaChar::Base(base)) => base,
            _ => ch,
        })
        .collect()
}

pub fn is_sokuon_run(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|ch| matches!(ch, 'っ' | 'ッ'))
}

pub fn contains_small_vowel(text: &str) -> bool {
    text.chars()
        .any(|ch| matches!(ch, 'ぁ' | 'ぃ' | 'ぅ' | 'ぇ' | 'ぉ' | 'ァ' | 'ィ' | 'ゥ' | 'ェ' | 'ォ'))
}

fn syllable_initials(text: &str) -> Vec<u8> {
    let syllables = text.chars().filter_map(crate::hangul::Syllable::from_char);
    syllables.map(|syllable| syllable.cho).collect()
}

fn common_subsequence_len(left: &[u8], right: &[u8]) -> usize {
    let mut table = vec![vec![0usize; right.len() + 1]; left.len() + 1];
    for (i, a) in left.iter().enumerate() {
        for (j, b) in right.iter().enumerate() {
            table[i + 1][j + 1] = if a == b {
                table[i][j] + 1
            } else {
                table[i][j + 1].max(table[i + 1][j])
            };
        }
    }
    table[left.len()][right.len()]
}

pub fn simplify_loan_affricates(korean: &str) -> String {
    loan_gloss::simplify_affricates(korean)
}

const CHO_PIEUP: u8 = 17;

fn loan_initials(text: &str) -> Vec<u8> {
    syllable_initials(text)
        .into_iter()
        .map(|initial| if initial == CHO_PIEUP { crate::hangul::cho::H } else { initial })
        .collect()
}

pub fn sounds_like_transliteration(korean: &str, surface: &str) -> bool {
    let Some(sound) = transliterate_kana(surface) else { return false };
    let gloss_initials = loan_initials(korean);
    let sound_initials = loan_initials(&sound);
    let shorter = gloss_initials.len().min(sound_initials.len());
    gloss_initials.first() == sound_initials.first()
        && gloss_initials.len().abs_diff(sound_initials.len()) <= 1
        && common_subsequence_len(&gloss_initials, &sound_initials) + 1 >= shorter
}
