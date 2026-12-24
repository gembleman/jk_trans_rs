use crate::token::{ctype, pos, CopulaForm};
use crate::ja_form::{CForm, JaForm};
use super::*;
use crate::transfer::boundary::MarkEvidence;
use crate::transfer::context::punct::is_sentence_end_surface;
use crate::semantic_class::{self, SemClass};

pub const DROP_MERGE_TAIL: [&str; 2] = ["merge_tail", "merge_dots"];
pub const DROP_TTO: [&str; 2] = ["tto", "tto_dots"];
pub const DROP_MEIWAKU: [&str; 2] = ["meiwaku", "meiwaku"];

pub fn tag_dropped_mark(token: &mut Token, tags: [&'static str; 2]) {
    if MarkEvidence::of(token).punctuation_text().is_some() {
        let is_comma = token.is(pos::COMMA);
        token.mark.drop = Some(tags[usize::from(!is_comma)]);
        token.mark.drop_mark = token.surface.chars().find(|&c| c != 'ー').unwrap_or_default();
        token.mark.drop_len = u8::try_from(token.surface.chars().filter(|&c| c != 'ー').count()).unwrap_or(u8::MAX);
    }
}

pub mod merge;

pub use merge::merge_broken_copula_marks;

pub fn masu_tail_text(tail: &str) -> bool {
    semantic_class::has(tail, SemClass::RepairMasuTail)
}

pub fn polite_split_tail(tail: &str) -> bool {
    masu_tail_text(tail) || semantic_class::has(tail, SemClass::RepairPoliteSplitTail)
}

pub(super) fn is_predicate_word(token: &Token) -> bool {
    token.is(pos::VERB)
        || token.is(pos::ADJECTIVE)
        || (token.is(pos::AUX_VERB) && !token.has_da_or_desu_lemma())
}

fn is_sou_adverb(token: &Token) -> bool {
    token.is(pos::ADVERB) && token.surface.as_ref() == "そう"
}

fn starts_clause(tokens: &[Token], index: usize) -> bool {
    tokens[..index]
        .iter()
        .rev()
        .find(|token| !token.is_vacant())
        .is_none_or(|before| before.is(pos::SUPPLEMENTARY_SYMBOL))
}

fn is_sou_response_host(tokens: &[Token], index: usize) -> bool {
    is_sou_adverb(&tokens[index - 1]) && starts_clause(tokens, index - 1)
}

fn is_copula_tail_host(tokens: &[Token], index: usize) -> bool {
    tokens[index - 1].is_nominal_word() || is_sou_response_host(tokens, index)
}

fn is_nominal_or_bakari_host(token: &Token) -> bool {
    token.is_nominal_word()
        || token.is(pos::ADJECTIVAL_NOUN)
        || (token.is(pos::ADVERBIAL_PARTICLE)
            && semantic_class::has_sym(token.surface.sym(), SemClass::ParticleBakariSurface))
}

fn is_renyou_verb_host(token: &Token) -> bool {
    (token.is(pos::VERB) || (token.is(pos::AUX_VERB) && !token.is_da_or_desu_aux()))
        && token.form.is(JaForm::Continuative)
        && token.form != CForm::CONTINUATIVE_FUSION
}

fn is_single_comma_run(tokens: &[Token], index: usize, run_len: usize) -> bool {
    run_len == 1 && tokens[index].is(pos::COMMA)
}

fn question_after_break_marks(tokens: &[Token], end: usize) -> bool {
    tokens[end..]
        .iter()
        .find(|token| !is_break_mark_token(token))
        .is_some_and(|token| token.is_question_mark())
}

pub fn nonpolite_split_tail(tokens: &[Token], index: usize, tail: &str) -> bool {
    let host = &tokens[index - 1];
    if is_copula_tail_host(tokens, index) {
        let modified = index >= 2
            && (tokens[index - 2].is(pos::VERB) || tokens[index - 2].is(pos::ADJECTIVE) || tokens[index - 2].is(pos::AUX_VERB));
        let predicative = host.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
            || host.surface.as_ref() == "なん"
            || (tail == "を" && host.surface.as_ref() == "こと");
        return !modified
            && !predicative
            && semantic_class::has(tail, SemClass::RepairNonpoliteCopulaTail);
    }
    host.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(host.surface.sym(), SemClass::TeDeSurface)
        && semantic_class::has(tail, SemClass::RuTaSurface)
}

fn janai_broken_tail_ok(tail: &str) -> bool {
    let negative = semantic_class::starts_with_class(tail, SemClass::RepairJanaiPrefix);
    negative && !janai_tail_excluded(tail)
}

pub fn janai_tail_excluded(tail: &str) -> bool {
    semantic_class::has(tail, SemClass::RepairJanaiExcludedTail)
        || tail.char_indices().any(|(start, _)| {
            semantic_class::starts_with_class(&tail[start..], SemClass::RepairJanaiExcludedPart)
        })
}

pub fn is_stretch_char(c: char) -> bool {
    "っッー〜~ぁぃぅぇぉァィゥェォ".contains(c)
}

struct BrokenTailCase<'a> {
    tokens: &'a [Token],
    index: usize,
    run_len: usize,
    end: usize,
    tail: &'a str,
    stretched: bool,
    dictionary: &'a Dictionary,
    host: &'a Token,
    tail_start: usize,
}

