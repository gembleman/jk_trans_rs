use super::*;
use super::stages::first_hit;
use super::content::word_stages::translate_content_read_at;

mod nominal_patterns;

pub enum GeneralRead {
    Pass,
    Settled,
    Read(Option<Box<NominalChainMatch>>),
}

impl GeneralRead {
    fn is_read(&self) -> bool {
        matches!(self, GeneralRead::Read(_))
    }

    fn ends_wake(&self) -> bool {
        !matches!(self, GeneralRead::Pass)
    }
}

pub struct GeneralProbe<'a> {
    input: &'a NominalHeadInput<'a>,
    words: Vec<NominalWord>,
}

pub(super) fn nominal_general(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        dictionary, tokens, bunsetsu, quote_next, content_tokens, word_site, ..
    } = *input;
    let mut read = translate_content_read_at(dictionary, content_tokens, word_site);
    if let Some(word) = content::interrogative_compound(dictionary, tokens, bunsetsu, quote_next) {
        read.words = vec![word];
        read.terminal_single = None;
    }
    if let Some(chain) = nominal_patterns::interpret(input, &mut read) {
        return Some(chain);
    }
    let mut probe = GeneralProbe { input, words: read.words };
    if let Some(GeneralRead::Read(result)) = general_stage(&mut probe) {
        return result.map(|result| *result);
    }
    None
}

fn general_stage(probe: &mut GeneralProbe<'_>) -> Option<GeneralRead> {
    first_hit!(|member| member(&mut *probe), hit = GeneralRead::is_read;
        "RenyouPurpose" => try_renyou_purpose,
        "ActionNounPurpose" => try_action_noun_purpose,
        "Wake" => try_wake,
        "Hazu" => try_hazu,
        "ToiuKotoNi" => try_toiu_koto_ni,
        "NoHazu" => try_no_hazu,
        "NoTime" => try_no_time,
        "FunctionPart" => try_function_part,
    )
}

impl GeneralProbe<'_> {
    fn is_single_wake(&self) -> bool {
        matches!(self.input.content_tokens, [only] if only.is_lemma(pos::NOUN, "訳"))
    }

    fn is_single_hazu(&self) -> bool {
        matches!(self.input.content_tokens, [only] if only.is_lemma(pos::NOUN, "筈"))
    }

    fn plain_read(&mut self, text: impl Into<String>, rule_id: &'static str) -> GeneralRead {
        self.words[0].set_text(text);
        self.words[0].relabel(rule_id);
        GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words: std::mem::take(&mut self.words),
            rule_id,
            ..Default::default()
        })))
    }

    fn rewrite_first(&mut self, text: impl Into<String>, rule_id: &'static str) -> GeneralRead {
        self.words[0].set_text(text);
        self.words[0].relabel(rule_id);
        GeneralRead::Settled
    }

    fn prospective_read(
        &mut self,
        ending: FrameEnding,
        tail_rule: &'static str,
        rule_id: &'static str,
    ) -> GeneralRead {
        GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words: std::mem::take(&mut self.words),
            tail: NominalTail::Copula(Inflection::plain(ending, tail_rule)),
            rule_id,
            ..Default::default()
        })))
    }
}

fn try_renyou_purpose(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, .. } = *p.input;
    if let [ni] = bunsetsu.function(tokens)
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && tokens
            .get(bunsetsu.function.end)
            .is_some_and(|verb| verb.is(pos::VERB) && crate::transfer::lexicon::is_move_verb(verb))
        && let Some(last_token) = content_tokens.last()
        && !bunsetsu
            .content
            .start
            .checked_sub(1)
            .and_then(|index| tokens.get(index))
            .is_some_and(|previous| previous.is(pos::ADNOMINAL))
        && p.words.last().is_some_and(|word| word.rule_id == "lex.renyou_derived")
        && let Some((prefix, stem)) = renyou_derived_verb(dictionary, last_token)
    {
        if let Some(last_word) = p.words.last_mut() {
            last_word.set_text(format!("{prefix}{}", stem.attach_eu("러")));
            last_word.relabel("lex.renyou_purpose");
        }
        return GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words: std::mem::take(&mut p.words),
            rule_id: "lex.renyou_purpose",
            ..Default::default()
        })));
    }
    GeneralRead::Pass
}

fn try_action_noun_purpose(p: &mut GeneralProbe) -> GeneralRead {
    match action_noun_purpose(p.input, &mut p.words) {
        Some(purpose) => GeneralRead::Read(Some(Box::new(purpose))),
        None => GeneralRead::Pass,
    }
}

