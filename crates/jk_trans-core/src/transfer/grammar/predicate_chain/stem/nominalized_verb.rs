use crate::gloss_predicate;
use crate::hada_verb;
use crate::hangul::{self, jong};
use crate::ja_head;
use crate::kana;
use crate::korean_verb;
use crate::transfer::lexicon::is_kanji_char;
use crate::unidic_verb;
use super::*;

const NATIVE_GOSHU: &str = "和";
const MIXED_GOSHU: &str = "混";
const EOJEOL_SEPARATOR: char = ' ';
const VERB_ENDING: &str = "다";
const SAHEN_ROOT: &str = "하";
const NOMINAL_GI: &str = "기";
const NOMINAL_EUM: &str = "음";
const ADNOMINAL_ENDINGS: [char; 2] = ['은', '는'];
const JAPANESE_VERB_POS: &str = "動詞-一般";
const ICHIDAN_ENDING: &str = "る";
const ADVERBIAL_ENDING: char = '게';
const GENITIVE_PARTICLE: char = '의';
const OBJECT_PARTICLE_AFTER_CODA: char = '을';
const OBJECT_PARTICLE_AFTER_VOWEL: char = '를';

struct Nominalizer {
    stem_of: fn(&str) -> Option<String>,
    softens_final_d: bool,
}

const NOMINALIZERS: [Nominalizer; 3] = [
    Nominalizer { stem_of: stem_before_gi, softens_final_d: false },
    Nominalizer { stem_of: stem_before_eum, softens_final_d: true },
    Nominalizer { stem_of: stem_before_final_mieum, softens_final_d: false },
];

fn stem_before_suffix(nominal: &str, suffix: &str) -> Option<String> {
    let root = nominal.strip_suffix(suffix).filter(|root| !root.is_empty())?;
    Some(root.to_owned())
}

fn stem_before_gi(nominal: &str) -> Option<String> {
    stem_before_suffix(nominal, NOMINAL_GI)
}

fn stem_before_eum(nominal: &str) -> Option<String> {
    stem_before_suffix(nominal, NOMINAL_EUM)
}

fn stem_before_final_mieum(nominal: &str) -> Option<String> {
    let stem_jong = match hangul::last_syllable(nominal)?.jong {
        jong::M => jong::NONE,
        jong::LM => jong::L,
        _ => return None,
    };
    Some(hangul::set_last_jong(nominal, stem_jong))
}

pub fn nominalized_stems(nominal: &str) -> impl Iterator<Item = String> + '_ {
    NOMINALIZERS.iter().filter_map(move |nominalizer| (nominalizer.stem_of)(nominal))
}

fn is_action_verb_stem(stem: &str) -> bool {
    korean_verb::predicate_kind(&format!("{stem}{VERB_ENDING}")) == Some(PredKind::Action)
}

fn is_predicate_stem(stem: &str) -> bool {
    korean_verb::predicate_kind(&format!("{stem}{VERB_ENDING}")).is_some()
}

fn ends_with_nieun(eojeol: &str) -> bool {
    hangul::last_syllable(eojeol).is_some_and(|last| last.jong == jong::N)
}

fn has_final_d_twin(stem: &str) -> bool {
    hangul::last_syllable(stem).is_some_and(|last| last.jong == jong::L)
        && is_action_verb_stem(&hangul::set_last_jong(stem, jong::D))
}

fn is_adnominal_form(eojeol: &str) -> bool {
    if !ends_with_nieun(eojeol) {
        return false;
    }
    let jong_dropped = hangul::set_last_jong(eojeol, jong::NONE);
    let ending_dropped = eojeol.strip_suffix(ADNOMINAL_ENDINGS);
    std::iter::once(jong_dropped.as_str())
        .chain(ending_dropped)
        .any(|stem| !stem.is_empty() && is_predicate_stem(stem))
}

fn is_derived_verb_stem(nominalizer: &Nominalizer, stem: &str) -> bool {
    is_action_verb_stem(stem) && !(nominalizer.softens_final_d && has_final_d_twin(stem))
}

fn derived_verb_stem(nominal: &str) -> Option<String> {
    let (nominalizer, stem) = NOMINALIZERS
        .iter()
        .find_map(|nominalizer| Some((nominalizer, (nominalizer.stem_of)(nominal)?)))?;
    is_derived_verb_stem(nominalizer, &stem).then_some(stem)
}

fn is_continuative_noun(noun: &Token) -> bool {
    ja_head::conj_row_of(&kana::kana_to_hiragana(&noun.kana)).is_some()
}

fn japanese_verb_forms(stem: &str) -> impl Iterator<Item = String> {
    ja_head::dictionary_form_of(stem)
        .into_iter()
        .chain(std::iter::once(format!("{stem}{ICHIDAN_ENDING}")))
}

fn japanese_verb_candidates(spelling: &str) -> impl Iterator<Item = String> {
    spelling
        .char_indices()
        .filter(|&(offset, character)| offset == 0 || is_kanji_char(character))
        .flat_map(move |(offset, _)| japanese_verb_forms(&spelling[offset..]))
}

fn reference_unidic_verb(noun: &Token) -> Option<String> {
    [noun.lemma_base(), noun.surface.as_ref()]
        .into_iter()
        .flat_map(japanese_verb_candidates)
        .find(|candidate| unidic_verb::is_verb(candidate))
}

