use std::ops::Range;

use jk_trans_text::hangul::is_hangul_syllable;
use crate::transfer::surface_marks::is_opening_punctuation;
use super::*;
use super::renderer::GENITIVE_JOSA;

const GEOT_DETERMINERS: [&str; 3] = ["그", "이", "저"];
const JOSA_BY_CODA: [(&str, &str); 7] =
    [("은", "는"), ("이", "가"), ("을", "를"), ("과", "와"), ("으로", "로"), ("이랑", "랑"), ("이라고", "라고")];
const ADVERB_DA: &str = "다";
const SPOKEN_GEOT_HEADS: [char; 5] = ['거', '겁', '건', '걸', '게'];

#[derive(Clone, Copy)]
pub(super) struct SentenceEnds<'a> {
    pub(super) old_man: &'a [usize],
    pub(super) spoken_genitive: &'a [usize],
}

struct WordEdit {
    at: usize,
    removed: usize,
    inserted: &'static str,
}

struct GeotOutput<'a> {
    result: String,
    sink: &'a mut EditSink,
    source: &'a str,
    spoken_genitive: &'a [usize],
}

pub(super) fn contract_colloquial_geot(
    text: &str,
    ends: SentenceEnds,
    polite: PoliteStyle,
    written_line: bool,
    sink: &mut EditSink,
) -> Option<String> {
    let mut output = GeotOutput { result: String::new(), sink, source: text, spoken_genitive: ends.spoken_genitive };
    let mut next_site = Some(output.next_site(0..text.len())?);
    output.result.reserve(text.len());
    let mut copied = 0;
    while let Some(site) = next_site {
        let sentence_start = text[copied..site]
            .rfind(is_sentence_end_mark)
            .map_or(copied, |mark| mark_run_end(text, copied + mark));
        let closing_mark = text[site..].find(is_sentence_end_mark);
        let end = closing_mark.map_or(text.len(), |mark| mark_run_end(text, site + mark));
        let casual = ends
            .old_man
            .iter()
            .any(|&e| e > sentence_start && (closing_mark.is_none() || e <= end));
        output.result.push_str(&text[copied..sentence_start]);
        let sentence = &text[sentence_start..end];
        output.push_sentence(sentence, sentence_start, casual, polite, written_line);
        copied = end;
        next_site = output.next_site(end..text.len());
    }
    output.result.push_str(&text[copied..]);
    Some(output.result)
}

pub(super) fn is_sentence_end_mark(character: char) -> bool {
    !is_hangul_syllable(character) && TEXT_SENTENCE_END_MARKS.contains(&character)
}

fn mark_run_end(text: &str, mark_at: usize) -> usize {
    text[mark_at..]
        .find(|c: char| !is_sentence_end_mark(c) && !is_closing_quote_or_bracket(c))
        .map_or(text.len(), |offset| mark_at + offset)
}

pub(super) fn is_closing_quote_or_bracket(character: char) -> bool {
    matches!(character, '」' | '』' | ')' | ']' | '"' | '\'' | '”' | '’' | '）' | '〉' | '》' | '>')
}

pub(super) fn ends_with_formal_word(text: &str, polite: PoliteStyle) -> bool {
    let trimmed = text.trim_end_matches(|character: char| !character.is_alphanumeric());
    let last_word_start = trimmed
        .char_indices()
        .rev()
        .take_while(|(_, character)| is_hangul_syllable(*character))
        .last()
        .map_or(trimmed.len(), |(index, _)| index);
    let last_word = &trimmed[last_word_start..];
    let detached = trimmed[..last_word_start].ends_with(char::is_whitespace);
    let detached_adverb = detached && last_word == ADVERB_DA;
    let spoken_hapsyo = polite != PoliteStyle::Haeyo && last_word.ends_with("니다");
    last_word.ends_with('다') && !detached_adverb && !spoken_hapsyo
}

