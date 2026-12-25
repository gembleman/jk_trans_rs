use super::*;
use std::borrow::Cow;
use crate::kana::learned::read_katakana_word;
use crate::sense_keys::DEKIRU_DOEDA;
use jk_trans_lexicon::korean_predicate_pos;
use jk_trans_lexicon::lex_record::{LexRecord, SelectStage};
use crate::transfer::grammar::nominal_chain::honorific_row_host;
use crate::transfer::grammar::predicate_chain::pattern::{APPEARANCE, seeming_head, seq_prefix};
use crate::transfer::lexicon::{lookup_gap_word, rows_over_keys};

enum PathStep {
    Next,
    Done(Option<Stem>),
}

impl PathStep {
    fn found(stem: Option<Stem>) -> Self {
        stem.map_or(Self::Next, |stem| Self::Done(Some(stem)))
    }
}

struct PathProbe<'a, 'c> {
    dictionary: &'a Dictionary,
    tokens: &'a [Token],
    function: &'a [Token],
    allow_sugi_nominal_extension: bool,
    voice: VoiceTail,
    role: StemRole<'c>,
}

type PathStage = fn(&PathProbe, &mut Vec<String>) -> PathStep;

static PATH_STAGES: [(&str, PathStage); 12] = [
    ("moushiwake_nai", path_moushiwake_nai),
    ("fixed_idiom", path_fixed_idiom),
    ("tsuyogaru", path_tsuyogaru),
    ("aux_verb", path_aux_verb),
    ("honorific_ni_naru", path_honorific_ni_naru),
    ("honorific_host", path_honorific_host),
    ("sugi_nominal_single", path_sugi_nominal_single),
    ("sugi_nominal_extension", path_sugi_nominal_extension),
    ("sugi_action", path_sugi_action),
    ("nagai_suru", path_nagai_suru),
    ("suru", path_suru),
    ("dekiru", path_dekiru),
];

pub fn predicate_stem_paths(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &[Token],
    unknown_words: &mut Vec<String>,
    allow_sugi_nominal_extension: bool,
    voice: VoiceTail,
    role: StemRole<'_>,
) -> Option<Stem> {
    let probe = PathProbe {
        dictionary,
        tokens: content_tokens,
        function,
        allow_sugi_nominal_extension,
        voice,
        role,
    };
    for (_, stage) in PATH_STAGES.iter() {
        if let PathStep::Done(stem) = stage(&probe, unknown_words) {
            return stem;
        }
    }
    head_dictionary_stem(&probe).or_else(|| coined_katakana_verb_stem(&probe))
}

const COINED_BASE_POS: &str = "名詞";
const COINED_VERB_ENDING: char = 'る';
const COINED_VERB_MIN_CHARS: usize = 2;

fn coined_katakana_verb_stem(probe: &PathProbe) -> Option<Stem> {
    let [.., head] = probe.tokens else {
        return None;
    };
    let base = head.lemma_untagged().strip_suffix(COINED_VERB_ENDING)?;
    let coined = head.is(pos::VERB)
        && base.chars().count() >= COINED_VERB_MIN_CHARS
        && base.chars().all(|c| matches!(c, 'ァ'..='ヺ' | 'ー'));
    if !coined {
        return None;
    }
    let noun = match probe.dictionary.lookup(base, COINED_BASE_POS) {
        Some(entry) if entry.shape.has(GlossShape::PREDICATE) => return None,
        Some(entry) => Cow::Borrowed(entry.korean),
        None => Cow::Owned(read_katakana_word(base)?),
    };
    Stem::from_rule_form(&format!("{noun}하다"), PredKind::Action)
}

fn is_raku(token: &Token) -> bool {
    token.is(pos::NOUN) && token.surface.as_ref() == "楽しみ"
}

fn path_moushiwake_nai(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    PathStep::found(moushiwake_nai_stem(probe.tokens))
}

