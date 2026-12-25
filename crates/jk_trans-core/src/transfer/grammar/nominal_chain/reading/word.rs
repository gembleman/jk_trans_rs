use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use jk_trans_text::kanji_char::is_unified_kanji;
use super::*;
use crate::katakana_spellings;

fn predicate_gloss(token: &Token, entry: &EntryRef<'_>) -> Option<PredKind> {
    if !entry.shape.has(GlossShape::PREDICATE) {
        return None;
    }
    if token.is(pos::ADJECTIVAL_NOUN_LIKE) || token.is(pos::ADJECTIVE) {
        Some(PredKind::Descriptive)
    } else if token.is(pos::VERB) {
        Some(PredKind::Action)
    } else {
        entry.kind
    }
}

fn dictionary_word(
    token: &Token,
    entry: EntryRef<'_>,
    rule_id: &'static str,
    via: LexVia,
) -> NominalWord {
    let tight = is_ascii_graphic_run(&token.surface);
    NominalWord {
        korean: dictionary_korean(token, entry.korean),
        spaced: entry.spaced,
        rule_id,
        kind: WordKind::Dictionary,
        tight_start: tight,
        tight_end: tight,
        adnominal_gloss: entry.ko.adnominal,
        adverbial_gloss: entry.ko.adverbial_noun,
        adverb_gloss: entry.ko.adverb,
        predicate_gloss: predicate_gloss(token, &entry),
        ..Default::default()
    }
    .with_source(token.lemma.clone(), via)
    .with_row(&entry, None)
}

type TokenReader = fn(&Token) -> Option<String>;
type DictionaryReader = fn(&Dictionary, &Token) -> Option<String>;

#[derive(Clone, Copy)]
enum Reader {
    OfToken(TokenReader),
    OfDictionary(DictionaryReader),
}

struct ReadRow {
    reader: Reader,
    rule_id: &'static str,
    kind: WordKind,
}

impl ReadRow {
    const fn token(reader: TokenReader, rule_id: &'static str, kind: WordKind) -> Self {
        Self { reader: Reader::OfToken(reader), rule_id, kind }
    }

    const fn dictionary(
        reader: DictionaryReader,
        rule_id: &'static str,
        kind: WordKind,
    ) -> Self {
        Self { reader: Reader::OfDictionary(reader), rule_id, kind }
    }

    fn read(&self, dictionary: &Dictionary, token: &Token) -> Option<NominalWord> {
        let korean = match self.reader {
            Reader::OfToken(read) => read(token),
            Reader::OfDictionary(read) => read(dictionary, token),
        }?;
        Some(NominalWord::plain(korean, self.rule_id).with_kind(self.kind))
    }
}

fn first_reading(
    rows: &[ReadRow],
    dictionary: &Dictionary,
    token: &Token,
) -> Option<NominalWord> {
    rows.iter().find_map(|row| row.read(dictionary, token))
}

fn unlisted_person_sino_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    let is_unlisted_person = token.is(pos::NOUN_PROPER_PERSON_GENERAL)
        && dictionary.lookup(&token.surface, &token.pos).is_none()
        && dictionary.phrase(&token.surface).is_none();
    if !is_unlisted_person {
        return None;
    }
    chinese_name_sino(token)
}

fn kana_name_reading(token: &Token) -> Option<String> {
    if !token.mark.kana_name {
        return None;
    }
    katakana_spellings::reference_form(&token.surface)
        .or_else(|| katakana_spellings::name_only_form(&token.surface))
        .map(str::to_owned)
        .or_else(|| crate::kana::transliterate_name(&token.surface, &token.pron))
}

fn interjection_wet_sound_reading(token: &Token) -> Option<String> {
    if !token.is(pos::INTERJECTION) {
        return None;
    }
    crate::kana::wet_sound(&token.surface)
}

fn renyou_derived_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    let (prefix, stem) = renyou_derived_verb(dictionary, token)?;
    Some(format!("{prefix}{}", stem.attach("기")))
}

fn retagged_renyou_derived_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    if token.mark.retag != Some(crate::token::RetagMark::RenyouNoun) {
        return None;
    }
    renyou_derived_reading(dictionary, token)
}

