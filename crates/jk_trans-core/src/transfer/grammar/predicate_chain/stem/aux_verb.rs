use std::borrow::Cow;
use crate::token::joined_surface;
use crate::transfer::grammar::nominal_chain::{
    joined_shaped_tail_start, prefixed_shaped_head, shaped_adjective,
};
use super::*;

pub mod compound_layer;

enum AuxStep {
    Skip,
    Done(Option<Stem>),
}

struct AuxProbe<'a> {
    dictionary: &'a Dictionary,
    aux: &'a Token,
    aux_lemma: &'a str,
    base_tokens: &'a [Token],
    base: &'a Token,
    function: &'a [Token],
}

type AuxStage = fn(&AuxProbe, &mut Vec<String>) -> AuxStep;

static AUX_STAGES: [(&str, AuxStage); 12] = [
    ("nai_sugiru", try_nai_sugiru),
    ("mushi_nai_sugiru", try_mushi_nai_sugiru),
    ("easy_hard_sugiru", try_easy_hard_sugiru),
    ("adjectival_noun_sugiru", try_adjectival_noun_sugiru),
    ("require_stem_shape", try_require_stem_shape),
    ("nasaru_honorific", try_nasaru_honorific),
    ("kudasaru_koshi", try_kudasaru_koshi),
    ("compound_lookup", try_compound_lookup),
    ("gated_compound", try_gated_compound),
    ("noun_first", try_noun_first),
    ("verb_stem_layer", try_verb_stem_layer),
    ("noun_fallback", try_noun_fallback),
];

fn nai_adjective_stem(dictionary: &Dictionary, prefix: &[Token]) -> Option<Stem> {
    let surface = format!("{}ない", joined_surface(prefix));
    let entry = dictionary
        .lookup(&surface, "形容詞")
        .and_then(|entry| accept_content_entry(entry, &surface))
        .filter(|entry| entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT))?;
    let stem = Stem::from_entry(entry, PredKind::Descriptive)?;
    Some(mark_lexical_negation(stem))
}

fn honorific_sahen_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    unknown_words: &mut Vec<String>,
) -> Option<Stem> {
    let plain = sahen_verb_stem(
        dictionary,
        content_tokens,
        unknown_words,
        "하",
        PredKind::Action,
        VoiceTail::Absent,
        StemRole::Base,
    )?;
    Some(honorific_si_stem(&plain))
}

fn humble_suru_noun_verb(dictionary: &Dictionary, aux_lemma: &str, base_tokens: &[Token]) -> Option<Token> {
    let [prefix, noun] = base_tokens else {
        return None;
    };
    if !semantic_class::has(aux_lemma, SemClass::SuruAuxLemma) {
        return None;
    }
    humble_noun_verb(dictionary, prefix, noun)
}

fn humble_noun_verb(dictionary: &Dictionary, prefix: &Token, noun: &Token) -> Option<Token> {
    if !prefix.is_go_prefix() || is_suru_capable_noun(noun) {
        return None;
    }
    crate::transfer::bunsetsu::known_humble_verb(Some(dictionary), noun)
}

pub(super) fn verb_noun_potential_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
) -> Option<Stem> {
    let verb = match content_tokens {
        [prefix, noun, _dekiru] => humble_noun_verb(dictionary, prefix, noun)?,
        [noun, _dekiru] if !is_suru_capable_noun(noun) => {
            crate::transfer::bunsetsu::known_humble_verb(Some(dictionary), noun)?
        }
        _ => return None,
    };
    let row = content_word_row(dictionary, &verb)?;
    let kind = row.entry.kind.unwrap_or(PredKind::Action);
    if is_unusable_predicate_entry(row.entry, kind) {
        return None;
    }
    Stem::from_entry(row.realize(), kind).map(|stem| potential_stem(&stem))
}

