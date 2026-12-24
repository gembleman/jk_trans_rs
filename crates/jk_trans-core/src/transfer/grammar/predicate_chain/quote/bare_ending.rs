use crate::transfer::inflection::{BARE_COMMAND_RULE, InflectionRole};
use super::*;

#[derive(Clone, Copy)]
struct BareProbe<'a> {
    stem: &'a Stem,
    input: &'a ChainInput<'a>,
    polite: bool,
}

type BareStage = fn(&BareProbe) -> Option<(Stem, Inflection)>;

static BARE_STAGES: [(&str, BareStage); 10] = [
    ("koso_realis", try_koso_realis),
    ("ku_gohou", try_ku_gohou),
    ("colloquial_invitation", try_colloquial_invitation),
    ("imperative", try_imperative),
    ("adj_karou", try_adj_karou),
    ("verb_you_guess", try_verb_you_guess),
    ("volitional", try_volitional),
    ("yoru_infinitive", try_yoru_infinitive),
    ("kansuru_comma", try_kansuru_comma),
    ("itadaki_renyou", try_itadaki_renyou),
];

impl BareProbe<'_> {
    fn has_form(&self, form: JaForm) -> bool {
        self.input.head_cform().is_some_and(|cform| cform.is(form))
    }

    fn plain(&self, ending: FrameEnding, rule_id: &'static str) -> Option<(Stem, Inflection)> {
        let inflection = Inflection::plain(ending, rule_id).with_polite(self.polite);
        Some((self.stem.clone(), inflection))
    }

    fn follows_ni(&self) -> bool {
        self.input.prev_last().is_some_and(|token| token.is_surface(pos::CASE_PARTICLE, "に"))
    }
}

pub fn bare_function_ending(
    stem: &Stem,
    input: &ChainInput<'_>,
) -> Option<(Stem, Inflection)> {
    let probe = BareProbe { stem, input, polite: input.starts_polite() };
    for (_, stage) in BARE_STAGES.iter() {
        if let Some(found) = stage(&probe) {
            return Some(found);
        }
    }
    bare_stem_fallback(&probe).or_else(|| open_renyou(&probe)).or_else(|| open_adnominal(&probe))
}

fn try_koso_realis(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    if probe.has_form(JaForm::Realis)
        && input.ctx.prev.previous_nominal_koso()
        && input.ctx.next.is_comma()
    {
        return probe.plain(ir::relation(Rel::Even), "chain.koso_realis");
    }
    None
}

fn try_ku_gohou(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    if probe.has_form(JaForm::KuGohou) {
        let observation = probe
            .input
            .content
            .last()
            .is_some_and(|head| semantic_class::has_sym(head.lemma.sym(), SemClass::KuGohouObservation));
        let (ending, rule_id) = if observation {
            (FrameEnding::PARENTHETICAL_GUNDAE, "chain.ku_gohou_observation")
        } else {
            (ir::noun_clause_follow(&[]), "chain.ku_gohou_noun")
        };
        return probe.plain(ending, rule_id);
    }
    None
}

fn try_colloquial_invitation(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    if probe.has_form(JaForm::Imperative) && is_colloquial_invitation(probe.input) {
        return probe.plain(FrameEnding::PROPOSITIVE, "chain.propositive");
    }
    None
}

fn try_imperative(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    if !probe.has_form(JaForm::Imperative) {
        return None;
    }
    let input = probe.input;
    let own_command =
        input.content.last().is_some_and(is_own_command_verb) && command_is_sentence_final(input);
    let (rule_id, role) = if own_command && !probe.polite {
        (BARE_COMMAND_RULE, InflectionRole::BareCommand)
    } else {
        ("chain.imperative", InflectionRole::Plain)
    };
    let inflection = Inflection::plain(FrameEnding::IMPERATIVE, rule_id).with_role(role);
    Some((probe.stem.clone(), inflection.with_polite(probe.polite)))
}

fn try_adj_karou(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    if probe.has_form(JaForm::Volitional)
        && input.content.last().is_some_and(|t| t.is(pos::ADJECTIVE) || t.is(pos::SUFFIX_ADJECTIVAL))
    {
        let alone = input.content.len() == 1
            && input.content[0].lemma.as_ref() == "良い"
            && input.prev_last().is_none_or(|before| before.is(pos::SUPPLEMENTARY_SYMBOL))
            && input.closes_or_comma();
        if alone {
            return probe.plain(FrameEnding::DECLARATIVE, "chain.adj_karou_accept");
        }
        return probe.plain(FrameEnding::GUESS_FINAL, "chain.adj_karou_guess");
    }
    None
}

fn try_verb_you_guess(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    if probe.has_form(JaForm::Volitional)
        && input.content.len() == 1
        && semantic_class::has(input.content[0].lemma_untagged(), SemClass::AruDekiruLemma)
        && input.ctx.next.kind() != Some(BunsetsuKind::Nominal)
    {
        return probe.plain(FrameEnding::GUESS_FINAL, "chain.verb_you_guess");
    }
    None
}

fn is_first_person_resolve(probe: &BareProbe) -> bool {
    let input = probe.input;
    let next = &input.ctx.next;
    input.ctx.before.first_person_subject()
        && is_volitional_act(input.content)
        && input.closes_or_bracket()
        && !next.site.is_quote_inner()
        && !next.is_question_punct()
}