fn try_wake(p: &mut GeneralProbe) -> GeneralRead {
    if !p.is_single_wake() {
        return GeneralRead::Pass;
    }
    let read = first_hit!(|member| member(&mut *p), hit = GeneralRead::ends_wake;
        "WakeWakaranai" => try_wake_wakaranai,
        "WakeFormal" => try_wake_formal,
        "WakeNegated" => try_wake_negated,
        "WakeJan" => try_wake_jan,
    );
    match read {
        Some(GeneralRead::Read(result)) => GeneralRead::Read(result),
        _ => GeneralRead::Pass,
    }
}

fn try_wake_wakaranai(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, .. } = *p.input;
    if !wake_followed_by_wakaranai(tokens, bunsetsu) {
        return GeneralRead::Pass;
    }
    p.words[0].set_text("영문");
    p.words[0].relabel("lex.wake_wakaranai_idiom");
    GeneralRead::Read(Some(Box::new(NominalChainMatch {
        words: std::mem::take(&mut p.words),
        particles: vec![ParticleKind::Object],
        rule_id: "lex.wake_wakaranai_idiom",
        ..Default::default()
    })))
}

fn wake_ni_iku_suffix(topic_or_also: &[Token]) -> Option<&'static str> {
    match topic_or_also {
        [] => Some("는"),
        [wa] if wa.is_surface(pos::BINDING_PARTICLE, "は") => Some("는"),
        [mo] if mo.is_surface(pos::BINDING_PARTICLE, "も") => Some("도"),
        _ => None,
    }
}

fn try_wake_formal(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, .. } = *p.input;
    if !previous_licenses_wake_formal_nominal(tokens, bunsetsu) {
        return GeneralRead::Pass;
    }
    let function_tokens = bunsetsu.function(tokens);
    let followed_by_iku = tokens
        .get(bunsetsu.function.end)
        .is_some_and(|token| token.is(pos::VERB) && token.lemma_untagged() == "行く");
    if followed_by_iku
        && let [ni, topic_or_also @ ..] = function_tokens
        && ni.is_surface(pos::CASE_PARTICLE, "に")
        && let Some(suffix) = wake_ni_iku_suffix(topic_or_also)
    {
        return p.plain_read(format!("수{suffix}"), "lex.wake_ni_iku_idiom");
    }
    if let [de, mo] = function_tokens
        && de.is_surface(pos::CASE_PARTICLE, "で")
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        return p.plain_read("것도", "lex.wake_demo_idiom");
    }
    let korean = if wake_followed_by_nai_idiom(tokens, bunsetsu) {
        if function_tokens.is_empty() { "리가" } else { "리" }
    } else {
        "거"
    };
    p.rewrite_first(korean, "lex.wake_formal_nominal")
}

fn try_wake_negated(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, .. } = *p.input;
    if !wake_negated_without_clause(tokens, bunsetsu) {
        return GeneralRead::Pass;
    }
    if let [de, mo] = bunsetsu.function(tokens)
        && de.surface.as_ref() == "で"
        && mo.is_surface(pos::BINDING_PARTICLE, "も")
    {
        return p.plain_read("그런 것도", "lex.wake_demo_idiom");
    }
    if wake_janai_ka_without_clause(tokens, bunsetsu) {
        return p.plain_read("그런 건 아닌가", "lex.wake_sonna_nominal");
    }
    p.rewrite_first("그런 건", "lex.wake_sonna_nominal")
}

fn try_wake_jan(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, .. } = *p.input;
    if !wake_jan_without_clause(tokens, bunsetsu) {
        return GeneralRead::Pass;
    }
    p.rewrite_first("그런 거", "lex.wake_sonna_nominal")
}

fn try_hazu(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, .. } = *p.input;
    if !p.is_single_hazu() || p.words.is_empty() {
        return GeneralRead::Pass;
    }
    if hazu_followed_by_nai_idiom(tokens, bunsetsu) || hazu_demonstrative_ellipsis(tokens, bunsetsu)
    {
        let korean = if bunsetsu.function(tokens).is_empty() { "리가" } else { "리" };
        p.rewrite_first(korean, "lex.hazu_ri");
    } else if hazu_copula_connective(bunsetsu.function(tokens)) {
        p.rewrite_first("터", "lex.hazu_teo");
        p.words[0].hazu_teo = true;
    } else if hazu_closes_sentence(tokens, bunsetsu) {
        p.rewrite_first("거야", "lex.hazu_final");
    }
    GeneralRead::Pass
}

