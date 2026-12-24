use std::ops::Range;

use crate::Dictionary;
use crate::Token;
use crate::dictionary::PHRASE_POS;
use crate::lemma::headword_of;
use crate::data_table::{self, DataTable, Row};
use crate::ja_form::JaForm;
use crate::table_schema::SPOKEN_GLOSS;
use crate::token::{joined_surface, pos};
use crate::transfer::bunsetsu::{AcceptedPrefix, Bunsetsu};
use crate::transfer::construction::Demonstrative;
use crate::transfer::grammar::nominal_chain::{NominalWord, default_word};
use crate::transfer::{is_mark_punctuation, is_punctuation};
use crate::transfer::line::LineRegister;
use crate::transfer::rule_log::SpanSite;
use crate::transfer::token_origins::Origins;

const COLUMN_WORD: usize = 0;
const COLUMN_POS_PREFIX: usize = 1;
const COLUMN_WRITTEN: usize = 2;
const COLUMN_SPOKEN: usize = 3;
const COLUMN_REGISTER: usize = 4;
const COLUMN_MODIFIER: usize = 5;
const COLUMN_AFTER: usize = 6;
const COLUMN_HEAD: usize = 7;

const AFTER_ANY: &str = "*";
const AFTER_BARE: &str = "-";
const AFTER_SEPARATOR: char = ',';

const HEAD_ANY: &str = "*";
const HEAD_VERB: &str = "verb";
const HEAD_COMMAND: &str = "command";
const HEAD_PAUSE: &str = "pause";

const WRITTEN_SEPARATOR: char = '|';

#[derive(Clone, Copy)]
struct Place<'a> {
    function: &'a [Token],
    modification: Modification,
    after_content: &'a [Token],
}

#[derive(Clone, Copy)]
pub struct WordSite<'a> {
    register: LineRegister,
    place: Option<Place<'a>>,
    pub accepted: Option<AcceptedPrefix>,
    pub content: SpanSite<'a>,
}

impl<'a> WordSite<'a> {
    pub const UNPLACED: Self = Self {
        register: LineRegister::Written,
        place: None,
        accepted: None,
        content: SpanSite::UNLOCATED,
    };

    pub fn of_bunsetsu(
        register: LineRegister,
        tokens: &'a [Token],
        bunsetsu: &Bunsetsu,
        origins: Origins<'a>,
    ) -> Self {
        let content = &bunsetsu.content;
        let place = Place {
            function: bunsetsu.function(tokens),
            modification: modification_before(tokens, bunsetsu.content.start),
            after_content: &tokens[bunsetsu.content.end..],
        };
        Self {
            register,
            place: Some(place),
            accepted: bunsetsu.accepted,
            content: SpanSite::at(origins, content.start, content.end - content.start),
        }
    }

    pub fn of_token(
        register: LineRegister,
        tokens: &'a [Token],
        index: usize,
        origins: Origins<'a>,
    ) -> Self {
        let place = Place {
            function: &[],
            modification: modification_before(tokens, index),
            after_content: &tokens[index + 1..],
        };
        Self {
            register,
            place: Some(place),
            accepted: None,
            content: SpanSite::at(origins, index, 1),
        }
    }
}

#[derive(Clone, Copy)]
enum Following<'a> {
    Content,
    Function(&'a [Token]),
}

#[derive(Clone, Copy)]
struct Ahead<'a> {
    within: &'a [Token],
    after_content: &'a [Token],
}

impl<'a> Ahead<'a> {
    fn tokens(self) -> impl Iterator<Item = &'a Token> {
        self.within.iter().chain(self.after_content)
    }
}

#[derive(Clone, Copy)]
struct SlotFacts<'a> {
    modification: Modification,
    following: Following<'a>,
    ahead: Ahead<'a>,
}

#[derive(Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum RowRegister {
    Spoken,
    Written,
    Any,
}

