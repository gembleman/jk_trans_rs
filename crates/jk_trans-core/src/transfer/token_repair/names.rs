use crate::transfer::stutter::is_boundary_token;
use jk_trans_text::kanji_char::is_unified_kanji;
use crate::token::{CType, joined_surface, pos};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::kana_names::is_possible_name;
use crate::semantic_class::{self, SemClass};
use crate::noun_class::{NounClass, token_noun_classes};
use crate::transfer::grammar::nominal_chain::{
    NAME_RUN_MAX_TOKENS, is_letter_name_piece, is_name_honorific, is_suffix_name_before_honorific,
    names_a_body, sino_name_reading,
};
use crate::transfer::rewrite_table::CommonList;
use jk_trans_text::kana_char::{hiragana_to_katakana, is_katakana_spelling};

const KANA_RUN_MAX_CHARS: usize = 8;
const TRANSCRIBED_SYLLABLE_MAX_CHARS: usize = 3;
const GIVEN_NAME_CHARS: std::ops::RangeInclusive<usize> = 2..=4;

fn is_pet_name_suffix(word: &str) -> bool {
    CommonList::PetNameSuffixes.contains(word)
}

fn is_person_honorific_word(word: &str) -> bool {
    !is_pet_name_suffix(word)
}

fn is_honorific_word(word: &str) -> bool {
    CommonList::PersonHonorificSuffixes.contains(word)
        || CommonList::HonorificTitleSuffixes.contains(word)
        || is_pet_name_suffix(word)
}

fn is_function_word_run_before_noun_honorific(run: &[Token], honorific: &Token) -> bool {
    honorific.is(pos::NOUN)
        && (run[run.len() - 1].is(pos::PARTICLE)
            || run.iter().any(|t| {
                t.is(pos::ADVERB) || t.is(pos::INTERJECTION) || t.is(pos::CONJUNCTION)
            }))
}

fn without_long_mark(surface: &str) -> std::borrow::Cow<'_, str> {
    if surface.contains('ー') {
        std::borrow::Cow::Owned(surface.chars().filter(|&c| c != 'ー').collect())
    } else {
        std::borrow::Cow::Borrowed(surface)
    }
}

pub(super) fn is_given_name_honorific(token: &Token) -> bool {
    (token.is(pos::SUFFIX) && is_honorific_word(&without_long_mark(&token.surface))) || token.surface.as_ref() == "センパイ"
}

fn cannot_precede_honorific(token: &Token) -> bool {
    token.is(pos::PREFIX)
        || (token.is(pos::VERB)
            && (token.form.is(JaForm::Continuative) || token.form.is(JaForm::Stem)))
        || (token.is(pos::ADJECTIVE) && token.form.is(JaForm::Stem))
}

fn is_common_kana_noun_before_honorific(surface: &str) -> bool {
    surface.starts_with('お')
        || surface.starts_with('ご')
        || surface.ends_with('っ')
        || semantic_class::has(surface, SemClass::RepairKanaCommonNounExact)
        || semantic_class::ends_with_class(surface, SemClass::RepairKinKanaSuffix)
}

fn is_kana_name_token(token: &Token) -> bool {
    token.surface.chars().all(|c| matches!(c, 'ぁ'..='ゖ' | 'ー')) && token.surface.chars().any(|c| c != 'ー')
}

struct KanaNameRun {
    start: usize,
    vocative: bool,
}

fn kana_name_run(tokens: &SlottedTokens, document: &NormalizedDocument, honorific: usize) -> Option<KanaNameRun> {
    let mut start = honorific;
    let mut chars = 0;
    while start > 0 && is_kana_name_token(&tokens[start - 1]) && !tokens.gap_before(document, start) {
        chars += tokens[start - 1].surface.chars().count();
        start -= 1;
        if chars > KANA_RUN_MAX_CHARS {
            break;
        }
    }
    if start == honorific || chars > KANA_RUN_MAX_CHARS {
        return None;
    }
    let mut vocative = false;
    while honorific - start > 1
        && semantic_class::has_sym(tokens[start].surface.sym(), SemClass::RepairVocativeSurface)
    {
        chars -= tokens[start].surface.chars().count();
        start += 1;
        vocative = true;
    }
    GIVEN_NAME_CHARS.contains(&chars).then_some(KanaNameRun { start, vocative })
}