fn ends_with_declarative_word(text: &str) -> bool {
    text.trim_end_matches(|character: char| !character.is_alphanumeric()).ends_with('다')
}

pub(super) fn quote_bracket_spans(sentence: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut open: Option<usize> = None;
    let mut depth = 0usize;
    for (index, character) in sentence.char_indices() {
        match character {
            '「' | '『' => {
                if depth == 0 {
                    open = Some(index);
                }
                depth += 1;
            }
            '」' | '』' => {
                if depth == 0 {
                    return Vec::new();
                }
                depth -= 1;
                if depth == 0
                    && let Some(start) = open.take()
                {
                    spans.push((start, index + character.len_utf8()));
                }
            }
            _ => {}
        }
    }
    if depth == 0 { spans } else { Vec::new() }
}

impl GeotOutput<'_> {
    fn next_site(&self, within: Range<usize>) -> Option<usize> {
        let geot = self.source[within.clone()].find('것').map(|found| within.start + found);
        let after_genitive = self
            .spoken_genitive
            .iter()
            .filter_map(|&end| self.word_after_gap(end))
            .filter(|word_at| within.contains(word_at));
        geot.into_iter().chain(after_genitive).min()
    }

    fn word_after_gap(&self, end: usize) -> Option<usize> {
        let rest = self.source.get(end..)?;
        let word = rest.trim_start();
        (!word.is_empty() && word.len() < rest.len()).then(|| self.source.len() - word.len())
    }

    fn push_sentence(
        &mut self,
        sentence: &str,
        at: usize,
        casual: bool,
        polite: PoliteStyle,
        written_line: bool,
    ) {
        let unpacks = |text: &str| written_line && ends_with_declarative_word(text);
        let spans = quote_bracket_spans(sentence);
        if spans.is_empty() {
            if !casual && unpacks(sentence) {
                self.result.push_str(sentence);
                return;
            }
            self.push_segment(sentence, at, !casual && ends_with_formal_word(sentence, polite));
            return;
        }
        let mut outer_pieces = Vec::with_capacity(spans.len() + 1);
        let mut cursor = 0;
        for &(start, end) in &spans {
            outer_pieces.push((cursor, &sentence[cursor..start]));
            cursor = end;
        }
        outer_pieces.push((cursor, &sentence[cursor..]));
        let outer_text: String = outer_pieces.iter().map(|&(_, piece)| piece).collect();
        let outer_formal = !casual && ends_with_formal_word(&outer_text, polite);
        let outer_unpacks = !casual && unpacks(&outer_text);
        for (&(piece_at, piece), &(start, end)) in outer_pieces.iter().zip(&spans) {
            self.push_piece_after_quote(piece, at + piece_at, outer_formal, outer_unpacks);
            let inner = &sentence[start..end];
            let inner_formal = ends_with_formal_word(inner, polite);
            self.push_piece(inner, at + start, inner_formal, unpacks(inner));
        }
        let (last_at, last) = outer_pieces[spans.len()];
        self.push_piece_after_quote(last, at + last_at, outer_formal, outer_unpacks);
    }

    fn push_piece_after_quote(&mut self, piece: &str, at: usize, formal: bool, unpack: bool) {
        let contracted = self.source[..at].trim_end_matches(is_closing_quote_or_bracket).ends_with('것')
            && self.result.trim_end_matches(is_closing_quote_or_bracket).ends_with('거');
        let josa_end = piece.find(|character: char| !is_hangul_syllable(character)).unwrap_or(piece.len());
        let open_form = JOSA_BY_CODA.iter().find(|(coda, _)| contracted && *coda == &piece[..josa_end]);
        let Some(&(coda, open)) = open_form else {
            return self.push_piece(piece, at, formal, unpack);
        };
        let edit = WordEdit { at: 0, removed: coda.len(), inserted: open };
        self.push_edited(coda, at, &edit, Producer::GeotPair);
        self.push_piece(&piece[coda.len()..], at + coda.len(), formal, unpack);
    }

    fn push_piece(&mut self, piece: &str, at: usize, formal: bool, unpack: bool) {
        if unpack {
            self.result.push_str(piece);
        } else {
            self.push_segment(piece, at, formal);
        }
    }

    fn push_segment(&mut self, sentence: &str, at: usize, formal: bool) {
        let end = at + sentence.len();
        let mut copied = at;
        while let Some(site) = self.next_site(copied..end) {
            let word_at = self.source[copied..site]
                .rfind(|character: char| character.is_whitespace() || is_touching_mark(character))
                .map_or(copied, |space| self.source.ceil_char_boundary(copied + space + 1));
            self.result.push_str(&self.source[copied..word_at]);
            let (word, gap, after) = split_first_word(&self.source[word_at..end]);
            copied = word_at + word.len() + gap.len();
            if heads_spoken_geot(word, formal) {
                self.drop_possessor_genitive(word_at);
            }
            if !formal && !after.is_empty() {
                let (next_word, next_gap, after_next) = split_first_word(after);
                if let Some((first, second)) = contract_geot_comma_pair(word, next_word) {
                    let next_at = copied;
                    self.push_edited(word, word_at, &first, Producer::GeotPair);
                    self.result.push_str(gap);
                    self.push_edited(next_word, next_at, &second, Producer::GeotPair);
                    self.result.push_str(next_gap);
                    copied = end - after_next.len();
                    continue;
                }
            }
            self.push_word(word, word_at, formal);
            self.result.push_str(gap);
        }
        self.result.push_str(&self.source[copied..end]);
    }

    fn push_edited(&mut self, word: &str, word_at: usize, edit: &WordEdit, producer: Producer) {
        self.result.push_str(&word[..edit.at]);
        self.result.push_str(edit.inserted);
        self.result.push_str(&word[edit.at + edit.removed..]);
        self.sink.report(producer, word_at + edit.at, edit.removed, edit.inserted);
    }

    fn push_word(&mut self, word: &str, at: usize, formal: bool) {
        let (body_start, body_end) = alphanumeric_body_range(word);
        let body = &word[body_start..body_end];
        let (determiner, stem) = GEOT_DETERMINERS
            .iter()
            .find_map(|prefix| body.strip_prefix(prefix).map(|stem| (*prefix, stem)))
            .filter(|(_, stem)| stem.starts_with('것'))
            .unwrap_or(("", body));
        let Some(contracted) = contracted_geot(stem, !determiner.is_empty(), formal) else {
            return self.result.push_str(word);
        };
        let at_stem = body_start + determiner.len();
        let edit = WordEdit { at: at_stem, removed: stem.len(), inserted: contracted };
        self.push_edited(word, at, &edit, Producer::GeotWord);
    }

    fn drop_possessor_genitive(&mut self, word_at: usize) {
        let gap = self.source[..word_at].len() - self.source[..word_at].trim_end().len();
        let possessor_end = word_at - gap;
        let genitive = GENITIVE_JOSA;
        if gap == 0
            || !self.spoken_genitive.contains(&possessor_end)
            || !self.result[..self.result.len() - gap].ends_with(genitive)
        {
            return;
        }
        let at = self.result.len() - gap - genitive.len();
        self.result.replace_range(at..at + genitive.len(), "");
        self.sink.report(Producer::GeotWord, possessor_end - genitive.len(), genitive.len(), "");
    }
}