impl BrokenTailCase<'_> {
    fn is_copula_host(&self) -> bool {
        self.host.is_da_or_desu_aux()
    }

    fn host_final(&self) -> bool {
        let host = self.host;
        let form = host.form;
        is_predicate_word(host)
            && !host.conjugation_type.is(ctype::CLASSICAL)
            && (form.is(JaForm::Terminal)
                || form.is(JaForm::Adnominal)
                || form.is(JaForm::Imperative)
                || form.is(JaForm::Volitional))
    }

    fn copula_final(&self) -> bool {
        self.is_copula_host() && self.host.form.is(JaForm::Terminal)
    }

    fn renyou(&self) -> bool {
        is_renyou_verb_host(self.host)
    }

    fn noun(&self) -> bool {
        self.host.is_nominal_word()
    }

    fn adverb(&self) -> bool {
        self.host.is(pos::ADVERB)
    }

    fn te_host(&self) -> bool {
        self.host.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(self.host.surface.sym(), SemClass::TeDeSurface)
            && self.index >= 2
            && (self.tokens[self.index - 2].is(pos::VERB)
                || self.tokens[self.index - 2].is(pos::ADJECTIVE)
                || self.tokens[self.index - 2].is(pos::AUX_VERB))
    }

    fn masu_tail(&self) -> bool {
        let first = &self.tokens[self.tail_start];
        first.is(pos::AUX_VERB) && first.lemma.as_ref() == "ます"
    }

    fn na_ok(&self) -> bool {
        let host = self.host;
        host.form.is(JaForm::Imperative)
            || host.is(pos::ADJECTIVE)
            || (host.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(host, SemClass::RepairNaOkAuxLemma))
    }

    fn ta_is_past(&self) -> bool {
        self.tail == "た"
            && !self.tokens.get(self.end).is_some_and(|next| next.surface.starts_with('ぃ'))
    }

    fn single_comma(&self) -> bool {
        is_single_comma_run(self.tokens, self.index, self.run_len)
    }

    fn question_follows(&self) -> bool {
        question_after_break_marks(self.tokens, self.end)
    }

    fn after_kuraigurai(&self) -> bool {
        self.index >= 2
            && semantic_class::has_sym(
                self.tokens[self.index - 2].surface.sym(),
                SemClass::KuraiSurface,
            )
    }
}