fn is_cut_given_name(run: &[Token], honorific: &str) -> bool {
    let [head, rest @ ..] = run else { return false };
    !rest.is_empty()
        && head.surface.chars().count() == 1
        && !run.iter().any(|piece| piece.is(pos::PARTICLE))
        && !head.is(pos::AUX_VERB)
        && matches!(honorific, "ちゃん" | "くん" | "さん")
        && !joined_surface(run).contains(honorific)
}

fn rejects_kana_name_run(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    honorific: usize,
    run: &KanaNameRun,
) -> bool {
    let start = run.start;
    let boundary_ok = run.vocative
        || start == 0
        || tokens.gap_before(document, start)
        || is_boundary_token(&tokens[start - 1])
        || (tokens[start - 1].is(pos::NOUN) && !is_kana_name_token(&tokens[start - 1]));
    let run = &tokens[start..honorific];
    let named_already = run.iter().any(|t| t.is(pos::NOUN_PROPER_PERSON) || t.mark.kana_name);
    let honorific_surface: String =
        tokens[honorific].surface.chars().filter(|&c| c != 'ー').collect();
    let stem_tail = cannot_precede_honorific(&run[run.len() - 1])
        && is_person_honorific_word(&honorific_surface);
    let checked = if stem_tail { &run[..run.len() - 1] } else { run };
    let bad_pos = !is_cut_given_name(run, &honorific_surface) && checked.iter().any(|t| {
        t.is(pos::VERB) || t.is(pos::ADJECTIVE) || t.is(pos::AUX_VERB) || t.is(pos::PRONOUN) || t.is(pos::PREFIX) || t.is(pos::SUFFIX)
    });
    let joined = joined_surface(run);
    let honorific_prefix = run.iter().any(|t| t.surface.starts_with(['お', 'ご']));
    let common_tail = (0..run.len()).any(|k| {
        let tail = joined_surface(&run[k..]);
        is_common_kana_noun_before_honorific(&tail)
    });
    !boundary_ok
        || common_tail
        || run[run.len() - 1].is(pos::CASE_PARTICLE)
        || is_function_word_run_before_noun_honorific(run, &tokens[honorific])
        || run.iter().all(|t| t.is(pos::NOUN_COMMON))
        || run.iter().any(|t| t.is(pos::NOUN_NUMERAL))
        || (run.len() == 1 && (run[0].is(pos::ADJECTIVAL_NOUN) || run[0].is(pos::ADVERB)))
        || joined.starts_with("ありがと")
        || named_already
        || bad_pos
        || honorific_prefix
        || (run[0].is(pos::PARTICLE) && !stem_tail)
        || (run.len() == 1 && (run[0].is(pos::NOUN_COMMON) || run[0].is(pos::ADNOMINAL)))
        || matches!(tokens[honorific].surface.as_ref(), "君")
        || is_common_kana_noun_before_honorific(&joined)
}

fn merge_kana_name_run(tokens: &mut SlottedTokens, start: usize, honorific: usize, relabel: bool) {
    let joined: String = joined_surface(&tokens[start..honorific]).into_owned();
    let katakana: String = joined.chars().map(hiragana_to_katakana).collect();
    for blank in start..honorific - 1 {
        tokens.vacate_into(blank, honorific - 1);
    }
    let name = &mut tokens[honorific - 1];
    name.surface = joined.as_str().into();
    name.pos = pos!("名詞-固有名詞-人名-名");
    name.lemma = katakana.as_str().into();
    name.kana = katakana.as_str().into();
    name.conjugation_type = CType::EMPTY;
    name.form = CForm::EMPTY;
    name.mark.kana_name = true;
    if relabel {
        let suffix = &mut tokens[honorific];
        suffix.pos = pos!("接尾辞-名詞的-一般");
        suffix.lemma = if suffix.surface.as_ref() == "くん" { "君".into() } else { "ちゃん".into() };
    }
    if let Some(particle) = tokens.get_mut(honorific + 1)
        && particle.is(pos::PARTICLE)
        && !particle.is(pos::CASE_PARTICLE)
        && semantic_class::has_sym(particle.surface.sym(), SemClass::RepairNameParticleSurface)
    {
        particle.pos = pos!("助詞-格助詞");
    }
}