impl RowRegister {
    fn holds(self, line: LineRegister) -> bool {
        match self {
            Self::Any => true,
            Self::Spoken => line.is_spoken(),
            Self::Written => !line.is_spoken(),
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self == Self::Any || other == Self::Any || self == other
    }
}

#[derive(Clone, Copy, PartialEq, Eq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
enum Modifier {
    Any,
    Clause,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modification {
    Unmodified,
    Clause,
    Nominal,
}

impl Modifier {
    fn holds(self, modification: Modification) -> bool {
        match self {
            Self::Any => true,
            Self::Clause => modification == Modification::Clause,
            Self::None => modification == Modification::Unmodified,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PredicateHead {
    Any,
    Verb,
    Command,
    Pause,
}

impl PredicateHead {
    fn of_name(name: &str) -> Option<Self> {
        Some(match name {
            HEAD_ANY => Self::Any,
            HEAD_VERB => Self::Verb,
            HEAD_COMMAND => Self::Command,
            HEAD_PAUSE => Self::Pause,
            _ => return None,
        })
    }

    fn holds(self, ahead: Ahead) -> bool {
        match self {
            Self::Any => true,
            Self::Verb => starts_verb_predicate(ahead.tokens()),
            Self::Command => starts_suru_command(ahead.tokens()),
            Self::Pause => ahead.tokens().next().is_none_or(is_mark_or_blank),
        }
    }
}

enum After {
    Any,
    Only { bare: bool, lemmas: Vec<&'static str> },
}

impl After {
    fn of_cell(cell: &'static str) -> Result<Self, &'static str> {
        if cell == AFTER_ANY {
            return Ok(Self::Any);
        }
        let mut bare = false;
        let mut lemmas: Vec<&'static str> = Vec::new();
        for item in cell.split(AFTER_SEPARATOR) {
            if item == AFTER_BARE {
                if bare {
                    return Err("`-` appears twice");
                }
                bare = true;
            } else if item.is_empty() || item == AFTER_ANY {
                return Err("must be a single `*` or a comma-separated list of `-` and base forms");
            } else if lemmas.contains(&item) {
                return Err("the same base form appears twice");
            } else {
                lemmas.push(item);
            }
        }
        Ok(Self::Only { bare, lemmas })
    }

    fn holds(&self, following: Following) -> bool {
        let Self::Only { bare, lemmas } = self else {
            return true;
        };
        match following {
            Following::Content => false,
            Following::Function([]) => *bare,
            Following::Function(function) => function.iter().all(|token| {
                let lemma = token.lemma.sense_free();
                lemmas.contains(&lemma)
            }),
        }
    }
}

struct GlossRow {
    number: usize,
    word: &'static str,
    pos_prefix: &'static str,
    written: &'static str,
    spoken: &'static str,
    register: RowRegister,
    modifier: Modifier,
    after: After,
    head: PredicateHead,
}

impl GlossRow {
    fn replaces(&self, gloss: &str) -> bool {
        self.written.split(WRITTEN_SEPARATOR).any(|written| written == gloss)
    }

    fn dictionary_gloss(&self) -> &str {
        self.written.split(WRITTEN_SEPARATOR).next().unwrap_or(self.written)
    }

    fn matches_slot(&self, slot: &SlotWord) -> bool {
        [slot.lemma, slot.tagged, slot.spelled].contains(&self.word) && slot.pos.starts_with(self.pos_prefix)
    }

    fn shadows(&self, other: &Self) -> bool {
        self.word == other.word
            && self.pos_prefix == other.pos_prefix
            && self.written.split(WRITTEN_SEPARATOR).any(|written| other.replaces(written))
            && self.register.overlaps(other.register)
            && (self.head == PredicateHead::Any || self.head == other.head)
    }

    fn holds<'a>(&self, line: LineRegister, facts: impl FnOnce() -> SlotFacts<'a>) -> bool {
        if !self.register.holds(line) {
            return false;
        }
        let facts = facts();
        self.modifier.holds(facts.modification)
            && self.after.holds(facts.following)
            && self.head.holds(facts.ahead)
    }
}

static SPOKEN_GLOSSES: DataTable<Vec<GlossRow>> = DataTable::new(load_spoken_glosses);

fn load_spoken_glosses() -> Result<Vec<GlossRow>, String> {
    data_table::load_unique_rows(
        &SPOKEN_GLOSS,
        gloss_row_of,
        GlossRow::shadows,
        COLUMN_REGISTER,
        "an earlier row has the same (word, pos_prefix, written) with an overlapping register (any overlaps all) and head",
    )
}

fn gloss_row_of(row: &Row<'static>) -> Result<GlossRow, String> {
    let register = row.cell(COLUMN_REGISTER).parse::<RowRegister>()
        .map_err(|_| row.cell_error(COLUMN_REGISTER, "spoken·written·any"))?;
    let modifier = row.cell(COLUMN_MODIFIER).parse::<Modifier>()
        .map_err(|_| row.cell_error(COLUMN_MODIFIER, "any·clause·none"))?;
    let after = After::of_cell(row.cell(COLUMN_AFTER))
        .map_err(|reason| row.cell_error(COLUMN_AFTER, reason))?;
    let head = PredicateHead::of_name(row.cell(COLUMN_HEAD))
        .ok_or_else(|| row.cell_error(COLUMN_HEAD, "*·verb·command·pause"))?;
    if row.cell(COLUMN_WRITTEN).split(WRITTEN_SEPARATOR).any(|written| written == row.cell(COLUMN_SPOKEN)) {
        return Err(row.cell_error(COLUMN_SPOKEN, "the spoken gloss is the same as the written gloss"));
    }
    Ok(GlossRow {
        number: row.number,
        word: row.cell(COLUMN_WORD),
        pos_prefix: row.cell(COLUMN_POS_PREFIX),
        written: row.cell(COLUMN_WRITTEN),
        spoken: row.cell(COLUMN_SPOKEN),
        register,
        modifier,
        after,
        head,
    })
}

#[derive(Clone, Copy)]
struct SlotWord<'a> {
    lemma: &'a str,
    tagged: &'a str,
    spelled: &'a str,
    pos: &'a str,
}

fn spoken_value<'a>(
    slot: SlotWord,
    written: &str,
    line: LineRegister,
    facts: impl Fn() -> SlotFacts<'a>,
) -> Option<&'static str> {
    SPOKEN_GLOSSES
        .get()
        .iter()
        .find(|row| row.matches_slot(&slot) && row.replaces(written) && row.holds(line, &facts))
        .map(|row| row.spoken)
}

fn is_deictic_determiner(token: &Token) -> bool {
    Demonstrative::from_you_lemma(token.lemma.sense_free())
        .is_some_and(|demonstrative| demonstrative != Demonstrative::Onaji)
}

fn closes_clause_modifier(token: &Token) -> bool {
    if token.is(pos::ADNOMINAL) {
        !is_deictic_determiner(token)
    } else {
        token.is_plain_adnominal_predicate()
    }
}

fn closes_nominal_modifier(token: &Token) -> bool {
    token.is(pos::ADNOMINAL) || token.is(pos::NOUN) || token.is_no_case_particle()
}

fn modification_before(tokens: &[Token], index: usize) -> Modification {
    let Some(before) = index.checked_sub(1).and_then(|before| tokens.get(before)) else {
        return Modification::Unmodified;
    };
    if closes_clause_modifier(before) {
        Modification::Clause
    } else if closes_nominal_modifier(before) {
        Modification::Nominal
    } else {
        Modification::Unmodified
    }
}

fn is_continuative_adjective(token: &Token) -> bool {
    token.is(pos::ADJECTIVE) && token.form.is(JaForm::Continuative)
}

fn is_pause_char(c: char) -> bool {
    matches!(c, '、' | ',' | '…' | '‥' | '⋯' | '.')
}

fn is_pause_mark(token: &Token) -> bool {
    is_punctuation(token) && token.surface.chars().all(is_pause_char)
}

fn is_mark_or_blank(token: &Token) -> bool {
    is_mark_punctuation(token) || token.is(pos::WHITESPACE)
}

fn is_predicate_gap(token: &Token) -> bool {
    token.is(pos::ADVERB)
        || token.is(pos::ADNOMINAL)
        || token.is(pos::WHITESPACE)
        || is_pause_mark(token)
}

fn is_nominal_content(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::PREFIX)
        || token.is(pos::SUFFIX_NOMINAL)
}

fn starts_suru_command<'a>(following: impl Iterator<Item = &'a Token>) -> bool {
    let mut chain = following
        .take_while(|token| token.is(pos::VERB) || token.is_particle_or_aux())
        .peekable();
    chain.peek().is_some_and(|first| first.is_lemma(pos::VERB, "為る"))
        && chain.any(|token| token.form.is(JaForm::Imperative))
}

fn starts_verb_predicate<'a>(following: impl Iterator<Item = &'a Token>) -> bool {
    let mut rest = following.peekable();
    loop {
        while rest.next_if(|token| is_predicate_gap(token)).is_some() {}
        if rest.next_if(|token| is_continuative_adjective(token)).is_some() {
            return rest.peek().is_some_and(|token| token.is(pos::VERB));
        }
        while rest.next_if(|token| is_nominal_content(token)).is_some() {}
        let Some(first) = rest.peek() else {
            return false;
        };
        if first.is(pos::VERB) {
            return true;
        }
        let mut closing = None;
        while let Some(token) = rest.next_if(|token| token.is_particle_or_aux()) {
            closing = Some(token);
        }
        if !closing.is_some_and(Token::is_nominal_role_particle) {
            return false;
        }
    }
}