type BrokenTailStage = fn(&BrokenTailCase<'_>) -> bool;

static BROKEN_TAIL_EXTRA_STAGES: [BrokenTailStage; 15] = [
    extra_final_particle,
    extra_final_na,
    extra_masu_continuation,
    extra_te_host_tail,
    extra_renyou_past_or_te,
    extra_adjective_sokuonbin_past,
    extra_stretched_conjunction,
    extra_final_conjunction_or_dake,
    extra_noun_copula_tail,
    extra_noun_adverb_dake,
    extra_adverb_copula_tail,
    extra_janai_question,
    extra_noun_case_particle,
    extra_datta_tail,
    extra_final_dake_bakari,
];

fn extra_final_particle(case: &BrokenTailCase<'_>) -> bool {
    case.host_final()
        && semantic_class::has(case.tail, SemClass::RepairFinalParticleTail)
}

fn extra_final_na(case: &BrokenTailCase<'_>) -> bool {
    case.host_final()
        && case.na_ok()
        && semantic_class::has(case.tail, SemClass::RepairNaNaaTail)
}

fn extra_masu_continuation(case: &BrokenTailCase<'_>) -> bool {
    case.renyou() && case.masu_tail() && case.tail.starts_with("ま")
}

fn extra_te_host_tail(case: &BrokenTailCase<'_>) -> bool {
    case.te_host()
        && semantic_class::has(case.tail, SemClass::RepairTeHostTail)
}

fn extra_renyou_past_or_te(case: &BrokenTailCase<'_>) -> bool {
    case.renyou()
        && (case.ta_is_past() || (case.tail == "て" && case.host.form.is_plain(JaForm::Continuative)))
}

fn extra_adjective_sokuonbin_past(case: &BrokenTailCase<'_>) -> bool {
    case.host.is(pos::ADJECTIVE) && case.host.form == CForm::CONTINUATIVE_SOKUONBIN && case.ta_is_past()
}

fn extra_stretched_conjunction(case: &BrokenTailCase<'_>) -> bool {
    case.stretched
        && semantic_class::has(case.tail, SemClass::RepairStretchedConjTail)
        && (case.host_final() || (case.copula_final() && !case.after_kuraigurai()))
}

fn extra_final_conjunction_or_dake(case: &BrokenTailCase<'_>) -> bool {
    case.host_final()
        && !case.stretched
        && ((!case.single_comma() && semantic_class::has(case.tail, SemClass::RepairKaraKedoTail))
            || semantic_class::has(case.tail, SemClass::RepairDakeTail))
}

fn extra_noun_copula_tail(case: &BrokenTailCase<'_>) -> bool {
    case.noun()
        && (case.question_follows() || !case.tail.contains('か'))
        && semantic_class::has(case.tail, SemClass::RepairNounCopulaTail)
}

fn extra_noun_adverb_dake(case: &BrokenTailCase<'_>) -> bool {
    (case.noun() || case.adverb())
        && semantic_class::has(case.tail, SemClass::RepairNounAdverbDakeTail)
}

fn extra_adverb_copula_tail(case: &BrokenTailCase<'_>) -> bool {
    case.adverb()
        && semantic_class::has(case.tail, SemClass::RepairAdverbCopulaTail)
        && case.dictionary.lookup(case.host.surface.as_ref(), "形状詞").is_some()
}

fn extra_janai_question(case: &BrokenTailCase<'_>) -> bool {
    if !(case.noun() || case.host.is(pos::ADJECTIVAL_NOUN)) || case.stretched {
        return false;
    }
    let Some(rest) = case.tail.strip_prefix("じゃ") else {
        return false;
    };
    rest.starts_with("ないですか")
        && janai_broken_tail_ok(rest)
        && case.tokens[case.tail_start].surface.as_ref() == "じゃ"
        && case.tokens[case.tail_start + 1..case.end].first().is_some_and(|nai| nai.is(pos::ADJECTIVE))
}

fn extra_noun_case_particle(case: &BrokenTailCase<'_>) -> bool {
    case.noun() && semantic_class::has(case.tail, SemClass::RepairNounCaseTail)
}

fn extra_datta_tail(case: &BrokenTailCase<'_>) -> bool {
    let datta_rest = case.tail.strip_prefix("だった").unwrap_or("");
    let datta_listed = semantic_class::has(datta_rest, SemClass::RepairDattaRest);
    let nominal_listed = (case.noun() || case.host.is(pos::ADJECTIVAL_NOUN)) && datta_listed;
    let demonstrative_adverb = case.adverb()
        && semantic_class::has_sym(case.host.surface.sym(), SemClass::SooKooAaAdverb);
    (nominal_listed || demonstrative_adverb)
        && !case.stretched
        && case.end - case.tail_start > 2
        && is_datta_tail(case.tokens, case.tail_start)
}

fn extra_final_dake_bakari(case: &BrokenTailCase<'_>) -> bool {
    case.host_final()
        && semantic_class::has(case.tail, SemClass::RepairFinalDakeBakariTail)
}

pub fn broken_tail_extra_ok(
    tokens: &[Token],
    index: usize,
    run_len: usize,
    end: usize,
    tail: &str,
    stretched: bool,
    dictionary: &Dictionary,
) -> bool {
    let host = &tokens[index - 1];
    let tail_start = index + run_len;
    if tail.is_empty() || host.is_vacant() || end <= tail_start {
        return false;
    }
    let case = BrokenTailCase { tokens, index, run_len, end, tail, stretched, dictionary, host, tail_start };
    if tail.starts_with("だけ") && !tokens[tail_start].is(pos::PARTICLE) {
        return false;
    }
    BROKEN_TAIL_EXTRA_STAGES.iter().any(|stage| stage(&case))
}

struct WideCase<'a> {
    tokens: &'a [Token],
    index: usize,
    run_len: usize,
    end: usize,
    tail: &'a str,
    host: &'a Token,
}