fn retag_kana_name_before_honorific(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for honorific in 1..tokens.len() {
        let token = &tokens[honorific];
        let after_ok = tokens
            .get(honorific + 1)
            .is_none_or(|next| next.is(pos::SUPPLEMENTARY_SYMBOL) || next.is(pos::PARTICLE) || next.is_slot());
        let relabel = !token.is(pos::NOUN)
            && after_ok
            && semantic_class::has_sym(token.surface.sym(), SemClass::RepairKunChanSurface);
        if !(is_given_name_honorific(token) || relabel) || tokens.gap_before(document, honorific) {
            continue;
        }
        let Some(run) = kana_name_run(tokens, document, honorific) else {
            continue;
        };
        if rejects_kana_name_run(tokens, document, honorific, &run) {
            continue;
        }
        merge_kana_name_run(tokens, run.start, honorific, relabel);
    }
}

fn retag_kanji_kun_n(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for index in 1..tokens.len().saturating_sub(1) {
        let head = &tokens[index];
        let mut chars = head.surface.chars();
        let is_kun = matches!((chars.next(), chars.next(), chars.next()), (Some(k), Some('く'), None) if is_unified_kanji(k));
        let (n, after) = (&tokens[index + 1], tokens.get(index + 2));
        if !head.is(pos::ADVERB)
            || !is_kun
            || n.surface.as_ref() != "ん"
            || tokens.gap_before(document, index + 1)
            || !(is_boundary_token(&tokens[index - 1]) || tokens[index - 1].is(pos::INTERJECTION))
            || !after.is_none_or(|a| a.is(pos::SUPPLEMENTARY_SYMBOL) || a.is(pos::PARTICLE) || a.is_slot())
        {
            continue;
        }
        let kanji: String = head.surface.chars().take(1).collect();
        let noun = &mut tokens[index];
        noun.surface = kanji.as_str().into();
        noun.lemma = kanji.as_str().into();
        noun.pos = pos!("名詞-普通名詞-一般");
        let suffix = &mut tokens[index + 1];
        suffix.surface = "くん".into();
        suffix.lemma = "君".into();
        suffix.pos = pos!("接尾辞-名詞的-一般");
    }
}

fn is_misparsed_name_piece(token: &Token) -> bool {
    token.is(pos::VERB) || token.is(pos::ADJECTIVE)
}

fn suffix_name_run_start(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    honorific: usize,
) -> Option<usize> {
    (1..=NAME_RUN_MAX_TOKENS.min(honorific)).map(|len| honorific - len).find(|&start| {
        let run = &tokens[start..honorific];
        run.iter().any(is_misparsed_name_piece)
            && !run.iter().any(is_boundary_token)
            && tokens.view(document).run_is_joined(start..honorific + 1)
            && is_suffix_name_before_honorific(&joined_surface(run), &tokens[honorific])
            && !(start > 0
                && tokens[start - 1].is(pos::NOUN)
                && !tokens[start - 1].is(pos::NOUN_PROPER_PERSON_SURNAME))
    })
}

fn merge_suffix_name_run(tokens: &mut SlottedTokens, start: usize, honorific: usize) {
    let joined: String = joined_surface(&tokens[start..honorific]).into_owned();
    for blank in start..honorific - 1 {
        tokens.vacate_into(blank, honorific - 1);
    }
    let name = &mut tokens[honorific - 1];
    name.surface = joined.as_str().into();
    name.lemma = joined.as_str().into();
    name.pos = pos!("名詞-固有名詞-人名-名");
    name.conjugation_type = CType::EMPTY;
    name.form = CForm::EMPTY;
}