fn try_volitional(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    if !probe.has_form(JaForm::Volitional) {
        return None;
    }
    if is_first_person_resolve(probe) {
        return probe.plain(FrameEnding::SOFT_ANNOUNCE, "chain.first_person_volitional");
    }
    probe.plain(FrameEnding::PROPOSITIVE, "chain.propositive")
}

fn try_yoru_infinitive(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    if !input.ctx.next.is_final()
        && input.head_single_token.is_some_and(|token| {
            token.is_lemma(pos::VERB, "因る") && token.form.is_plain(JaForm::Continuative)
        })
        && probe.follows_ni()
    {
        return probe.plain(ir::INFINITIVE, "chain.yoru_infinitive");
    }
    None
}

fn try_kansuru_comma(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    if input.ctx.next.is_comma()
        && !input.ctx.next.is_final()
        && let Some(token) = input.head_single_token
        && (semantic_class::has_exact_lemma(token, SemClass::KansuruTaisuruLemma)
            || token.surface.as_ref() == "代わる")
        && token.form.is_plain(JaForm::Adnominal)
        && probe.follows_ni()
    {
        let kind = if token.surface.as_ref() == "代わる" { probe.stem.kind } else { PredKind::Descriptive };
        let stem = Stem::regular(probe.stem.text.clone(), kind).derived_from(probe.stem);
        return Some((stem, Inflection::plain(FrameEnding::ADNOMINAL, "chain.kansuru_comma_adnominal")));
    }
    None
}

fn try_itadaki_renyou(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    if probe.input.head_cform().is_some_and(CForm::is_stem_continuative)
        && probe.stem.outer_is_benefactive_honorific()
    {
        let conn = if is_arigatou_next(probe.input) {
            ir::relation(Rel::Sequence)
        } else {
            ir::relation(Rel::And)
        };
        return probe.plain(conn, "chain.itadaki_renyou");
    }
    None
}

fn bare_stem_fallback(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let (stem, input) = (probe.stem.clone(), probe.input);
    let (ending, bare_rule_id) = bare_stem_ending(stem.kind, input)?;
    let adverbial = ending.same_shape(FrameEnding::ADVERBIAL);
    let stem = if adverbial
        && input.head_single_token.is_some_and(|token| {
            token.is_lemma(pos::ADJECTIVE, "凄い")
                && (token.form.is_plain(JaForm::Continuative) || token.form.is_plain(JaForm::Adnominal))
        }) {
        Stem::new("엄청나", stem.kind)
    } else {
        stem
    };
    let stem = if adverbial
        && input.head_single_token.is_some_and(|token| {
            token.is_lemma(pos::ADJECTIVE, "仕方無い") && token.form.is(JaForm::Continuative)
        }) {
        Stem::new("어쩔 수 없이", stem.kind).with_closed()
    } else {
        stem
    };
    Some((stem, Inflection::plain(ending, bare_rule_id).with_polite(probe.polite)))
}

const REASONED_FEELINGS: &[&str] = &["申し訳", "サンキュー", "有り難う", "感謝"];

fn has_word_before(input: &ChainInput<'_>) -> bool {
    input.prev_last().is_some_and(|prev| {
        prev.is(pos::NOUN | pos::PRONOUN | pos::SUFFIX)
            || (prev.is(pos::PARTICLE) && !prev.is_surface(pos::CASE_PARTICLE, "の"))
    })
}

fn modifies_next_noun(input: &ChainInput<'_>) -> bool {
    let next_has_suffix = input.ctx.next.content_second_token.is_some_and(|token| token.is(pos::SUFFIX_NOMINAL));
    let names_action = |next: &Token| next.is(pos::NOUN_COMMON_SURU_CAPABLE) && !next_has_suffix;
    input.next_first().is_some_and(|next| next.is(pos::NOUN_COMMON) && !names_action(next))
        && !input.ctx.next.content_last_token.is_some_and(|last| last.is(pos::PARTICLE))
        && !input.next_function_first().is_some_and(|after| matches!(after.surface.as_ref(), "の" | "で"))
        && !has_word_before(input)
}

fn open_renyou(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    let is_stem_verb = input.head_is_verb() && input.head_cform().is_some_and(CForm::is_stem_continuative);
    if !is_stem_verb || input.has_honorific_prefix || !role::opens_new_clause(input) {
        return None;
    }
    if input.next_first().is_some_and(|next| REASONED_FEELINGS.iter().any(|word| next.lemma.as_str().starts_with(word))) {
        return probe.plain(ir::INFINITIVE, "chain.renyou_reason");
    }
    if !modifies_next_noun(input) {
        let link = if input.te_state_change_head() { ir::INFINITIVE } else { ir::relation(Rel::And) };
        return probe.plain(link, "chain.renyou_open");
    }
    let (stem, mut inflection) = probe.plain(FrameEnding::ADNOMINAL, "chain.renyou_compound_noun")?;
    if input.te_state_change_head() {
        inflection.tense = Tense::Past;
    }
    Some((stem, inflection))
}

fn open_adnominal(probe: &BareProbe) -> Option<(Stem, Inflection)> {
    let input = probe.input;
    let reads_noun = input.next_first().is_some_and(|next| next.is(pos::NOUN | pos::PRONOUN | pos::PREFIX | pos::SYMBOL));
    let is_dictionary_verb = input.head_is_verb() && input.head_cform().is_some_and(CForm::is_dictionary_form);
    if !is_dictionary_verb || !reads_noun || input.ctx.next.is_comma() {
        return None;
    }
    probe.plain(FrameEnding::ADNOMINAL, "chain.dictionary_form_before_noun")
}