impl WideCase<'_> {
    fn single_comma(&self) -> bool {
        is_single_comma_run(self.tokens, self.index, self.run_len)
    }

    fn comma_follows(&self) -> bool {
        self.tokens.get(self.end).is_some_and(|next| next.is(pos::COMMA))
    }

    fn comma_between_commas(&self) -> bool {
        self.single_comma() && self.comma_follows()
    }

    fn na_no_ni_ok(&self) -> bool {
        self.tail == "なのに"
            && is_nominal_or_bakari_host(self.host)
            && !self.host.is_vacant()
            && !self.comma_between_commas()
    }

    fn maybe(&self) -> bool {
        let shire_after = self.tokens[self.end..]
            .iter()
            .find(|token| !is_break_mark_token(token))
            .is_some_and(|token| token.is(pos::VERB) && token.lemma.as_ref() == "知れる");
        (semantic_class::has(self.tail, SemClass::WonderKamoText) || self.tail.starts_with("かもしれ"))
            && !shire_after
    }

    fn maybe_or_ga(&self) -> bool {
        !self.single_comma() && (self.maybe() || self.tail == "が")
    }

    fn kashira_tail(&self) -> bool {
        semantic_class::has(self.tail, SemClass::RepairKanaKashiraTail)
    }

    fn nominal_ok(&self) -> bool {
        let stop_follows = self
            .tokens
            .get(self.end)
            .is_some_and(|next| is_sentence_end_surface(next.surface.as_ref()));
        !self.single_comma() || stop_follows
    }

    fn no_host(&self) -> bool {
        let host = self.host;
        host.is(pos::PARTICLE)
            && host.surface.as_ref() == "の"
            && self.index >= 2
            && (self.tokens[self.index - 2].is(pos::NOUN)
                || self.tokens[self.index - 2].is(pos::ADJECTIVAL_NOUN)
                || self.tokens[self.index - 2].is(pos::AUX_VERB))
    }

    fn predicate_verdict(&self) -> Option<bool> {
        let host = self.host;
        let form = host.form;
        let host_final = is_predicate_word(host)
            && !host.conjugation_type.is(ctype::CLASSICAL)
            && (form.is(JaForm::Terminal) || form.is(JaForm::Adnominal));
        if host_final {
            if semantic_class::has(self.tail, SemClass::RepairPredicateNoTail) {
                return Some(true);
            }
            return Some(self.maybe_or_ga());
        }
        if is_renyou_verb_host(host) && self.tail == "て" {
            return Some(true);
        }
        if host.is_da_or_desu_aux() && form.is(JaForm::Terminal) {
            return Some(self.maybe_or_ga());
        }
        None
    }

    fn nominal_verdict(&self) -> Option<bool> {
        let host = self.host;
        if self.no_host() || host.is(pos::ADJECTIVAL_NOUN) || host.is(pos::SUFFIX_ADJECTIVAL_NOUN) {
            return Some(self.maybe() && self.nominal_ok());
        }
        if host.is_nominal_word() {
            return Some((self.maybe() || self.kashira_tail()) && self.nominal_ok());
        }
        None
    }

    fn adverb_verdict(&self) -> Option<bool> {
        let host = self.host;
        (host.is(pos::ADVERB) && host.is_deictic_adverb_surface()).then(|| {
            self.maybe()
                || self.kashira_tail()
                || (self.tail == "か" && question_after_break_marks(self.tokens, self.end))
        })
    }
}

pub fn broken_tail_wide_ok(
    tokens: &[Token],
    index: usize,
    run_len: usize,
    end: usize,
    tail: &str,
    stretched: bool,
) -> bool {
    let case = WideCase { tokens, index, run_len, end, tail, host: &tokens[index - 1] };
    if case.na_no_ni_ok() {
        return true;
    }
    if stretched || tail.is_empty() || case.host.is_vacant() || case.comma_between_commas() {
        return false;
    }
    case.predicate_verdict()
        .or_else(|| case.nominal_verdict())
        .or_else(|| case.adverb_verdict())
        .unwrap_or(false)
}

pub fn is_datta_tail(tokens: &[Token], start: usize) -> bool {
    tokens[start].is_copula(CopulaForm::PlainPast)
        && tokens.get(start + 1).is_some_and(|ta| ta.is_ta_aux() && ta.surface.as_ref() == "た")
}