fn retag_suffix_name_before_honorific(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for honorific in 1..tokens.len() {
        if !is_name_honorific(&tokens[honorific]) || tokens.gap_before(document, honorific) {
            continue;
        }
        if let Some(start) = suffix_name_run_start(tokens, document, honorific) {
            merge_suffix_name_run(tokens, start, honorific);
        }
    }
}

fn is_body_tail(token: &Token) -> bool {
    token_noun_classes(token).contains(&NounClass::Org)
        || semantic_class::has_any_sym(
            token.surface.sym(),
            &[SemClass::DeOrgSuffix, SemClass::DeEventSuffix],
        )
}

fn continues_spelling(token: &Token) -> bool {
    token.is(pos::PREFIX)
        || token.surface.chars().next_back().is_some_and(|last| {
            is_unified_kanji(last) || last == '々' || is_katakana_spelling(last.encode_utf8(&mut [0; 4]))
        })
}

fn is_name_split_in_letters(pieces: &[Token]) -> bool {
    let is_one_letter = |token: &Token| token.surface.chars().count() == 1;
    matches!(
        pieces,
        [given, suffix]
            if given.is(pos::NOUN_PROPER_PERSON) && is_one_letter(given)
                && suffix.is(pos::SUFFIX) && is_one_letter(suffix)
    )
}

fn body_name_start(
    tokens: &SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
    tail: usize,
) -> Option<usize> {
    let pieces = tokens[..tail].iter().rev().take(NAME_RUN_MAX_TOKENS);
    let start = tail - pieces.take_while(|token| is_letter_name_piece(token)).count();
    let is_whole = !start.checked_sub(1).is_some_and(|before| continues_spelling(&tokens[before]));
    if tail - start < 2 || !is_whole || !tokens.view(document).run_is_joined(start..tail + 1) {
        return None;
    }
    let with_tail = joined_surface(&tokens[start..tail + 1]);
    let is_whole_word = dictionary.lookup_gap(&with_tail, &tokens[tail].pos).is_some();
    let is_bare_letter = tokens[tail].is(pos::NOUN) && tokens[tail].surface.chars().count() == 1;
    let is_stray_letter = is_bare_letter && !is_name_split_in_letters(&tokens[start..tail]);
    if is_whole_word || is_stray_letter || tokens[start].is(pos::PREFIX) {
        return None;
    }
    let longer_tail = joined_surface(&tokens[tail - 1..tail + 1]);
    let tail_takes_piece = dictionary.has_word(&longer_tail) || dictionary.has_compound_key(&longer_tail);
    (!tail_takes_piece && !dictionary.has_compound_key(&with_tail) && names_a_body(dictionary, &tokens[start..tail]))
        .then_some(start)
}

fn retag_body_name(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    for tail in 2..tokens.len() {
        if !is_body_tail(&tokens[tail]) {
            continue;
        }
        let Some(start) = body_name_start(tokens, document, dictionary, tail) else { continue };
        let joined: String = joined_surface(&tokens[start..tail]).into_owned();
        if sino_name_reading(&joined).is_none() {
            continue;
        }
        merge_suffix_name_run(tokens, start, tail);
        let name = &mut tokens[tail - 1];
        name.pos = pos!("名詞-固有名詞-一般");
        name.mark.body_name = true;
    }
}

fn retag_verbal_noun_read_as_name(tokens: &mut SlottedTokens, document: &NormalizedDocument) {
    for honorific in 1..tokens.len().saturating_sub(1) {
        let (name, tail) = (&tokens[honorific - 1], &tokens[honorific]);
        let read_as_name = name.is(pos::NOUN_PROPER_PERSON)
            && tail.is(pos::SUFFIX)
            && is_possible_name(&name.surface, &tail.surface);
        if read_as_name
            && tokens[honorific + 1].is_suru_verb()
            && tokens.view(document).run_is_joined(honorific - 1..honorific + 2)
        {
            tokens[honorific].pos = pos!("名詞-普通名詞-サ変可能");
        }
    }
}