pub fn voice_words(
    word: &mut NominalWord,
    content_tokens: &[Token],
    span: Range<usize>,
    site: WordSite,
) {
    let Some(place) = site.place else {
        return;
    };
    let facts = || slot_facts(place, content_tokens, span.clone());
    let spelled = joined_surface(&content_tokens[span.clone()]);
    let slot = match &content_tokens[span.clone()] {
        [token] => SlotWord {
            lemma: token.lemma.sense_free(),
            tagged: token.lemma.as_ref(),
            spelled: &spelled,
            pos: token.pos.as_str(),
        },
        _ => SlotWord { lemma: &spelled, tagged: &spelled, spelled: &spelled, pos: PHRASE_POS },
    };
    if let Some(spoken) = spoken_value(slot, &word.korean, site.register, facts) {
        word.set_text(spoken);
    }
}

pub fn voice_content_words(words: &mut [NominalWord], content_tokens: &[Token], site: WordSite) {
    if words.len() != content_tokens.len() {
        return;
    }
    for (offset, word) in words.iter_mut().enumerate() {
        voice_words(word, content_tokens, offset..offset + 1, site);
    }
}

pub fn voice_token_word(word: &mut NominalWord, tokens: &[Token], index: usize, site: WordSite) {
    voice_words(word, std::slice::from_ref(&tokens[index]), 0..1, site);
}