fn heads_spoken_geot(word: &str, formal: bool) -> bool {
    let (body_start, body_end) = alphanumeric_body_range(word);
    let body = &word[body_start..body_end];
    body.starts_with(SPOKEN_GEOT_HEADS) || contracted_geot(body, false, formal).is_some()
}

fn contracted_geot(stem: &str, determined: bool, formal: bool) -> Option<&'static str> {
    Some(match stem {
        "것입니다" => "겁니다",
        "것입니까" => "겁니까",
        "것이었습니다" => "거였습니다",
        _ if formal => return None,
        "것은" => "건",
        "것이" => "게",
        "것을" => "걸",
        "것으로" => "걸로",
        "것이야" => "거야",
        "것이에요" => "거예요",
        "것이죠" => "거죠",
        "것이지" => "거지",
        "것이지만" => "거지만",
        "것이잖아" => "거잖아",
        "것이잖아요" => "거잖아요",
        "것이니까" => "거니까",
        "것이라고" => "거라고",
        "것이래" => "거래",
        "것이래요" => "거래요",
        "것이었어" => "거였어",
        "것이었구나" => "거였구나",
        "것이었어요" => "거였어요",
        "것이네" => "거네",
        "것이네요" => "거네요",
        "것이구나" => "거구나",
        "것일까" => "걸까",
        "것인가" => "건가",
        "것인지" => "건지",
        "것이라면" => "거라면",
        "것이랑" => "거랑",
        "것이랑은" => "거랑은",
        "것" if determined => "거",
        "것하고" if determined => "거하고",
        "것말고" if determined => "거말고",
        "것부터" if determined => "거부터",
        _ => return None,
    })
}