fn is_middle_dot(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "·" | "・")
}

fn is_transcribed_syllable(token: &Token) -> bool {
    is_katakana_spelling(&token.surface)
        && token.surface.chars().count() <= TRANSCRIBED_SYLLABLE_MAX_CHARS
}

fn dotted_chain_end(tokens: &SlottedTokens, document: &NormalizedDocument, start: usize) -> usize {
    let mut end = start + 1;
    while end + 1 < tokens.len()
        && is_middle_dot(&tokens[end])
        && is_transcribed_syllable(&tokens[end + 1])
        && !tokens.gap_before(document, end)
        && !tokens.gap_before(document, end + 1)
    {
        end += 2;
    }
    end
}

fn continues_chain(tokens: &SlottedTokens, document: &NormalizedDocument, outside: usize, edge: usize) -> bool {
    tokens.get(outside).is_some_and(|token| {
        is_middle_dot(token) || is_katakana_spelling(&token.surface)
    }) && !tokens.gap_before(document, edge)
}

fn kanji_word_chars(tokens: &SlottedTokens, end: usize) -> usize {
    (0..end)
        .rev()
        .map(|index| tokens[index].surface.as_ref())
        .take_while(|surface| surface.chars().all(is_unified_kanji))
        .map(|surface| surface.chars().count())
        .sum()
}

fn is_listed_name(token: &Token, dictionary: &Dictionary) -> bool {
    token.is(pos::NOUN_PROPER)
        && (token.lemma.as_str() != token.lemma_untagged()
            || dictionary.has_compound_key(&token.surface))
}

fn spells_bracketed_kanji_word(tokens: &SlottedTokens, chain: std::ops::Range<usize>) -> bool {
    let bracketed = chain.start >= 2
        && tokens[chain.start - 1].is(pos::BRACKET_OPEN)
        && tokens.get(chain.end).is_some_and(|token| token.is(pos::BRACKET_CLOSE));
    let mut syllables = chain.clone().step_by(2).map(|index| &tokens[index]);
    bracketed
        && kanji_word_chars(tokens, chain.start - 1) == syllables.len()
        && !syllables.all(|token| token.is(pos::NOUN_COMMON))
}

fn retag_dotted_transcription(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    let mut start = 0;
    while start < tokens.len() {
        if !is_transcribed_syllable(&tokens[start]) {
            start += 1;
            continue;
        }
        let end = dotted_chain_end(tokens, document, start);
        let whole = !start.checked_sub(1).is_some_and(|outside| continues_chain(tokens, document, outside, start))
            && !continues_chain(tokens, document, end, end);
        if whole && end > start + 1 && spells_bracketed_kanji_word(tokens, start..end) {
            for index in (start..end).step_by(2) {
                if !is_listed_name(&tokens[index], dictionary) {
                    transcribe_syllable(&mut tokens[index]);
                }
            }
        }
        start = end;
    }
}

fn transcribe_syllable(token: &mut Token) {
    let katakana: String = token.surface.as_ref().into();
    token.pos = pos!("名詞-固有名詞-人名-名");
    token.lemma = katakana.as_str().into();
    token.kana = katakana.as_str().into();
    token.pron = katakana.as_str().into();
    token.conjugation_type = CType::EMPTY;
    token.form = CForm::EMPTY;
    token.mark.kana_name = true;
}

pub fn retag_kana_name_runs(
    tokens: &mut SlottedTokens,
    document: &NormalizedDocument,
    dictionary: &Dictionary,
) {
    retag_verbal_noun_read_as_name(tokens, document);
    retag_dotted_transcription(tokens, document, dictionary);
    retag_kana_name_before_honorific(tokens, document);
    retag_suffix_name_before_honorific(tokens, document);
    retag_kanji_kun_n(tokens, document);
    retag_body_name(tokens, document, dictionary);
}