pub fn aux_verb_stem(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &[Token],
    unknown_words: &mut Vec<String>,
) -> Option<Stem> {
    let aux = content_tokens.last()?;
    if !aux.is(pos::VERB_NON_INDEPENDENT) {
        return None;
    }
    let aux_lemma = aux.lemma_before_choice();
    if !is_compound_aux_lemma(aux_lemma) {
        return None;
    }
    let dasu_potential = aux_lemma == "出す" && !aux.conjugation_type.is(ctype::GODAN);
    if dasu_potential {
        return dasu_potential_compound_stem(dictionary, content_tokens)
            .map(|stem| potential_stem(&stem));
    }
    if content_tokens.len() < 2 {
        return None;
    }
    let base_tokens = &content_tokens[..content_tokens.len() - 1];
    let base = base_tokens.last()?;
    if semantic_class::has(aux_lemma, SemClass::PcAuxVerbStem) {
        let is_goran = base.is_lemma(pos::NOUN, "御覧");
        let takes_honorific_noun = (is_goran || is_suru_capable_noun(base)) && (aux_lemma != "為さる" || is_goran);
        if takes_honorific_noun {
            return honorific_noun_stem(dictionary, base, aux, aux_lemma, is_goran, function);
        }
    }
    if aux_lemma == "為さる"
        && let Some(stem) = honorific_sahen_stem(dictionary, content_tokens, unknown_words)
    {
        return Some(stem);
    }
    let humble_noun_verb = humble_suru_noun_verb(dictionary, aux_lemma, base_tokens);
    let base = humble_noun_verb.as_ref().unwrap_or(base);
    let probe = AuxProbe { dictionary, aux, aux_lemma, base_tokens, base, function };
    AUX_STAGES
        .iter()
        .find_map(|(_, stage)| match stage(&probe, unknown_words) {
            AuxStep::Skip => None,
            AuxStep::Done(stem) => Some(stem),
        })
        .flatten()
}

impl AuxProbe<'_> {
    fn is_verb_renyou(&self) -> bool {
        self.base.is(pos::VERB) && self.base.has_continuative_surface()
    }

    fn is_adj_stem_sugiru(&self) -> bool {
        (self.base.is(pos::ADJECTIVE) || self.base.is_nai_adjective())
            && self.base.form.is_plain(JaForm::Stem)
            && self.aux_lemma == "過ぎる"
    }

    fn aux_potential(&self) -> bool {
        self.aux.conjugation_type.is(ctype::SHIMO_ICHIDAN)
            && CommonList::ExhaustiveAuxVerbs.contains(self.aux_lemma)
            && !is_e_row_ichidan_lemma(self.aux_lemma)
    }

    fn prefer_noun_first(&self) -> bool {
        self.aux_lemma == "出来る"
            || (semantic_class::has(self.aux_lemma, SemClass::PcNounTryAuxLemma) && self.base.lemma.as_ref() == "願う")
    }

    fn base_surface(&self) -> Cow<'_, str> {
        joined_surface(self.base_tokens)
    }

    fn native_sahen_verb(&self, noun: &str) -> Option<Stem> {
        let host = SahenHostTokens::split(self.base_tokens);
        sahen_lexical_verb_stem(self.dictionary, &host, noun, VoiceTail::Absent)
            .filter(|verb| !verb.text.ends_with(['하', '되']))
    }

    fn try_noun(&self) -> Option<Stem> {
        let surface = self.base_surface();
        let entry = self
            .dictionary
            .phrase(&surface)
            .or_else(|| self.dictionary.lookup(&surface, &self.base.pos))
            .and_then(|entry| accept_content_entry(entry, &surface))
            .filter(|entry| entry.shape.has(GlossShape::HANGUL) && !entry.shape.has(GlossShape::PREDICATE))?;
        let noun = entry.korean;
        Some(match self.aux_lemma {
            "出来る" => {
                if let Some(verb) = self.native_sahen_verb(noun) {
                    return Some(sahen_potential_stem(&verb));
                }
                let text = format!("{noun}할 수 있");
                Stem::regular(text, PredKind::Existence).marked(PredOp::Potential { sahen: true })
            }
            _ => Stem::regular(format!("{noun}하"), PredKind::Action),
        })
    }

    fn sahen_base_stem(&self, unknown_words: &mut Vec<String>) -> Option<Stem> {
        let aux_handled_above = self.aux_lemma == "頂く"
            || crate::transfer::rewrite_table::CommonList::SahenLightVerbs.contains(self.aux_lemma);
        if !aux_handled_above
            && self.base.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
            && is_suru_content(self.base_tokens)
        {
            sahen_verb_stem(
                self.dictionary,
                self.base_tokens,
                unknown_words,
                "하",
                PredKind::Action,
                VoiceTail::Absent,
                StemRole::Base,
            )
        } else {
            None
        }
    }

    fn inner_compound_stem(&self, unknown_words: &mut Vec<String>) -> Option<Stem> {
        if self.base_tokens.len() >= 2
            && self.base.is(pos::VERB_NON_INDEPENDENT)
            && is_compound_aux_lemma(self.base.lemma_before_choice())
            && !semantic_class::has(self.base.lemma_before_choice(), SemClass::HonorificAuxVerb)
        {
            aux_verb_stem(
                self.dictionary,
                self.base_tokens,
                std::slice::from_ref(self.aux),
                unknown_words,
            )
        } else {
            None
        }
    }

    fn base_lookup_stem(&self) -> Option<Stem> {
        let row = content_word_row(self.dictionary, self.base)?;
        let inferred_kind = if self.base.is(pos::VERB) {
            PredKind::Action
        } else {
            PredKind::Descriptive
        };
        let kind = row.entry.kind.unwrap_or(inferred_kind);
        if is_unusable_predicate_entry(row.entry, kind) {
            return None;
        }
        let entry = row.realize();
        Stem::from_entry(entry, kind)
    }
}

