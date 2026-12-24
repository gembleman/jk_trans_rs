use super::*;
use super::renderer::{is_hangul_syllable, is_hangul_text};
use crate::kana::sounds_like_transliteration;
use crate::token::{joined_surface, pos};
use crate::transfer::grammar::nominal_chain::reading::is_sino_word_reading;
use crate::transfer::grammar::nominal_chain::{NominalWord, WordKind};
use std::ops::Range;

const LEAST_WORD_SYLLABLES: usize = 2;
const NAME_SEPARATOR: &str = "・";

pub(super) struct BareWord<'a> {
    pub(super) text: Range<usize>,
    pub(super) word: String,
    pub(super) source: &'a [Token],
    pub(super) in_split_name: bool,
    pub(super) is_whole_gloss: bool,
}

fn is_full_word(word: &str) -> bool {
    word.chars().count() >= LEAST_WORD_SYLLABLES && is_hangul_text(word)
}

fn last_word(text: &str) -> &str {
    text.rsplit(' ').next().unwrap_or(text)
}

fn are_homonyms(said: &Token, next: &Token, word: &str) -> bool {
    [said, next].into_iter().all(|token| is_sino_word_reading(&token.surface, word))
}

fn begins_by_chance(said: &str, next: &Token, korean: &str) -> bool {
    korean != said && sounds_like_transliteration(korean, &next.surface)
}

fn stands_bare(token: &Token) -> bool {
    [pos::NOUN, pos::PRONOUN, pos::ADVERB, pos::ADJECTIVAL_NOUN, pos::CONJUNCTION]
        .into_iter()
        .any(|class| token.is(class))
        && !token.is(pos::NOUN_NUMERAL)
}

fn repeats_in_source(said: &[Token], next: &[Token]) -> bool {
    let (Some(last), Some(first)) = (said.last(), next.first()) else { return false };
    let compared = said.iter().map(|token| token.surface.chars().count()).sum::<usize>().min(next.len());
    let next = joined_surface(&next[..compared]);
    last.lemma == first.lemma
        || (0..said.len()).any(|from| next.starts_with(joined_surface(&said[from..]).as_ref()))
}

fn is_person(token: &Token) -> bool {
    token.is(pos::NOUN_PROPER_PERSON)
}

fn tells_words_apart(tokens: &[Token], word: &str, next: &NominalWord) -> bool {
    let may_be_name = next.korean == word || next.kind == WordKind::KanaTransliterate;
    (may_be_name && tokens.iter().any(is_person))
        || (1..tokens.len()).any(|at| {
            let (said, following) = tokens.split_at(at);
            repeats_in_source(said, following)
                || are_homonyms(&said[at - 1], &following[0], word)
                || begins_by_chance(word, &following[0], &next.korean)
        })
}

pub(super) fn without_repeated_end<'a>(words: &'a [NominalWord], at: usize, tokens: &[Token]) -> &'a str {
    let korean = words[at].korean.as_str();
    let word = last_word(korean);
    let Some(next) = words[at + 1..].iter().find(|next| !next.korean.is_empty()) else { return korean };
    if is_full_word(word) && next.korean.starts_with(word) && !tells_words_apart(tokens, word, next) {
        korean[..korean.len() - word.len()].trim_end()
    } else {
        korean
    }
}

fn word_source(own: &[Token]) -> Option<&[Token]> {
    if let [lone] = own
        && lone.is(pos::PARTICLE)
    {
        return Some(own);
    }
    let last = own.iter().rposition(|token| !token.is(pos::PARTICLE))?;
    stands_bare(&own[last]).then(|| &own[..=last])
}

fn bare_text(node: &PlanNode) -> Option<&str> {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text),
        PlanNodeKind::Nominal(chain) => {
            chain.words.iter().rev().map(|word| word.korean.as_str()).find(|korean| !korean.is_empty())
        }
        _ => None,
    }
}

fn first_word(node: &PlanNode) -> Option<&str> {
    match node.kind() {
        PlanNodeKind::Word { text, .. } => Some(text),
        PlanNodeKind::Nominal(chain) => {
            chain.words.iter().map(|word| word.korean.as_str()).find(|korean| !korean.is_empty())
        }
        _ => None,
    }
}

pub(super) struct WordNode<'a> {
    ends_with: Option<(String, &'a [Token])>,
    begins_with: Option<String>,
    is_one_word: bool,
    from_here: Option<&'a [Token]>,
    pub(super) separates_name: bool,
}

impl<'a> WordNode<'a> {
    pub(super) fn of(tokens: &'a [Token], node: &PlanNode, after_bare_word: bool) -> Self {
        let (own, from_here) = match &node.origin {
            PlanOrigin::Tokens(span) => (&tokens[span.start..span.end], &tokens[span.start..]),
            PlanOrigin::Residual(_) => (&tokens[..0], &tokens[..0]),
        };
        let has_words = matches!(
            node.kind(),
            PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_) | PlanNodeKind::Predicate(_)
        );
        Self {
            ends_with: bare_text(node)
                .map(last_word)
                .filter(|text| is_full_word(text))
                .zip(word_source(own))
                .map(|(text, source)| (text.to_owned(), source)),
            begins_with: first_word(node).filter(|_| after_bare_word).map(str::to_owned),
            is_one_word: bare_text(node).is_some_and(|text| !text.contains(' ')),
            from_here: has_words.then_some(from_here),
            separates_name: matches!(node.kind(), PlanNodeKind::Punctuation { .. })
                && matches!(own, [mark] if mark.surface.as_ref() == NAME_SEPARATOR),
        }
    }

    fn holds(&self, word: &str, first: &Token) -> bool {
        self.begins_with
            .as_ref()
            .is_none_or(|korean| korean.starts_with(word) && !begins_by_chance(word, first, korean))
    }

    pub(super) fn bare_word(&self, text: &str) -> Option<BareWord<'a>> {
        let (word, source) = self.ends_with.as_ref()?;
        let before = text.strip_suffix(word.as_str())?;
        (!before.chars().next_back().is_some_and(is_hangul_syllable))
            .then(|| BareWord {
                text: before.len()..text.len(),
                word: word.clone(),
                source,
                in_split_name: false,
                is_whole_gloss: self.is_one_word,
            })
    }
}

impl<'a> BareWord<'a> {
    pub(super) fn is_said_by(&self, node: &WordNode, text: &str) -> bool {
        let (Some(last), Some(next @ [first, ..])) = (self.source.last(), node.from_here) else { return false };
        let word = self.word.as_str();
        text.get(self.text.start..)
            .and_then(|from_word| from_word.strip_prefix(word)?.strip_prefix(' '))
            .is_some_and(|rest| rest.starts_with(word))
            && (self.is_whole_gloss || node.begins_with.is_some())
            && node.holds(word, first)
            && !repeats_in_source(self.source, next)
            && !are_homonyms(last, first, word)
            && (self.in_split_name || is_person(last) == is_person(first))
    }
}

impl PlanRenderer<'_> {
    pub(super) fn may_cut_from(&self, at: usize) -> bool {
        self.pending_stutters.is_empty() && self.deferred_insert_end <= at
    }

    pub(super) fn cut_word(&mut self, cut: Range<usize>) {
        self.genitive_end = self.genitive_end.filter(|&end| end >= cut.end).map(|end| end - cut.len());
        self.gap_start = self.gap_start.filter(|&start| start < cut.start);
        self.text.replace_range(cut, "", Producer::RepeatedWord);
    }
}