fn kana_pos_split_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    if !is_kana_transliteration_pos(token) {
        return None;
    }
    split_unregistered_katakana(dictionary, token)
}

fn kana_pos_reading(token: &Token) -> Option<String> {
    if !is_kana_transliteration_pos(token) {
        return None;
    }
    unknown_kana_reading(token, KanaSpelling::of(token))
}

const LEADING_READINGS: &[ReadRow] = &[
    ReadRow::dictionary(kanon_reading, "lex.table_name_kanon", WordKind::Plain),
    ReadRow::dictionary(unlisted_person_sino_reading, "lex.person_name_reading", WordKind::Plain),
    ReadRow::token(kana_name_reading, RULE_KANA_TRANSLITERATE, WordKind::KanaTransliterate),
    ReadRow::token(interjection_wet_sound_reading, "lex.onomatopoeia_lick", WordKind::Plain),
    ReadRow::dictionary(tari_adverb_reading, "lex.tari_adverb", WordKind::Plain),
];

const UNREGISTERED_READINGS: &[ReadRow] = &[
    ReadRow::dictionary(retagged_renyou_derived_reading, "lex.renyou_derived", WordKind::Plain),
    ReadRow::dictionary(kana_pos_split_reading, "lex.katakana_split", WordKind::Plain),
    ReadRow::token(kana_pos_reading, RULE_KANA_TRANSLITERATE, WordKind::KanaTransliterate),
    ReadRow::token(place_name_reading, "lex.place_reading", WordKind::Plain),
    ReadRow::token(table_name_reading, "lex.table_name_reading", WordKind::Plain),
    ReadRow::dictionary(iteration_plural_reading, "lex.iteration_plural", WordKind::Plain),
    ReadRow::token(sino_fallback_reading, "lex.sino_fallback", WordKind::SinoFallback),
    ReadRow::dictionary(renyou_derived_reading, "lex.renyou_derived", WordKind::Plain),
];

pub fn default_word(dictionary: &Dictionary, token: &Token) -> NominalWord {
    let mut word = read_word(dictionary, token);
    word.trace_read_from(std::slice::from_ref(token));
    word
}

fn read_word(dictionary: &Dictionary, token: &Token) -> NominalWord {
    let tight = is_ascii_graphic_run(&token.surface);
    if let Some(word) = first_reading(LEADING_READINGS, dictionary, token) {
        return word;
    }
    match realize_content_word(dictionary, token) {
        Some(entry) => {
            let is_shaped_root = crate::transfer::bunsetsu::is_kana_ippai_noun(token)
                && crate::transfer::lexicon::kana_ippai_root_entry(dictionary, token).is_some();
            let via = if is_shaped_root {
                LexVia::ShapedRoot
            } else {
                LexVia::Dictionary
            };
            dictionary_word(token, entry, "lex.word", via)
        }
        None => unregistered_word(dictionary, token, tight),
    }
}

fn unregistered_word(dictionary: &Dictionary, token: &Token, tight: bool) -> NominalWord {
    let gap = lookup_gap_word(dictionary, token);
    let gap_reads_name =
        gap.as_ref().is_some_and(|entry| is_sino_name_gap(token, entry.korean));
    if !gap_reads_name && let Some(korean) = kanji_person_name_reading(token) {
        return NominalWord::plain(korean, "lex.person_name_reading");
    }
    if let Some(entry) = gap {
        return dictionary_word(token, entry, "lex.gap", LexVia::Dictionary);
    }
    if let Some(word) = first_reading(UNREGISTERED_READINGS, dictionary, token) {
        return word;
    }
    NominalWord {
        korean: token.surface.to_string(),
        rule_id: "lex.unknown",
        kind: WordKind::Unknown,
        unknown: !tight,
        tight_start: tight,
        tight_end: tight,
        ..Default::default()
    }
}

const ADJECTIVAL_STEM_ENDING: &str = "하다";
const ADVERBIAL_ENDING: &str = "히";
const ADNOMINAL_ENDING: &str = "한";
const TARI_ADVERB_LEMMA_TAG: &str = "_タリ";