fn try_nai_sugiru(p: &AuxProbe, unknown_words: &mut Vec<String>) -> AuxStep {
    let base = p.base;
    if p.aux_lemma == "過ぎる"
        && base.is_lemma(pos::AUX_VERB, "ない")
        && let [prefix @ .., _nai] = p.base_tokens
        && !prefix.is_empty()
    {
        if let Some(stem) = nai_adjective_stem(p.dictionary, prefix) {
            return AuxStep::Done(Some(stem.with_prefix("너무 ")));
        }
        let Some(mut inner) = predicate_stem(p.dictionary, prefix, unknown_words) else {
            return AuxStep::Done(None);
        };
        if inner.text.is_empty() && matches!(prefix, [suru] if suru.is_lemma(pos::VERB, "為る")) {
            inner = Stem::new("하", PredKind::Action);
        }
        let negated = lexical_negation_stem(&inner, UnknownStem::Moreu)
            .unwrap_or_else(|| negate_stem_layered(&inner));
        return AuxStep::Done(Some(negated.with_prefix("너무 ")));
    }
    AuxStep::Skip
}

fn try_mushi_nai_sugiru(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.aux_lemma == "過ぎる"
        && p.base.is_nai_adjective()
        && p.base.form.is_plain(JaForm::Stem)
        && p.base_tokens.len() >= 2
        && let [prefix @ .., _nai] = p.base_tokens
    {
        if let Some(stem) = moushiwake_nai_stem(p.base_tokens) {
            return AuxStep::Done(Some(mark_lexical_negation(stem).with_prefix("너무 ")));
        }
        if let Some(stem) = nai_adjective_stem(p.dictionary, prefix) {
            return AuxStep::Done(Some(stem.with_prefix("너무 ")));
        }
    }
    AuxStep::Skip
}

fn try_easy_hard_sugiru(p: &AuxProbe, unknown_words: &mut Vec<String>) -> AuxStep {
    if p.aux_lemma == "過ぎる"
        && is_easy_hard_suffix(p.base)
        && let [prefix @ .., _easy] = p.base_tokens
        && !prefix.is_empty()
    {
        let Some(inner) = predicate_stem(p.dictionary, prefix, unknown_words) else {
            return AuxStep::Done(None);
        };
        return AuxStep::Done(Some(easy_hard_stem(&inner, p.base).with_prefix("너무 ")));
    }
    AuxStep::Skip
}

fn adjectival_noun_sugiru_stem(p: &AuxProbe) -> Option<Stem> {
    let base = p.base;
    let row = content_word_row(p.dictionary, base)?;
    if row.entry.shape.has(GlossShape::EMPTY) || row.entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    let entry = row.realize();
    let mut korean = entry.korean.to_owned();
    if p.base_tokens.len() > 1 {
        let surface = p.base_surface();
        if let Some(whole) = p
            .dictionary
            .lookup(&surface, &base.pos)
            .and_then(|whole| accept_content_entry(whole, &surface))
        {
            korean = whole.korean.to_owned();
        } else if let Some(prefix) = nominal_prefix_korean(p.dictionary, &p.base_tokens[..p.base_tokens.len() - 1])
            && !korean.contains(prefix.as_str())
        {
            korean = format!("{prefix} {korean}");
        }
    }
    let stem = if let Some(root) = gloss_shape::copula_root(&korean) {
        Stem::regular(format!("{root}이"), PredKind::Copula)
    } else if gloss_shape::is_predicate(&korean) {
        let kind = if gloss_shape::is_a_hada(&korean) {
            PredKind::Action
        } else {
            PredKind::Descriptive
        };
        Stem::from_dictionary_form_with(&korean, kind, entry.conj)?
    } else {
        nominal_adjective_stem(&korean)?
    };
    Some(stem.with_prefix("너무 "))
}

fn joined_shaped_sugiru_stem(p: &AuxProbe, tail_start: usize) -> Option<Stem> {
    let (lead, joined) = p.base_tokens.split_at(tail_start);
    let stem = shaped_adjective(p.dictionary, &prefixed_shaped_head(joined)?)?.stem()?;
    let described = match join_nominal_words(&translate_content_words(p.dictionary, lead)) {
        Some(noun) if !lead.is_empty() => stem.with_prefix(&format!("{noun} ")),
        _ => stem,
    };
    Some(described.with_prefix("너무 "))
}