fn path_fixed_idiom(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    match probe.tokens {
        [raku] if is_raku(raku) => {
            PathStep::Done(Stem::from_rule_form("기대되다", PredKind::Action))
        }
        [_ii, ko, _ni, _suru] if ko.is(pos::NOUN) && ko.surface.as_ref() == "子" => {
            PathStep::Done(Stem::from_rule_form("착하게 굴다", PredKind::Action))
        }
        _ => PathStep::Next,
    }
}

fn path_tsuyogaru(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    if let [head] = probe.tokens
        && head.is(pos::VERB)
        && head.lemma.as_ref() == "強がる"
    {
        let Some(base) = Stem::from_rule_form("강한 척하다", PredKind::Action) else {
            return PathStep::Done(None);
        };
        return PathStep::Done(Some(if head.conjugation_type.is(ctype::SHIMO_ICHIDAN) {
            potential_stem(&base)
        } else {
            base
        }));
    }
    PathStep::Next
}

fn path_aux_verb(probe: &PathProbe, unknown_words: &mut Vec<String>) -> PathStep {
    PathStep::found(aux_verb_stem(probe.dictionary, probe.tokens, probe.function, unknown_words))
}

fn path_honorific_ni_naru(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    PathStep::found(honorific_ni_naru_stem(probe.dictionary, probe.tokens))
}

fn begins_seeming_tail(function: &[Token]) -> bool {
    seeming_head(function, 0).is_some()
        || function.first().is_some_and(|head| head.is_lemma(pos::AUX_VERB, "らしい"))
}

fn path_honorific_host(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    if !begins_seeming_tail(probe.function) {
        return PathStep::Next;
    }
    PathStep::found(honorific_row_host(probe.tokens).map(|host| host.stem))
}

fn excess_is_used_as_noun(function: &[Token]) -> bool {
    matches!(function, [particle]
        if particle.is_surface(pos::CASE_PARTICLE, "が")
            || particle.is_surface(pos::CASE_PARTICLE, "を")
            || particle.is_lemma(pos::BINDING_PARTICLE, "は")
            || particle.is_surface(pos::BINDING_PARTICLE, "も"))
}

fn path_sugi_nominal_single(probe: &PathProbe, unknown_words: &mut Vec<String>) -> PathStep {
    if let [base, sugi] = probe.tokens
        && sugi.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ")
    {
        if base.is(pos::VERB) && excess_is_used_as_noun(probe.function) {
            return PathStep::found(sugi_action_stem(
                probe.dictionary,
                std::slice::from_ref(base),
                unknown_words,
            ));
        }
        return PathStep::found(sugi_nominal_stem(
            probe.dictionary,
            std::slice::from_ref(base),
            probe.allow_sugi_nominal_extension,
        ));
    }
    PathStep::Next
}

fn path_sugi_nominal_extension(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    if probe.allow_sugi_nominal_extension
        && let [base_tokens @ .., sugi] = probe.tokens
        && base_tokens.len() > 1
        && sugi.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ")
    {
        return PathStep::found(sugi_nominal_stem(probe.dictionary, base_tokens, true));
    }
    PathStep::Next
}

fn path_sugi_action(probe: &PathProbe, unknown_words: &mut Vec<String>) -> PathStep {
    if let [before @ .., sugi] = probe.tokens
        && sugi.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "過ぎ")
    {
        return PathStep::Done(sugi_action_stem(probe.dictionary, before, unknown_words));
    }
    PathStep::Next
}

fn path_nagai_suru(probe: &PathProbe, _unknown_words: &mut Vec<String>) -> PathStep {
    if let [.., noun, _suru] = probe.tokens
        && is_suru_content(probe.tokens)
        && noun.surface.as_ref() == "長居"
    {
        return PathStep::found(Stem::from_rule_form("오래 머무르다", PredKind::Action));
    }
    PathStep::Next
}