fn tari_adverb_reading(dictionary: &Dictionary, token: &Token) -> Option<String> {
    let stem = token.lemma.as_str().strip_suffix(TARI_ADVERB_LEMMA_TAG)?;
    let is_adnominal = token.is(pos::ADNOMINAL);
    if !(token.is(pos::ADVERB) || is_adnominal)
        || stem.is_empty()
        || !stem.chars().all(is_unified_kanji_or_repeat_mark)
    {
        return None;
    }
    if !is_adnominal && let Some(adverb) = dictionary.lookup_typed(stem, "副詞") {
        return Some(adverb.korean.to_owned());
    }
    let root = ShapedAdjective::of_tari_head(dictionary, token)
        .and_then(|adjective| {
            adjective.korean.strip_suffix(ADJECTIVAL_STEM_ENDING).map(str::to_owned)
        })
        .or_else(|| dictionary.lookup(stem, "名詞").map(|entry| entry.korean.to_owned()))
        .or_else(|| sino_word_reading(stem))?;
    let ending = if is_adnominal { ADNOMINAL_ENDING } else { ADVERBIAL_ENDING };
    Some(format!("{root}{ending}"))
}

pub fn renyou_derived_verb(
    dictionary: &Dictionary,
    token: &Token,
) -> Option<(&'static str, Stem)> {
    if !(token.is(pos::NOUN_COMMON) || token.is(pos::SUFFIX_NOMINAL)) {
        return None;
    }
    let retagged_renyou_verb = token.mark.retag == Some(crate::token::RetagMark::RenyouNoun);
    let mut spellings = [token.lemma_base(), token.surface.as_ref()];
    if retagged_renyou_verb {
        spellings.reverse();
    }
    for form in spellings {
        if form.chars().any(|c| !(is_unified_kanji(c) || ('\u{3041}'..='\u{3096}').contains(&c)))
            || (!retagged_renyou_verb
                && (form.chars().count() < 2 || !form.chars().any(is_unified_kanji)))
            || form.is_empty()
        {
            continue;
        }
        if let Some(found) = renyou_derived_verb_form(dictionary, form) {
            return Some(found);
        }
    }
    None
}

fn renyou_derived_verb_form(dictionary: &Dictionary, form: &str) -> Option<(&'static str, Stem)> {
    let lookup = |candidate: &str| -> Option<(String, Stem)> {
        let verb = Token::new(candidate, "動詞-一般", candidate);
        let entry = realize_content_word(dictionary, &verb)?;
        let stem = derived_verb_base_stem(dictionary, &verb)?;
        Some((entry.korean.to_owned(), stem))
    };
    let resolve = |base: &str| -> Option<Stem> {
        let mut hits: Vec<(String, Stem)> = Vec::new();
        let mut chars: Vec<char> = base.chars().collect();
        let last = chars.pop()?;
        let godan = match last {
            'い' => Some('う'),
            'き' => Some('く'),
            'ぎ' => Some('ぐ'),
            'し' => Some('す'),
            'ち' => Some('つ'),
            'に' => Some('ぬ'),
            'び' => Some('ぶ'),
            'み' => Some('む'),
            'り' => Some('る'),
            _ => None,
        };
        let head: String = chars.iter().collect();
        if let Some(ending) = godan
            && let Some(hit) = lookup(&format!("{head}{ending}"))
        {
            hits.push(hit);
        }
        if let Some(hit) = lookup(&format!("{base}る")) {
            hits.push(hit);
        }
        let (first, rest) = hits.split_first()?;
        if rest.iter().any(|(korean, _)| *korean != first.0) {
            return None;
        }
        Some(hits.swap_remove(0).1)
    };
    if semantic_class::has(form, SemClass::ReadingReciprocalAiForm) {
        return None;
    }
    let reciprocal_stem = form.char_indices().find_map(|(at, _)| {
        semantic_class::has(&form[at..], SemClass::ReadingReciprocalAiForm).then_some(&form[..at])
    });
    if let Some(stem_part) = reciprocal_stem
        && stem_part.chars().any(is_unified_kanji)
    {
        if let Some((_, stem)) = lookup(&format!("{stem_part}合う")) {
            return Some(("", stem));
        }
        return resolve(stem_part).map(|stem| ("서로 ", stem));
    }
    resolve(form).map(|stem| ("", stem))
}