fn attached_function<'a>(place: Place<'a>) -> &'a [Token] {
    let bracketed = place.after_content.iter().take_while(|token| token.is(pos::BRACKET_CLOSE)).count();
    if !place.function.is_empty() || bracketed == 0 {
        return place.function;
    }
    let outside = &place.after_content[bracketed..];
    let particles = outside.iter().take_while(|token| token.is_particle_or_aux()).count();
    &outside[..particles]
}

fn slot_facts<'a>(
    place: Place<'a>,
    content_tokens: &'a [Token],
    span: Range<usize>,
) -> SlotFacts<'a> {
    SlotFacts {
        modification: if span.start == 0 {
            place.modification
        } else {
            modification_before(content_tokens, span.start)
        },
        following: if span.end == content_tokens.len() {
            Following::Function(attached_function(place))
        } else {
            Following::Content
        },
        ahead: Ahead { within: &content_tokens[span.end..], after_content: place.after_content },
    }
}

pub fn check_spoken_gloss() -> Result<(), String> {
    SPOKEN_GLOSSES.check()
}

fn written_gloss(dictionary: &Dictionary, row: &GlossRow) -> String {
    if row.pos_prefix == PHRASE_POS {
        return dictionary.phrase(row.word).map(|entry| entry.korean.to_owned()).unwrap_or_default();
    }
    default_word(dictionary, &Token::new(headword_of(row.word), row.pos_prefix, row.word)).korean
}

pub fn check_written_glosses(dictionary: &Dictionary) -> Result<(), String> {
    SPOKEN_GLOSSES.check()?;
    for row in SPOKEN_GLOSSES.get() {
        let chosen = written_gloss(dictionary, row);
        if chosen != row.dictionary_gloss() {
            return Err(format!(
                "{}:{} the first written item differs from the dictionary gloss (the row is dead): expected {:?}, got {chosen:?} ({} {})",
                SPOKEN_GLOSS.file,
                row.number,
                row.dictionary_gloss(),
                row.word,
                row.pos_prefix
            ));
        }
    }
    Ok(())
}