fn is_touching_mark(character: char) -> bool {
    (!character.is_ascii() || matches!(character, '/' | '~' | '^'))
        && !character.is_alphanumeric()
        && !character.is_whitespace()
        && !is_closing_quote_or_bracket(character)
        && !is_opening_punctuation(character.encode_utf8(&mut [0; 4]))
}

fn split_first_word(rest: &str) -> (&str, &str, &str) {
    let spaced_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let word_end = rest[..spaced_end]
        .find(is_touching_mark)
        .filter(|&mark| rest[..mark].contains(char::is_alphanumeric))
        .map_or(spaced_end, |mark| {
            rest[mark..spaced_end]
                .find(char::is_alphanumeric)
                .map_or(spaced_end, |next| mark + next)
        });
    let gap = rest[word_end..]
        .find(|character: char| !character.is_whitespace())
        .map_or(rest.len(), |offset| word_end + offset);
    (&rest[..word_end], &rest[word_end..gap], &rest[gap..])
}

fn contract_geot_comma_pair(word: &str, next: &str) -> Option<(WordEdit, WordEdit)> {
    let (start, end) = alphanumeric_body_range(word);
    let (body, tail) = (&word[start..end], &word[end..]);
    let (determiner, stem) = GEOT_DETERMINERS
        .iter()
        .find_map(|prefix| body.strip_prefix(prefix).map(|stem| (*prefix, stem)))
        .filter(|(_, stem)| *stem == "것")
        .unwrap_or(("", body));
    if stem != "것" || !tail.starts_with(',') {
        return None;
    }
    let (next_start, next_end) = alphanumeric_body_range(next);
    let next_body = &next[next_start..next_end];
    let contracted = match next_body {
        "이야" => "야",
        "이죠" => "죠",
        "이에요" => "예요",
        "이지" => "지",
        "이지만" => "지만",
        "이네" => "네",
        "이네요" => "네요",
        "이잖아" => "잖아",
        "이잖아요" => "잖아요",
        "이구나" => "구나",
        "이었구나" => "였구나",
        "이었어" => "였어",
        "이었어요" => "였어요",
        "이니까" => "니까",
        "이라고" => "라고",
        _ => return None,
    };
    Some((
        WordEdit { at: start + determiner.len(), removed: stem.len(), inserted: "거" },
        WordEdit { at: next_start, removed: next_body.len(), inserted: contracted },
    ))
}

fn alphanumeric_body_range(word: &str) -> (usize, usize) {
    let body_start = word.find(char::is_alphanumeric).unwrap_or(word.len());
    let body_end = word
        .char_indices()
        .rev()
        .find(|(_, character)| character.is_alphanumeric())
        .map_or(body_start, |(index, character)| index + character.len_utf8());
    (body_start, body_end)
}
