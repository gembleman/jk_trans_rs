use crate::data_source::{file, is_model_file};

pub use jk_trans_text_base::table_schema::*;

pub static GLOSS_MORPHS: TableSchema = TableSchema {
    file: file::GLOSS_MORPHS,
    columns: &["gloss", "morphs"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static SINO_VERBAL_NOUNS: TableSchema = TableSchema {
    file: file::SINO_VERBAL_NOUNS,
    columns: &["noun"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static SINO_HEADWORD: TableSchema = TableSchema {
    file: file::SINO_HEADWORD,
    columns: &["surface", "headword", "spacing"],
    required: 3,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["surface"],
};

pub static TEKI_BASES: TableSchema = TableSchema {
    file: file::TEKI_BASES,
    columns: &["hanja", "hangul", "src"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["hanja"],
};

pub static TEKI_HANGUL: TableSchema = TableSchema {
    file: file::TEKI_HANGUL,
    columns: &["hangul", "src"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DEFINITION_GLOSSES: TableSchema = TableSchema {
    file: file::DEFINITION_GLOSSES,
    columns: &["head", "gloss", "sign"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static LEDGER_EXCLUDE: TableSchema = TableSchema {
    file: file::LEDGER_EXCLUDE,
    columns: &["category", "value", "note"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["value"],
};

pub static JA_FORM: TableSchema = TableSchema {
    file: file::JA_FORM,
    columns: &["form", "function", "source", "variant", "nature", "fused"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static UNIDIC_HEAD_INVENTORY: TableSchema = TableSchema {
    file: file::UNIDIC_HEAD_INVENTORY,
    columns: &["kind", "key"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DICTIONARY_SOURCES: TableSchema = TableSchema {
    file: file::DICTIONARY_SOURCES,
    columns: &["file"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub const NOUN_CLASS_TAGS: [&str; 32] = [
    "place", "vehicle", "container", "tool", "body", "material", "medium", "ability", "event",
    "activity", "cause", "emotion", "time", "person", "group", "org", "setting", "manner",
    "quantity", "abstract", "formal", "adverbial", "other",
    "animal", "weather", "device", "food", "garment", "footwear", "award", "medal", "rank",
];

pub const NOUN_CLASS_KEY_PREFIX: char = '@';

const NOUN_CLASS_NOTE_COLUMN: usize = 3;

pub static NOUN_CLASS: TableSchema = TableSchema {
    file: file::NOUN_CLASS,
    columns: &["lemma", "pos", "classes", "note"],
    required: 4,
    blank: None,
    may_be_empty: &[NOUN_CLASS_NOTE_COLUMN],
    token_keys: &["lemma"],
};

const WLSP_CATEGORY_CODE_COLUMN: usize = 0;

pub static WLSP_CATEGORY: TableSchema = TableSchema {
    file: file::WLSP_CATEGORY,
    columns: &["code", "name"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

fn wlsp_category_codes() -> &'static [&'static str] {
    wlsp_categories_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn wlsp_categories_result() -> &'static Result<Vec<&'static str>, String> {
    static CODES: std::sync::OnceLock<Result<Vec<&'static str>, String>> =
        std::sync::OnceLock::new();
    CODES.get_or_init(load_wlsp_categories)
}

fn load_wlsp_categories() -> Result<Vec<&'static str>, String> {
    let rows = WLSP_CATEGORY.rows(WLSP_CATEGORY.text())?;
    Ok(rows.iter().map(|row| row.cell(WLSP_CATEGORY_CODE_COLUMN)).collect())
}

const WLSP_NOUN_CODES_COLUMN: usize = 2;
const WLSP_CODE_SEPARATOR: char = '.';
const WLSP_CATEGORY_PARTS: usize = 2;
const WLSP_PARAGRAPH_PARTS: usize = 3;

fn wlsp_paragraph_codes() -> &'static std::collections::HashSet<&'static str> {
    wlsp_paragraphs_result().as_ref().unwrap_or_else(|error| panic!("{error}"))
}

fn wlsp_paragraphs_result() -> &'static Result<std::collections::HashSet<&'static str>, String> {
    static CODES: std::sync::OnceLock<Result<std::collections::HashSet<&'static str>, String>> =
        std::sync::OnceLock::new();
    CODES.get_or_init(load_wlsp_paragraphs)
}

pub fn check_wlsp_paragraphs() -> Result<(), String> {
    wlsp_paragraphs_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

fn load_wlsp_paragraphs() -> Result<std::collections::HashSet<&'static str>, String> {
    let mut codes = std::collections::HashSet::new();
    for row in WLSP_NOUN.read_rows(WLSP_NOUN.text())? {
        for code in row?.cell(WLSP_NOUN_CODES_COLUMN).split_whitespace() {
            codes.insert(code);
            let separators = code.match_indices(WLSP_CODE_SEPARATOR).skip(WLSP_PARAGRAPH_PARTS - 1);
            codes.extend(separators.map(|(end, _)| &code[..end]));
        }
    }
    Ok(codes)
}

pub fn is_wlsp_category(code: &str) -> bool {
    wlsp_category_codes().contains(&code)
}

pub fn is_wlsp_code(code: &str) -> bool {
    if is_wlsp_category(code) {
        return true;
    }
    let category_end = code.match_indices(WLSP_CODE_SEPARATOR).nth(WLSP_CATEGORY_PARTS - 1);
    category_end.is_some_and(|(end, _)| {
        is_wlsp_category(&code[..end]) && wlsp_paragraph_codes().contains(code)
    })
}

pub fn is_noun_facet_name(name: &str) -> bool {
    noun_facet_names_result().as_ref().unwrap_or_else(|error| panic!("{error}")).contains(&name)
}

fn noun_facet_names_result() -> &'static Result<Vec<&'static str>, String> {
    static NAMES: std::sync::OnceLock<Result<Vec<&'static str>, String>> =
        std::sync::OnceLock::new();
    NAMES.get_or_init(load_noun_facet_names)
}

fn load_noun_facet_names() -> Result<Vec<&'static str>, String> {
    let rows = NOUN_FACET_RANGES.rows(NOUN_FACET_RANGES.text())?;
    Ok(rows.iter().map(|row| row.cell(NOUN_FACET_NAME_COLUMN)).collect())
}

pub fn check_wlsp_and_facet_tables() -> Result<(), String> {
    wlsp_categories_result().as_ref().map(|_| ()).map_err(Clone::clone)?;
    noun_facet_names_result().as_ref().map(|_| ()).map_err(Clone::clone)
}

const NOUN_FACET_NAME_COLUMN: usize = 0;
const NOUN_FACET_EXCLUDE_COLUMN: usize = 2;

pub static NOUN_FACET_RANGES: TableSchema = TableSchema {
    file: file::NOUN_FACET_RANGES,
    columns: &["facet", "prefix", "exclude"],
    required: 3,
    blank: None,
    may_be_empty: &[NOUN_FACET_EXCLUDE_COLUMN],
    token_keys: &[],
};

pub static WLSP_NOUN: TableSchema = TableSchema {
    file: file::WLSP_NOUN,
    columns: &["lemma", "reading", "codes"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static TIME_E_RATE: TableSchema = TableSchema {
    file: file::TIME_E_RATE,
    columns: &["korean", "e_rate", "n", "topic_rate", "topic_n", "also_rate", "also_n"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TIME_E_RATE_JA: TableSchema = TableSchema {
    file: file::TIME_E_RATE_JA,
    columns: &["ja_lemma", "context", "n", "e_rate"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static KO_AFFIX: TableSchema = TableSchema {
    file: file::KO_AFFIX,
    columns: &["form", "kind", "also_det", "also_bound", "also_noun"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static AFFIX_ATTACH_RATE: TableSchema = TableSchema {
    file: file::AFFIX_ATTACH_RATE,
    columns: &["ja_lemma", "kind", "host", "ko_piece", "joined", "spaced", "rate"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static VERB_TRANSITIVITY: TableSchema = TableSchema {
    file: file::VERB_TRANSITIVITY,
    columns: &["ja_lemma", "transitivity"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static SURU_NOUNS: TableSchema = TableSchema {
    file: file::SURU_NOUNS,
    columns: &["ja_noun"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_noun"],
};

pub static SAHEN_PASSIVE_FORMS: TableSchema = TableSchema {
    file: file::SAHEN_PASSIVE_FORMS,
    columns: &[
        "host",
        "form",
        "source",
        "suffix_form",
        "lines",
        "corpus_form",
        "form_count",
        "human_count",
        "machine_count",
        "focus_lines",
        "focus_form",
        "focus_count",
    ],
    required: 12,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static NATIVE_PASSIVE_FORMS: TableSchema = TableSchema {
    file: file::NATIVE_PASSIVE_FORMS,
    columns: &[
        "verb",
        "form",
        "lines",
        "받",
        "당하",
        "되",
        "machine_lines",
        "machine_받",
        "machine_당하",
        "machine_되",
    ],
    required: 10,
    blank: None,
    may_be_empty: &[],
    token_keys: &["verb"],
};

pub static ADNOMINAL_NOUNS: TableSchema = TableSchema {
    file: file::ADNOMINAL_NOUNS,
    columns: &["noun", "adnominal", "adnominal_lines", "genitive_lines", "bare_lines", "lines"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static SAHEN_CAUSING_NOUNS: TableSchema = TableSchema {
    file: file::SAHEN_CAUSING_NOUNS,
    columns: &["noun", "causing_lines", "leave_lines"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static HEAD_NOUN_TENSE: TableSchema = TableSchema {
    file: file::HEAD_NOUN_TENSE,
    columns: &["noun", "gloss", "prosp_human", "neun_human", "prosp_machine", "neun_machine"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static LASTING_STATE_STEMS: TableSchema = TableSchema {
    file: file::LASTING_STATE_STEMS,
    columns: &["stem", "lasting", "recalled"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PLAIN_YOU_NA_NOUNS: TableSchema = TableSchema {
    file: file::PLAIN_YOU_NA_NOUNS,
    columns: &["noun", "plain", "lines"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static SAHEN_ACTIVE_FORMS: TableSchema = TableSchema {
    file: file::SAHEN_ACTIVE_FORMS,
    columns: &[
        "noun",
        "gloss",
        "frame",
        "predicate",
        "doeda",
        "hada",
        "predicate_lines",
        "lines",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[],
    token_keys: &["noun"],
};

pub static TEIRU_ASPECT: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_PASSIVE: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_PASSIVE,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_PAST: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_PAST,
    columns: &["ja_lemma", "progressive", "resultative", "other", "n", "result_rate"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_lemma"],
};

pub static TEIRU_ASPECT_JUDGED: TableSchema = TableSchema {
    file: file::TEIRU_ASPECT_JUDGED,
    columns: &["key", "aspect", "judged", "ko_form", "note"],
    required: 5,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["key"],
};

pub static TEIRU_PRESENT: TableSchema = TableSchema {
    file: file::TEIRU_PRESENT,
    columns: &["key", "ko_stem", "note"],
    required: 3,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["key"],
};

pub static TEIRU_PRESENT_DOMINANT: TableSchema = TableSchema {
    file: file::TEIRU_PRESENT_DOMINANT,
    columns: &["key", "verdict", "progressive", "stative"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["key"],
};

pub static TAME_CAUSE_VERB: TableSchema = TableSchema {
    file: file::TAME_CAUSE_VERB,
    columns: &["lemma", "cause", "purpose"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static QUOTED_CLAUSE_VERB: TableSchema = TableSchema {
    file: file::QUOTED_CLAUSE_VERB,
    columns: &["lemma", "quoted", "conditional"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static ADNOMINAL_STATE: TableSchema = TableSchema {
    file: file::ADNOMINAL_STATE,
    columns: &[
        "lemma",
        "voice",
        "head",
        "n_judged",
        "past",
        "present",
        "wilson_low",
        "share_past",
        "top_heads",
    ],
    required: 9,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static KATAKANA_FRAGMENTS: TableSchema = TableSchema {
    file: file::KATAKANA_FRAGMENTS,
    columns: &["piece", "pos", "solo", "split"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["piece"],
};

pub static KATAKANA_SPELLINGS: TableSchema = TableSchema {
    file: file::KATAKANA_SPELLINGS,
    columns: &["spelling", "korean", "use", "share", "lines"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["spelling"],
};

pub static KANA_NAMES: TableSchema = TableSchema {
    file: file::KANA_NAMES,
    columns: &["name", "share", "lines", "honorifics", "refused"],
    required: 5,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["name"],
};

pub static KATAKANA_OWN_HEADWORD: TableSchema = TableSchema {
    file: file::KATAKANA_OWN_HEADWORD,
    columns: &["surface", "lemma", "own", "analyzed"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["surface"],
};

pub static KANJI_NAMES: TableSchema = TableSchema {
    file: file::KANJI_NAMES,
    columns: &["spelling", "korean", "titled", "bare", "share", "lines"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["spelling"],
};

pub static KANJI_NAME_UNITS: TableSchema = TableSchema {
    file: file::KANJI_NAME_UNITS,
    columns: &["kanji", "position", "reading", "count"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["kanji"],
};

pub static KOREAN_NAMES: TableSchema = TableSchema {
    file: file::KOREAN_NAMES,
    columns: &["name", "korean", "share", "lines"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["name"],
};

pub static KATAKANA_WORDS: TableSchema = TableSchema {
    file: file::KATAKANA_WORDS,
    columns: &["spelling", "word", "hits", "lines"],
    required: 4,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &["spelling", "word"],
};

pub const KANA_READING_OUTPUT_COLUMN: usize = 8;

pub static KANA_READING: TableSchema = TableSchema {
    file: file::KANA_READING,
    columns: &[
        "level",
        "prev2",
        "prev1",
        "mora",
        "next1",
        "next2",
        "prev_vowel",
        "next_cons",
        "output",
        "support",
        "precision",
    ],
    required: 11,
    blank: None,
    may_be_empty: &[KANA_READING_OUTPUT_COLUMN],
    token_keys: &[],
};

pub static KANA_MORA_CLASS: TableSchema = TableSchema {
    file: file::KANA_MORA_CLASS,
    columns: &["kana", "consonant", "vowel", "attached_vowel"],
    required: 4,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &[],
};

pub static SOUND_WORD: TableSchema = TableSchema {
    file: file::SOUND_WORD,
    columns: &["kana", "bare", "stem", "closed", "lead", "trail"],
    required: 6,
    blank: Some("-"),
    may_be_empty: &[],
    token_keys: &[],
};

pub static KANA_LITERAL: TableSchema = TableSchema {
    file: file::KANA_LITERAL,
    columns: &["kind", "key", "value"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

const HADA_PREDICATES_HANJA_COLUMN: usize = 3;

pub static HADA_PREDICATES: TableSchema = TableSchema {
    file: file::HADA_PREDICATES,
    columns: &["noun", "pos", "src", "hanja"],
    required: 4,
    blank: None,
    may_be_empty: &[HADA_PREDICATES_HANJA_COLUMN],
    token_keys: &["hanja"],
};

pub static NOMINAL_PREDICATES: TableSchema = TableSchema {
    file: file::NOMINAL_PREDICATES,
    columns: &["nominal", "predicate", "pos"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HADA_CONTRACTION: TableSchema = TableSchema {
    file: file::HADA_CONTRACTION,
    columns: &["root", "aux", "form", "full", "short"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static NEGATION_POTENTIAL: TableSchema = TableSchema {
    file: file::NEGATION_POTENTIAL,
    columns: &["lemma", "tense", "human_mot", "human_anh", "machine_mot", "machine_anh"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static NEGATION_SITE: TableSchema = TableSchema {
    file: file::NEGATION_SITE,
    columns: &["verb", "light", "noun_syllables", "side", "n_before", "n_inside", "n_long"],
    required: 7,
    blank: None,
    may_be_empty: &[0, 1, 2],
    token_keys: &[],
};

const KOREAN_PREDICATE_POS_VERB_SOURCE_COLUMN: usize = 3;

pub static KOREAN_PREDICATE_POS: TableSchema = TableSchema {
    file: file::KOREAN_PREDICATE_POS,
    columns: &["lemma", "pos", "adjective_src", "verb_src"],
    required: 4,
    blank: None,
    may_be_empty: &[KOREAN_PREDICATE_POS_VERB_SOURCE_COLUMN],
    token_keys: &[],
};

pub static ADVERB_VERB: TableSchema = TableSchema {
    file: file::ADVERB_VERB,
    columns: &["ja_lemma", "gloss", "verb", "n_verb", "n_total", "naru", "n_naru", "n_pairs"],
    required: 8,
    blank: None,
    may_be_empty: &[5, 6, 7],
    token_keys: &["ja_lemma"],
};

pub static GENITIVE_REFUSING_NOUN: TableSchema = TableSchema {
    file: file::GENITIVE_REFUSING_NOUN,
    columns: &["noun", "next"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static COMPOUND_V2_FORM: TableSchema = TableSchema {
    file: file::COMPOUND_V2_FORM,
    columns: &["v2", "v1", "guard", "path", "layer", "op", "arg", "text"],
    required: 8,
    blank: None,
    may_be_empty: &[6, 7],
    token_keys: &["v2", "v1"],
};

pub static HONORIFIC_COPULA_NOUN: TableSchema = TableSchema {
    file: file::HONORIFIC_COPULA_NOUN,
    columns: &["lemma", "korean", "kind", "verb", "aspect"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "verb"],
};

pub static PERSON_HONORIFIC: TableSchema = TableSchema {
    file: file::PERSON_HONORIFIC,
    columns: &["host", "form", "classified", "bare", "nim", "bun", "ssi"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static PERSON_HOST_SUFFIX: TableSchema = TableSchema {
    file: file::PERSON_HOST_SUFFIX,
    columns: &["suffix", "entries", "person"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["suffix"],
};

pub static POLITE_ENDING: TableSchema = TableSchema {
    file: file::POLITE_ENDING,
    columns: &["ending", "style", "hapsyo", "haeyo"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DEMONSTRATIVE_FORM: TableSchema = TableSchema {
    file: file::DEMONSTRATIVE_FORM,
    columns: &["kind", "iu_korean", "you_adnominal", "you_adverbial"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static DEMONSTRATIVE_KEY: TableSchema = TableSchema {
    file: file::DEMONSTRATIVE_KEY,
    columns: &["key_kind", "key", "lemma", "kind"],
    required: 4,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["key", "lemma"],
};

pub const DEFAULT_SURFACE: &str = "*";

pub static COPULA_RESIDUE_TAIL: TableSchema = TableSchema {
    file: file::COPULA_RESIDUE_TAIL,
    columns: &[
        "kind",
        "surface",
        "korean",
        "korean_no_coda",
        "standalone",
        "question",
        "connective",
    ],
    required: 7,
    blank: None,
    may_be_empty: &[3, 4],
    token_keys: &["surface"],
};

pub static DANO_PARTICLE: TableSchema = TableSchema {
    file: file::DANO_PARTICLE,
    columns: &["particle", "pos", "head", "tail", "suffix"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["particle"],
};

pub static NA_NO_CLAUSE_PARTICLE: TableSchema = TableSchema {
    file: file::NA_NO_CLAUSE_PARTICLE,
    columns: &["surface", "particle"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["surface"],
};

pub static IDIOM_VALUE: TableSchema = TableSchema {
    file: file::IDIOM_VALUE,
    columns: &["idiom", "key_kind", "key", "korean", "korean_alt"],
    required: 5,
    blank: None,
    may_be_empty: &[4],
    token_keys: &["key"],
};

pub static ACTIVE_PASSIVE_VERBS: TableSchema = TableSchema {
    file: file::ACTIVE_PASSIVE_VERBS,
    columns: &["verb", "active_sites", "mechanical_sites", "passive_sites"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["verb"],
};

pub static LEXICAL_PASSIVE: TableSchema = TableSchema {
    file: file::LEXICAL_PASSIVE,
    columns: &["active", "passive", "passive_lines", "mechanical_lines"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PASSIVE_USE: TableSchema = TableSchema {
    file: file::PASSIVE_USE,
    columns: &["passive", "uses"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PASSIVE_UNDERGO: TableSchema = TableSchema {
    file: file::PASSIVE_UNDERGO,
    columns: &["verb", "undergo", "undergo_sites", "active_sites", "passive_sites"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["verb"],
};

pub static SPOKEN_GLOSS: TableSchema = TableSchema {
    file: file::SPOKEN_GLOSS,
    columns: &[
        "word",
        "pos_prefix",
        "written",
        "spoken",
        "register",
        "modifier",
        "after",
        "head",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[],
    token_keys: &["word", "after"],
};

pub static UNIDIC_VERBS: TableSchema = TableSchema {
    file: file::UNIDIC_VERBS,
    columns: &["ja_verb"],
    required: 1,
    blank: None,
    may_be_empty: &[],
    token_keys: &["ja_verb"],
};

pub static RULE_LEMMA_READINGS: TableSchema = TableSchema {
    file: file::RULE_LEMMA_READINGS,
    columns: &["lemma", "readings"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

const VERB_GOVERNMENT_SLOTS_COLUMN: usize = 2;
const VERB_GOVERNMENT_SENSES_COLUMN: usize = 4;
const VERB_GOVERNMENT_NI_COLUMN: usize = 5;

pub static VERB_GOVERNMENT: TableSchema = TableSchema {
    file: file::VERB_GOVERNMENT,
    columns: &["head", "base", "senses", "union", "source"],
    required: 5,
    blank: None,
    may_be_empty: &[1, 2, 3],
    token_keys: &[],
};

pub static VERB_GOVERNMENT_JA: TableSchema = TableSchema {
    file: file::VERB_GOVERNMENT_JA,
    columns: &["ja_lemma", "head", "slots", "source", "senses", "ni"],
    required: 6,
    blank: None,
    may_be_empty: &[
        VERB_GOVERNMENT_SLOTS_COLUMN,
        VERB_GOVERNMENT_SENSES_COLUMN,
        VERB_GOVERNMENT_NI_COLUMN,
    ],
    token_keys: &["ja_lemma"],
};

pub static NI_ARGUMENT_VERBS: TableSchema = TableSchema {
    file: file::NI_ARGUMENT_VERBS,
    columns: &["verb", "voice"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static COMPOUND_MOTION: TableSchema = TableSchema {
    file: file::COMPOUND_MOTION,
    columns: &["aux", "key_kind", "key", "surface", "korean"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &["aux", "key", "surface"],
};

pub static TE_AUX_SIMPLE: TableSchema = TableSchema {
    file: file::TE_AUX_SIMPLE,
    columns: &["lemma", "kind", "op"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static TE_IKU_DEPARTING: TableSchema = TableSchema {
    file: file::TE_IKU_DEPARTING,
    columns: &["host", "go", "da", "past_da", "ae", "tail"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host"],
};

pub static NEGATIVE_ABILITY: TableSchema = TableSchema {
    file: file::NEGATIVE_ABILITY,
    columns: &["host", "next", "denial", "mot", "su"],
    required: 5,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TE_MOTION_LINK: TableSchema = TableSchema {
    file: file::TE_MOTION_LINK,
    columns: &["host", "stem", "motion", "tense", "go", "rest", "link"],
    required: 7,
    blank: None,
    may_be_empty: &[],
    token_keys: &["host", "motion"],
};

pub static DE_TOPIC_NOUNS: TableSchema = TableSchema {
    file: file::DE_TOPIC_NOUNS,
    columns: &["noun", "means", "place"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static YOU_NI_VERBS: TableSchema = TableSchema {
    file: file::YOU_NI_VERBS,
    columns: &["verb", "role", "hits", "others"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static NA_ADNOMINAL: TableSchema = TableSchema {
    file: file::NA_ADNOMINAL,
    columns: &["word", "scope", "over", "form"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PARTICLE_OMISSION_WORD: TableSchema = TableSchema {
    file: file::PARTICLE_OMISSION_WORD,
    columns: &["side", "word", "class"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PARTICLE_OMISSION_RULE: TableSchema = TableSchema {
    file: file::PARTICLE_OMISSION_RULE,
    columns: &["family", "noun_class", "next_class", "decision"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static TE_AUX_STEM: TableSchema = TableSchema {
    file: file::TE_AUX_STEM,
    columns: &["kind", "stem"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static PUNCT_SHIFT_TAIL: TableSchema = TableSchema {
    file: file::PUNCT_SHIFT_TAIL,
    columns: &["tail", "open"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["tail"],
};

pub static SURU_PASSIVE: TableSchema = TableSchema {
    file: file::SURU_PASSIVE,
    columns: &[
        "frame",
        "key_kind",
        "key",
        "stem",
        "previous",
        "attach",
        "drop_previous",
        "honorific",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[4],
    token_keys: &["key"],
};

pub static READING_VALUE: TableSchema = TableSchema {
    file: file::READING_VALUE,
    columns: &[
        "ja",
        "counter",
        "native_counter",
        "adnominal",
        "cardinal",
        "name_hanja",
        "word_hanja",
        "honorific",
        "person_honorific",
    ],
    required: 8,
    blank: None,
    may_be_empty: &[1, 2, 3, 4, 5, 6, 7, 8],
    token_keys: &["ja"],
};

pub static NUMERAL_VALUE: TableSchema = TableSchema {
    file: file::NUMERAL_VALUE,
    columns: &[
        "value",
        "sino",
        "native",
        "native_bare",
        "ordinal_adnominal",
        "day_count",
        "day_ordinal",
        "month_name",
        "month_bound",
    ],
    required: 9,
    blank: None,
    may_be_empty: &[1, 2, 3, 4, 5, 6, 7, 8],
    token_keys: &[],
};

pub static MYRIAD_UNIT: TableSchema = TableSchema {
    file: file::MYRIAD_UNIT,
    columns: &["value", "korean", "reads_bare_one", "writes_arabic_amount"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HANJA_VARIANTS: TableSchema = TableSchema {
    file: file::HANJA_VARIANTS,
    columns: &["hanja", "reading"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["hanja"],
};

pub static APPROXIMATE_PAIR: TableSchema = TableSchema {
    file: file::APPROXIMATE_PAIR,
    columns: &["pair", "native", "sino"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["pair"],
};

pub static PLACE_PRONOUN: TableSchema = TableSchema {
    file: file::PLACE_PRONOUN,
    columns: &["lemma", "surface", "korean", "series"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "surface"],
};

pub static INNER_TILDE_WORD: TableSchema = TableSchema {
    file: file::INNER_TILDE_WORD,
    columns: &["head", "tail", "honorific", "kana_follow"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head", "tail"],
};

pub static TSU_TILDE_WORD: TableSchema = TableSchema {
    file: file::TSU_TILDE_WORD,
    columns: &["head", "tail"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head", "tail"],
};

pub static CENSOR_WORD: TableSchema = TableSchema {
    file: file::CENSOR_WORD,
    columns: &["word", "restored", "prefix", "blurred"],
    required: 4,
    blank: None,
    may_be_empty: &[2],
    token_keys: &["word"],
};

pub static BRACKET_MIMETIC: TableSchema = TableSchema {
    file: file::BRACKET_MIMETIC,
    columns: &["key", "korean"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static HAZU_TEO_CONTRACTION: TableSchema = TableSchema {
    file: file::HAZU_TEO_CONTRACTION,
    columns: &["from", "to"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &[],
};

pub static QUOTE_HEAD: TableSchema = TableSchema {
    file: file::QUOTE_HEAD,
    columns: &["head", "korean"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["head"],
};

pub static HOU_PERSON_MARK: TableSchema = TableSchema {
    file: file::HOU_PERSON_MARK,
    columns: &["kind", "text"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["text"],
};

pub const fn linear_model_schema(file: &'static str) -> TableSchema {
    TableSchema {
        file,
        columns: &["model", "class", "key", "weight"],
        required: 4,
        blank: None,
        may_be_empty: &[],
        token_keys: &[],
    }
}

const fn model_schema(file: &'static str) -> ModelSchema {
    ModelSchema { table: linear_model_schema(file), announces_override: is_model_file(file) }
}

pub static HOU_PERSON_WEIGHTS: ModelSchema = model_schema(file::HOU_PERSON_WEIGHTS);

pub static TEIRU_ASPECT_WEIGHTS: ModelSchema = model_schema(file::TEIRU_ASPECT_WEIGHTS);

pub static TE_LINK_WEIGHTS: ModelSchema = model_schema(file::TE_LINK_WEIGHTS);
pub static RARERU_WEIGHTS: ModelSchema = model_schema(file::RARERU_WEIGHTS);

pub static COMMA_MODIFIER_WEIGHTS: ModelSchema =
    model_schema(file::COMMA_MODIFIER_WEIGHTS);
pub static DE_ROLE_WEIGHTS: ModelSchema = model_schema(file::DE_ROLE_WEIGHTS);
pub static TATTE_READING_WEIGHTS: ModelSchema = model_schema(file::TATTE_READING_WEIGHTS);
pub static TO_ROLE_WEIGHTS: ModelSchema = model_schema(file::TO_ROLE_WEIGHTS);

pub static GENITIVE_WEIGHTS: ModelSchema = model_schema(file::GENITIVE_WEIGHTS);

pub static KARA_INTENT_WEIGHTS: ModelSchema = model_schema(file::KARA_INTENT_WEIGHTS);
pub static TAME_INTENT_WEIGHTS: ModelSchema = model_schema(file::TAME_INTENT_WEIGHTS);
pub static PARTICLE_OMISSION_WEIGHTS: ModelSchema =
    model_schema(file::PARTICLE_OMISSION_WEIGHTS);

pub static TEIRU_PRESENT_WEIGHTS: ModelSchema = model_schema(file::TEIRU_PRESENT_WEIGHTS);

pub static TEIRU_PAST_WEIGHTS: ModelSchema = model_schema(file::TEIRU_PAST_WEIGHTS);

pub static VERB_SENSE_WEIGHTS: ModelSchema = model_schema(file::VERB_SENSE_WEIGHTS);

pub static VERB_SENSE_CLASSES: TableSchema = TableSchema {
    file: file::VERB_SENSE_CLASSES,
    columns: &["lemma", "class", "key", "korean", "default", "pos"],
    required: 6,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static VERB_SENSE_READING: TableSchema = TableSchema {
    file: file::VERB_SENSE_READING,
    columns: &["lemma", "written", "allowed"],
    required: 3,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma", "written"],
};

pub static HUMBLE_OFFER_STEM: TableSchema = TableSchema {
    file: file::HUMBLE_OFFER_STEM,
    columns: &["lemma", "ko_stem"],
    required: 2,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};

pub static LEXICAL_NEGATION: TableSchema = TableSchema {
    file: file::LEXICAL_NEGATION,
    columns: &["lemma", "input_kind", "ko_stem", "output_kind"],
    required: 4,
    blank: None,
    may_be_empty: &[],
    token_keys: &["lemma"],
};