fn plain_suru_suffix(tokens: &[Token]) -> &'static str {
    let becoming = tokens
        .len()
        .checked_sub(2)
        .and_then(|index| tokens.get(index))
        .is_some_and(|noun| semantic_class::has_base(&noun.lemma, SemClass::SahenBecoming));
    if becoming { BECOMING_SURU_SUFFIX } else { ACTIVE_SURU_SUFFIX }
}

fn path_suru(probe: &PathProbe, unknown_words: &mut Vec<String>) -> PathStep {
    if is_suru_content(probe.tokens) {
        return PathStep::Done(sahen_verb_stem(
            probe.dictionary,
            probe.tokens,
            unknown_words,
            plain_suru_suffix(probe.tokens),
            PredKind::Action,
            probe.voice,
            probe.role,
        ));
    }
    PathStep::Next
}

fn reads_dekiru_completion(tokens: &[Token]) -> bool {
    tokens
        .last()
        .is_some_and(|dekiru| dekiru.is_lemma(pos::VERB_NON_INDEPENDENT, DEKIRU_DOEDA))
}

fn path_dekiru(probe: &PathProbe, unknown_words: &mut Vec<String>) -> PathStep {
    if is_dekiru_content(probe.tokens) && reads_dekiru_completion(probe.tokens) {
        return PathStep::Done(sahen_verb_stem(
            probe.dictionary,
            probe.tokens,
            unknown_words,
            BECOMING_SURU_SUFFIX,
            PredKind::Action,
            probe.voice,
            StemRole::Base,
        ));
    }
    if is_dekiru_content(probe.tokens) {
        if let Some(stem) = aux_verb::verb_noun_potential_stem(probe.dictionary, probe.tokens) {
            return PathStep::Done(Some(stem));
        }
        return PathStep::Done(sahen_verb_stem(
            probe.dictionary,
            probe.tokens,
            unknown_words,
            "할 수 있",
            PredKind::Existence,
            probe.voice,
            StemRole::Base,
        ));
    }
    PathStep::Next
}

const COPULA_GLOSS_SUFFIX: &str = "이다";

fn appearance_nominal_stem(
    dictionary: &Dictionary,
    head: &Token,
    function: &[Token],
) -> Option<Stem> {
    let keys = [head.lemma.as_ref(), head.lemma_base(), head.surface.as_ref()];
    let rows_of = |pos: &'static str| {
        rows_over_keys(dictionary, head, keys, pos)
            .filter(|entry| !entry.shape.has(GlossShape::EMPTY))
            .filter(|entry| !entry.shape.has(GlossShape::PUNCT))
    };
    let rows = || rows_of("形状詞");
    if seq_prefix(function, APPEARANCE).is_none() {
        let adjective = ShapedAdjective::of_entry(head, rows().next()?)?;
        return adjective.stem_of_kind(PredKind::Descriptive);
    }
    match rows().find_map(|entry| ShapedAdjective::of_entry(head, entry)) {
        Some(adjective) if adjective.korean.ends_with(COPULA_GLOSS_SUFFIX) => {
            adjective.stem_of_kind(PredKind::Copula)
        }
        Some(adjective) => adjective.stem_of_kind(PredKind::Descriptive),
        None => {
            let usable = |e: &EntryRef<'_>| !e.shape.has(GlossShape::ADVERB_I);
            let entry = rows().find(usable).or_else(|| rows_of("名詞").find(usable))?;
            let copula = || {
                let na_like = head.is(pos::ADJECTIVAL_NOUN_LIKE)
                    || head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE);
                na_like.then(|| appearance_noun_copula_stem(entry)).flatten()
            };
            derived_adjective_stem(entry).or_else(copula)
        }
    }
}

const DERIVED_ADJECTIVE_SUFFIXES: [&str; 3] = ["스럽다", "롭다", "하다"];