fn try_adjectival_noun_sugiru(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.aux.is_sugi_aux_verb()
        && let Some(tail_start) = joined_shaped_tail_start(p.dictionary, p.base_tokens)
    {
        return AuxStep::Done(joined_shaped_sugiru_stem(p, tail_start));
    }
    let adjectival = p.base.is(pos::ADJECTIVAL_NOUN_GENERAL) || p.base.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE);
    if adjectival && p.aux_lemma == "過ぎる" {
        return AuxStep::Done(adjectival_noun_sugiru_stem(p));
    }
    AuxStep::Skip
}

fn try_require_stem_shape(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if !p.is_verb_renyou() && !p.is_adj_stem_sugiru() {
        return AuxStep::Done(None);
    }
    AuxStep::Skip
}

fn try_nasaru_honorific(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.aux_lemma == "為さる"
        && let [prefix, verb] = p.base_tokens
        && prefix.is_go_prefix()
        && verb.is(pos::VERB)
        && verb.form.is_stem_continuative()
    {
        let command = p.aux.form.is(JaForm::Imperative)
            || p.function
                .first()
                .is_some_and(|head| head.is_masu() && head.form.is(JaForm::Imperative));
        let stem = if !command {
            honorific_renyou_stem(p.dictionary, prefix, verb)
        } else if semantic_class::has_exact_lemma(verb, SemClass::KaeruModoruLemma) {
            Some(Stem::new("어서 오", PredKind::Action))
        } else {
            None
        };
        if stem.is_some() {
            return AuxStep::Done(stem);
        }
    }
    AuxStep::Skip
}

fn try_kudasaru_koshi(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    let comes_honored =
        semantic_class::has(p.aux_lemma, SemClass::StemKudasaruNaruLemma) || p.aux_lemma == "頂く";
    if comes_honored
        && let [prefix, base] = p.base_tokens
        && prefix.is_go_prefix()
        && base.lemma.as_ref() == "越す"
        && base.surface.as_ref() == "越し"
    {
        let base_stem = Stem::new("오", PredKind::Action);
        let stem = compound_layer::compound_layer_stem(p, &base_stem).unwrap_or(base_stem);
        return AuxStep::Done(Some(stem));
    }
    AuxStep::Skip
}

fn try_compound_lookup(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.is_verb_renyou() && semantic_class::has(p.aux_lemma, SemClass::PcNewCompoundLookupLemma) {
        let compound_surface = format!("{}{}", p.base_surface(), p.aux_lemma);
        let compound_entry = p
            .dictionary
            .lookup(&compound_surface, &p.base.pos)
            .and_then(|entry| accept_content_entry(entry, &compound_surface))
            .filter(|entry| entry.shape.has(GlossShape::PREDICATE) && !entry.shape.has(GlossShape::PUNCT));
        if let Some(entry) = compound_entry
            && let Some(stem) = Stem::from_entry(entry, PredKind::Action)
        {
            return AuxStep::Done(Some(stem));
        }
    }
    AuxStep::Skip
}

fn try_gated_compound(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.is_verb_renyou() && is_gated_compound_aux_lemma(p.aux_lemma) {
        let v1_surface = p.base_surface();
        if let Some(JoinedCompound { entry, via_potential }) =
            joined_compound_verb_match(p.dictionary, &v1_surface, p.aux)
            && let kind = entry.kind.unwrap_or(PredKind::Action)
            && !is_unusable_predicate_entry(entry, kind)
            && let Some(stem) = Stem::from_entry(entry, kind)
        {
            let potential = via_potential || p.aux_potential();
            let stem = if potential {
                potential_stem(&stem)
            } else {
                compound_layer::mark_lexical_potential(p, stem)
            };
            return AuxStep::Done(Some(stem));
        }
    }
    AuxStep::Skip
}

fn try_noun_first(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if p.prefer_noun_first()
        && let Some(stem) = p.try_noun()
    {
        return AuxStep::Done(Some(stem));
    }
    AuxStep::Skip
}

fn try_verb_stem_layer(p: &AuxProbe, unknown_words: &mut Vec<String>) -> AuxStep {
    let sahen_base_stem = p.sahen_base_stem(unknown_words);
    let inner_compound = p.inner_compound_stem(unknown_words);
    let verb_stem = inner_compound.or(sahen_base_stem).or_else(|| p.base_lookup_stem());
    match verb_stem {
        Some(base_stem) => AuxStep::Done(compound_layer::compound_layer_stem(p, &base_stem)),
        None => AuxStep::Skip,
    }
}

fn try_noun_fallback(p: &AuxProbe, _unknown_words: &mut Vec<String>) -> AuxStep {
    if !p.prefer_noun_first() && semantic_class::has(p.aux_lemma, SemClass::PcNounTryAuxLemma) {
        return AuxStep::Done(p.try_noun());
    }
    AuxStep::Skip
}