fn try_toiu_koto_ni(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, quote_next, .. } = *p.input;
    if quote_next.next_is_suru()
        && is_toiu_koto_ni(tokens, bunsetsu)
        && let Some(last) = p.words.last_mut()
        && last.is_unrewritten(&["事"])
    {
        let stem = last.korean.trim_end_matches('것').to_owned();
        last.set_text(format!("{stem}걸로"));
        last.relabel("lex.toiu_koto_ni");
        return GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words: std::mem::take(&mut p.words),
            rule_id: "chain.toiu_koto_ni",
            ..Default::default()
        })));
    }
    GeneralRead::Pass
}

fn try_no_hazu(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, quote_next, head, .. } = *p.input;
    if quote_next.next_is_hazu()
        && let [limits @ .., no] = bunsetsu.function(tokens)
        && no.is_surface(pos::CASE_PARTICLE, "の")
        && (limits.is_empty() || matches!(limits, [dake] if dake.is_lemma(pos::ADVERBIAL_PARTICLE, "だけ")))
        && head.is_nominal_word()
        && p.words.iter().all(|word| !word.unknown)
    {
        if !limits.is_empty() {
            return GeneralRead::Read(Some(Box::new(NominalChainMatch {
                words: std::mem::take(&mut p.words),
                particles: vec![ParticleKind::ONLY_COPULA],
                tail: NominalTail::Copula(Inflection::plain(
                    FrameEnding::ADNOMINAL_PROSPECTIVE,
                    "chain.no_hazu_prospective",
                )),
                rule_id: "chain.dake_no_hazu",
                ..Default::default()
            })));
        }
        return p.prospective_read(
            FrameEnding::ADNOMINAL_PROSPECTIVE,
            "chain.no_hazu_prospective",
            "chain.no_hazu",
        );
    }
    GeneralRead::Pass
}

fn try_no_time(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { tokens, bunsetsu, quote_next, head, .. } = *p.input;
    if quote_next.next_is_time_head()
        && matches!(bunsetsu.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && semantic_class::has_base(&head.lemma, SemClass::TimeStateNoun)
        && p.words.iter().all(|word| !word.unknown)
    {
        return p.prospective_read(
            FrameEnding::ADNOMINAL_PROSPECTIVE,
            "chain.no_time_prospective",
            "chain.no_time",
        );
    }
    GeneralRead::Pass
}

fn dict_compound_gloss_closes(input: &NominalHeadInput<'_>) -> bool {
    let NominalHeadInput { origins, tokens, bunsetsu, quote_next, .. } = *input;
    let content = bunsetsu.content(tokens);
    let function = bunsetsu.function(tokens);
    merged_segments::ka_compound_absorbs_finals(origins, tokens, bunsetsu)
        || merged_segments::clause_compound_absorbs_finals(origins, tokens, bunsetsu)
        || (!quote_next.is_final()
            && content.iter().any(|token| token.is(pos::PARTICLE))
            && content::is_lone_ne_final(function))
}

fn try_function_part(p: &mut GeneralProbe) -> GeneralRead {
    let NominalHeadInput { origins, tokens, bunsetsu, dictionary, quote_next, head, .. } = *p.input;
    if bunsetsu.rule_id == SegRule::DictCompound && dict_compound_gloss_closes(p.input) {
        return GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words: std::mem::take(&mut p.words),
            rule_id: "chain.dict_compound_final",
            ..Default::default()
        })));
    }
    let Some((mut particles, tail)) =
        interpret_function_part(origins, tokens, bunsetsu, head, quote_next)
    else {
        return GeneralRead::Read(None);
    };
    if bunsetsu.rule_id == SegRule::DictCompound
        && matches!(bunsetsu.function(tokens), [ni] if ni.is_surface(pos::CASE_PARTICLE, "に"))
        && p.words.last().is_some_and(|word| word.korean.ends_with("듯이"))
    {
        particles.clear();
    }
    let mut words = std::mem::take(&mut p.words);
    if content::is_ni_naru_complement(&tail, &particles, tokens, bunsetsu, quote_next) {
        return GeneralRead::Read(Some(Box::new(NominalChainMatch {
            words,
            particles: vec![ParticleKind::Complement],
            rule_id: "chain.nominal_naru",
            ..Default::default()
        })));
    }
    content::restore_scaled_adjective(dictionary, head, &mut words, &particles);
    if tail == NominalTail::None {
        content::act_by_oneself(&mut words, &mut particles);
        apply_case_frame(&mut particles, quote_next, head, tokens, bunsetsu);
        content::inflect_predicate_gloss_before_particle(
            dictionary, head, quote_next, &mut words, &mut particles,
        );
        inflect_bare_adjective_gloss(dictionary, tokens, bunsetsu, quote_next, &mut words);
    }
    GeneralRead::Read(Some(Box::new(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words,
        particles,
        tail,
        rule_id: "chain.nominal",
    })))
}