fn derived_adjective_stem(entry: EntryRef<'_>) -> Option<Stem> {
    let adjective = DERIVED_ADJECTIVE_SUFFIXES
        .iter()
        .map(|suffix| format!("{}{suffix}", entry.korean))
        .find(|word| korean_predicate_pos::is_basic_adjective(word))?;
    let mut stem = Stem::from_dictionary_form(&adjective, PredKind::Descriptive)?;
    stem.lex.push(|| LexRecord::of_entry(SelectStage::PredicateStem, &entry, &adjective, None));
    Some(stem)
}

fn appearance_host<'t>(content: &'t [Token], function: &[Token]) -> Option<Cow<'t, Token>> {
    let [.., head] = content else { return None };
    if content.len() == 1 && head.is(pos::ADJECTIVAL_NOUN_LIKE) {
        return Some(Cow::Borrowed(head));
    }
    if seq_prefix(function, APPEARANCE).is_none() || !head.is(pos::NOUN_COMMON) {
        return None;
    }
    match content {
        [_] => Some(Cow::Borrowed(head)),
        [prefix, _] if prefix.is(pos::PREFIX) => {
            let surface = format!("{}{}", prefix.surface, head.surface);
            let lemma = format!("{}{}", prefix.lemma_base(), head.lemma_base());
            Some(Cow::Owned(Token::new(&surface, head.pos.as_str(), &lemma)))
        }
        _ => None,
    }
}

fn appearance_noun_copula_stem(entry: EntryRef<'_>) -> Option<Stem> {
    let copula = crate::hangul::concat(entry.korean, COPULA_GLOSS_SUFFIX);
    let mut stem = Stem::from_dictionary_form(&copula, PredKind::Copula)?;
    stem.lex.push(|| LexRecord::of_entry(SelectStage::PredicateStem, &entry, &copula, None));
    Some(stem)
}

fn head_dictionary_stem(probe: &PathProbe) -> Option<Stem> {
    let PathProbe { dictionary, tokens: content_tokens, voice, role, .. } = *probe;
    let head = content_tokens.last()?;
    if let Some(host) = appearance_host(content_tokens, probe.function) {
        return appearance_nominal_stem(dictionary, &host, probe.function);
    }
    if !head.is(pos::VERB) && !head.is(pos::ADJECTIVE) {
        return None;
    }
    if head.surface.as_ref() == "すみ" && head.lemma.as_ref() == "済む" {
        return None;
    }
    let inferred_kind = if head.is(pos::VERB) {
        PredKind::Action
    } else {
        PredKind::Descriptive
    };
    if let Some(entry) = godan_potential_dictionary_override(dictionary, head) {
        let kind = entry.kind.unwrap_or(inferred_kind);
        if !is_unusable_predicate_entry(entry, kind) {
            return Stem::from_entry(entry, kind);
        }
    }
    let row = match content_word_row(dictionary, head) {
        Some(row) => row,
        None => {
            if content_tokens.len() != 1 {
                return None;
            }
            if let Some(stem) = compound_verb_stem(dictionary, head) {
                return Some(if is_godan_potential(head) {
                    potential_stem(&stem)
                } else {
                    stem
                });
            }
            let entry = orth_base_entry(dictionary, head)
                .or_else(|| lookup_gap_word(dictionary, head))?;
            ContentRow::unchosen(entry)
        }
    };
    let kind = row.entry.kind.unwrap_or(inferred_kind);
    if is_unusable_predicate_entry(row.entry, kind) {
        return None;
    }
    let entry = row.realize();
    let head_is_potential = is_godan_potential(head);
    let korean_adjective =
        !head_is_potential && dictionary_reads_as_korean_adjective(role, voice, kind, entry);
    let stem = Stem::from_entry_korean(entry, kind, korean_adjective)?;
    let is_potential = head_is_potential
        && !tag_names_a_quality(head, kind)
        && !NON_VOLITIONAL_NARU_STEMS.contains(&stem.text.as_str());
    Some(if is_potential { potential_stem(&stem) } else { stem })
}

fn tag_names_a_quality(head: &Token, kind: PredKind) -> bool {
    !head.lemma.sense_tail().is_empty() && kind == PredKind::Descriptive
}