fn translated_verb_gloss<'dict>(dictionary: &'dict Dictionary, verb: &str) -> Option<&'dict str> {
    dictionary
        .lookup_typed(verb, JAPANESE_VERB_POS)
        .filter(|entry| {
            entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT)
        })
        .map(|entry| entry.korean)
}

fn incorporates_nominal(verb_gloss: &str, nominal: &str) -> bool {
    verb_gloss.replace(EOJEOL_SEPARATOR, "").starts_with(nominal)
}

pub fn is_native_noun(noun: &Token) -> bool {
    matches!(noun.goshu, NATIVE_GOSHU | MIXED_GOSHU)
}

fn last_eojeol(noun_text: &str) -> &str {
    noun_text.rsplit_once(EOJEOL_SEPARATOR).map_or(noun_text, |(_, last)| last)
}

pub fn lacks_hada_verb(noun: &Token, noun_text: &str) -> bool {
    !hada_verb::is_hada_verb(last_eojeol(noun_text)) && !is_hada_adjective_gloss(noun, noun_text)
}

pub fn is_hada_adjective_gloss(noun: &Token, noun_text: &str) -> bool {
    hada_verb::is_hada_adjective_for(last_eojeol(noun_text), noun.lemma_base())
}

pub fn with_hada_suffix(noun: &Token, noun_text: &str, suffix: &str) -> String {
    let last = last_eojeol(noun_text);
    let phrase_gloss = noun_text.contains(EOJEOL_SEPARATOR)
        && derived_verb_stem(last).is_some()
        && !hada_verb::is_hada_verb(last)
        && !is_hada_adjective_gloss(noun, noun_text);
    let mut text = noun_text.to_owned();
    if phrase_gloss {
        text.push(EOJEOL_SEPARATOR);
    }
    text.push_str(suffix);
    text
}

fn is_object_eojeol(eojeol: &str) -> bool {
    [(OBJECT_PARTICLE_AFTER_CODA, true), (OBJECT_PARTICLE_AFTER_VOWEL, false)]
        .into_iter()
        .any(|(particle, after_coda)| {
            eojeol
                .strip_suffix(particle)
                .and_then(hangul::last_syllable)
                .is_some_and(|last| (last.jong != jong::NONE) == after_coda)
        })
}

fn is_adverbial_form(eojeol: &str) -> bool {
    eojeol
        .strip_suffix(ADVERBIAL_ENDING)
        .is_some_and(|stem| !stem.is_empty() && is_predicate_stem(stem))
}

pub fn clause_gloss_stem(noun_text: &str, object_in_sentence: bool) -> Option<Stem> {
    let (preceding, nominal) = match noun_text.rsplit_once(EOJEOL_SEPARATOR) {
        Some((preceding, nominal)) => (Some(preceding), nominal),
        None => (None, noun_text),
    };
    let modifier = preceding.map(last_eojeol);
    if modifier.is_some_and(|word| is_adnominal_form(word) || word.ends_with(GENITIVE_PARTICLE)) {
        return None;
    }
    let has_own_object =
        preceding.is_some_and(|words| words.split(EOJEOL_SEPARATOR).any(is_object_eojeol));
    if object_in_sentence && has_own_object {
        return None;
    }
    let governs = modifier.is_some_and(|word| is_object_eojeol(word) || is_adverbial_form(word));
    let listed = gloss_predicate::recovered(noun_text)
        .filter(|predicate| predicate.kind == PredKind::Action)
        .map(|predicate| predicate.dictionary_form);
    let verb = listed.or_else(|| {
        let stem = derived_verb_stem(nominal).filter(|_| governs)?;
        Some(format!("{}{EOJEOL_SEPARATOR}{stem}{VERB_ENDING}", preceding?))
    })?;
    Stem::from_dictionary_form(&verb, PredKind::Action)
}

pub fn nominalized_verb_stem(
    dictionary: &Dictionary,
    noun: &Token,
    noun_text: &str,
) -> Option<Stem> {
    if !is_native_noun(noun) {
        return None;
    }
    let (preceding, nominal) = match noun_text.rsplit_once(EOJEOL_SEPARATOR) {
        Some((preceding, nominal)) => (Some(preceding), nominal),
        None => (None, noun_text),
    };
    let stem = derived_verb_stem(nominal)?;
    if !is_continuative_noun(noun) {
        return None;
    }
    if is_predicate_stem(&format!("{nominal}{SAHEN_ROOT}")) {
        return None;
    }
    let modifier = preceding.and_then(|preceding| preceding.rsplit(EOJEOL_SEPARATOR).next());
    if modifier.is_some_and(is_adnominal_form) {
        return None;
    }
    let verb = format!("{stem}{VERB_ENDING}");
    let form = match preceding {
        Some(preceding) => format!("{preceding}{EOJEOL_SEPARATOR}{verb}"),
        None => verb,
    };
    let reference_verb = reference_unidic_verb(noun)?;
    let incorporated = translated_verb_gloss(dictionary, &reference_verb)
        .is_some_and(|gloss| incorporates_nominal(gloss, nominal));
    if incorporated {
        return None;
    }
    Stem::from_dictionary_form(&form, PredKind::Action)
}
