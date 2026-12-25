use crate::transfer::grammar::open_question_before;
use crate::transfer::final_run_closes_before;
use crate::transfer::grammar::{is_say_passive_pair, sentence_asks_question, ThoughtFollow};
use crate::transfer::grammar::adverbial_frame::{
    AdverbialFrame, Governor, GovernorFacts, HostContent, YouHost, YouNiEnding,
    separate_you_ni_frame,
};
use super::*;
use super::stages::first_hit;

#[derive(Clone, Copy)]
pub struct MergedProbe<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
}

pub(super) fn nominal_merged_segments(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> NominalStageStep {
    let probe = MergedProbe { origins, tokens, bunsetsu, dictionary, quote_next };
    first_hit!(|member| member(&probe);
        "EmptyContent" => try_empty_content,
        "TomoNi" => try_tomo_ni,
        "MajiDeAdverb" => try_maji_de_adverb,
        "WonderDareka" => try_wonder_dareka,
        "SuffixNoun" => try_suffix_noun,
        "DakeSplit" => try_dake_split,
        "ToiuNo" => try_toiu_no,
        "ToiuNominal" => try_toiu_nominal,
        "CompoundParticle" => try_compound_particle,
        "DictCompound" => try_dict_compound,
        "DemonstrativeYou" => try_demonstrative_you,
        "ShapedYouNi" => try_shaped_you_ni,
        "DemonstrativeNo" => try_demonstrative_no,
    )
    .unwrap_or(NominalStageStep::Pass)
}

fn decide(chain: NominalChainMatch) -> NominalStageStep {
    NominalStageStep::decided(Some(chain))
}

fn try_empty_content(p: &MergedProbe) -> NominalStageStep {
    if p.bunsetsu.content.is_empty() {
        return NominalStageStep::Decide(None);
    }
    NominalStageStep::Pass
}

fn try_tomo_ni(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { tokens, bunsetsu, .. } = *p;
    if bunsetsu.rule_id == SegRule::Nominal
        && let [tomo] = bunsetsu.content(tokens)
        && tomo.is_lemma(pos::NOUN, "共")
        && let [ni] = bunsetsu.function(tokens)
        && ni.is_surface(pos::CASE_PARTICLE, "に")
    {
        return decide(NominalChainMatch::fixed("함께", "lex.tomo_ni"));
    }
    NominalStageStep::Pass
}

fn try_maji_de_adverb(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { tokens, bunsetsu, .. } = *p;
    if let [head] = bunsetsu.content(tokens)
        && semantic_class::has_sym(head.surface.sym(), SemClass::HontoEmphasisAdverb)
        && let [de] = bunsetsu.function(tokens)
        && (de.is_da_aux() || de.is_surface(pos::CASE_PARTICLE, "で"))
        && de.surface.as_ref() == "で"
        && tokens.get(bunsetsu.span.end).is_some_and(|next| {
            next.is(pos::ADJECTIVE) && next.lemma.as_ref() == "良い"
        })
    {
        let adverb = if semantic_class::has_sym(head.surface.sym(), SemClass::MajiAdverb) { "진짜" } else { "정말" };
        return decide(NominalChainMatch::fixed(adverb, "lex.maji_de_adverb"));
    }
    NominalStageStep::Pass
}

fn try_wonder_dareka(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { tokens, bunsetsu, dictionary, quote_next, .. } = *p;
    if quote_next
        .thought_follow()
        .is_some_and(|follow| !matches!(follow, ThoughtFollow::Other | ThoughtFollow::Unforeseen))
        && let [to] = bunsetsu.function(tokens)
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && semantic_class::has(
            &joined_surface(bunsetsu.content(tokens)),
            SemClass::IndefiniteWhKaWord,
        )
    {
        return decide(NominalChainMatch {
            effect: ChainEffect::WonderDareka,
            words: translate_content_words(dictionary, bunsetsu.content(tokens)),
            rule_id: "chain.wonder_dareka",
            ..Default::default()
        });
    }
    NominalStageStep::Pass
}

fn try_suffix_noun(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, dictionary, quote_next } = *p;
    let Some(record) =
        bunsetsu.construction.as_ref().filter(|record| record.op == ConstructionOp::SuffixNoun)
    else {
        return NominalStageStep::Pass;
    };
    let (noun_tokens, suffix, sa) = (
        &tokens[bunsetsu.content.start..record.tail.end - 1],
        &tokens[record.tail.end - 1],
        &tokens[record.tail.end],
    );
    let Some(korean) = suffix_noun_korean(dictionary, noun_tokens, suffix) else {
        return NominalStageStep::Decide(None);
    };
    let Some((particles, tail)) = interpret_function_part(origins, tokens, bunsetsu, sa, quote_next)
    else {
        return NominalStageStep::Decide(None);
    };
    decide(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain(korean, "lex.suffix_noun")],
        particles,
        tail,
        rule_id: "chain.suffix_noun",
    })
}

fn try_dake_split(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, quote_next, .. } = *p;
    if bunsetsu.rule_id != SegRule::DakeSplitNominal {
        return NominalStageStep::Pass;
    }
    let Some(head) = tokens[bunsetsu.content.start..bunsetsu.content.end].last() else {
        return NominalStageStep::Decide(None);
    };
    let Some((particles, tail)) =
        interpret_function_part(origins, tokens, bunsetsu, head, quote_next)
    else {
        return NominalStageStep::Decide(None);
    };
    let tail = if particles.is_empty() && tail == NominalTail::None {
        NominalTail::Copula(Inflection::plain(FrameEnding::ASSERTIVE, "chain.dake_split_bare"))
    } else {
        tail
    };
    decide(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain("뿐", "lex.dake_split")],
        particles,
        tail,
        rule_id: "chain.dake_split",
    })
}

fn try_toiu_no(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, quote_next, .. } = *p;
    let Some(ConstructionOp::ToiuNo { after_tte }) = bunsetsu.own_op() else {
        return NominalStageStep::Pass;
    };
    let Some(head) = tokens[bunsetsu.content.start..bunsetsu.content.end].last() else {
        return NominalStageStep::Decide(None);
    };
    let Some((particles, tail)) =
        interpret_function_part(origins, tokens, bunsetsu, head, quote_next)
    else {
        return NominalStageStep::Decide(None);
    };
    let contractible = matches!(
        bunsetsu.function(tokens),
        [particle] if particle.is(pos::PARTICLE)
            && semantic_class::has_sym(particle.surface.sym(), SemClass::CaseTopicParticleSurface)
    );
    let korean = if after_tte && contractible { "거" } else { "것" };
    decide(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain(korean, "lex.toiu_no_formal")],
        particles,
        tail,
        rule_id: "chain.toiu_no_formal",
    })
}

fn negated_toiu_before_to(before_to: &[Token]) -> bool {
    match before_to {
        [ja, nai, to, _iu] => {
            ja.surface.as_ref() == "じゃ"
                && nai.is_lemma_untagged(pos::ADJECTIVE, "無い")
                && to.is(pos::CASE_PARTICLE)
        }
        [de, ha, nai, to, _iu] => {
            de.surface.as_ref() == "で"
                && ha.surface.as_ref() == "は"
                && nai.is_lemma_untagged(pos::ADJECTIVE, "無い")
                && to.is(pos::CASE_PARTICLE)
        }
        _ => false,
    }
}

fn settle_toiu_wake_word(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    word: &mut NominalWord,
) -> bool {
    let content_tokens = bunsetsu.content(tokens);
    let licensed = previous_licenses_wake_formal_nominal(tokens, bunsetsu);
    let negated_toiu = negated_toiu_before_to(&tokens[bunsetsu.content.end..bunsetsu.span.end]);
    if negated_toiu
        && let Some(text) = wake_negated_text(tokens, bunsetsu, content_tokens)
    {
        word.set_text(if text == "거" { "게 아니라는" } else { "그런 건 아니라는" });
        word.relabel("lex.wake_formal_nominal");
        return true;
    }
    if !negated_toiu && licensed {
        word.set_text("거");
        word.relabel("lex.wake_formal_nominal");
    }
    false
}

const TOIU_LEN: usize = 2;

fn exclamative_nani_toiu(tokens: &[Token], bunsetsu: &Bunsetsu, content_tokens: &[Token]) -> bool {
    let after_toiu = bunsetsu.span.end;
    let [nani] = content_tokens else {
        return false;
    };
    let mo_negated = tokens.get(after_toiu).is_some_and(|mo| {
        mo.is_surface(pos::BINDING_PARTICLE, "も")
    }) && tokens.get(after_toiu + 1).is_some_and(|nai| nai.is_nai());
    let formal_head = tokens.get(after_toiu).is_some_and(|head| {
        head.is_formal_noun() || head.is_nominalizer_noun() || head.is_explanatory_no()
    });
    let names_nothing_else = bunsetsu.span.end - bunsetsu.content.end == TOIU_LEN;
    nani.is_lemma(pos::PRONOUN, "何")
        && names_nothing_else
        && !sentence_asks_question(tokens, after_toiu)
        && !mo_negated
        && !formal_head
}

fn predicate_gloss_head(
    dictionary: &Dictionary,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    words: &mut Vec<NominalWord>,
) -> Option<Stem> {
    let content_tokens = bunsetsu.content(tokens);
    let stem = if routes_adverb_quote(tokens, &bunsetsu.content) {
        let mut glossed = words.clone();
        match quote_adverb_gloss(&mut glossed, content_tokens) {
            AdverbQuoteGloss::Adjective => {
                Stem::from_dictionary_form(&glossed.last()?.korean, PredKind::Descriptive)?
            }
            AdverbQuoteGloss::Noun | AdverbQuoteGloss::Adverb => return None,
        }
    } else {
        let head = content_tokens.last()?;
        let adjective = shaped_adjective(dictionary, head)?;
        let word = words.last_mut()?;
        if let Some(noun) = gloss_shape::copula_root(&word.korean).map(str::to_owned) {
            word.set_text(noun);
            return None;
        }
        if adjective.shape.has(GlossShape::NOUN_COPULA) {
            return None;
        }
        chosen_predicate_stem(head, &adjective, &word.korean)?
    };
    words.pop();
    Some(stem)
}

fn chosen_predicate_stem(head: &Token, adjective: &ShapedAdjective<'_>, chosen: &str) -> Option<Stem> {
    if chosen != adjective.korean && gloss_shape::strip_predicate(chosen).is_some() {
        let kind = crate::korean_verb::predicate_kind(chosen)
            .or(adjective.kind)
            .unwrap_or(PredKind::Descriptive);
        return Stem::from_dictionary_form(chosen, kind);
    }
    let roots_adjective = chosen == adjective.korean
        || (head.is(pos::ADJECTIVAL_NOUN) && adjective.korean.starts_with(chosen));
    roots_adjective.then(|| adjective.stem())?
}

fn toiu_quotes_conditional(before_to: &[Token]) -> bool {
    let Some(clause_end) = before_to.len().checked_sub(3).and_then(|at| before_to.get(at)) else {
        return false;
    };
    let conditional_aux = clause_end.form.is_plain(JaForm::Conditional)
        && (clause_end.is_da_aux() || clause_end.is_lemma(pos::AUX_VERB, "たら"));
    conditional_aux || clause_end.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば")
}

fn toiu_clause_negated(before_to: &[Token]) -> bool {
    before_to
        .iter()
        .any(|token| token.is(pos::ADJECTIVE) && token.lemma_untagged() == "無い")
}

fn toiu_conditional_inflection(before_to: &[Token]) -> Inflection {
    let inflection = Inflection::plain(
        ir::cond_declarative("하는"),
        "chain.quote_toiu_nominal",
    );
    if toiu_clause_negated(before_to) {
        inflection.with_polarity(Polarity::Negative)
    } else {
        inflection
    }
}

fn marks_quote(token: &Token) -> bool {
    token.is_surface(pos::CASE_PARTICLE, "と") || token.is_tte_surface_quote()
}

fn toiu_doubt(before_to: &[Token], asks: bool) -> Option<Inflection> {
    let [clause @ .., to, _iu] = before_to else {
        return None;
    };
    if !marks_quote(to) {
        return None;
    }
    let is_ka = |t: &Token| t.is_lemma(pos::FINAL_PARTICLE, "か");
    let guessed = |t: &Token| t.is_da_or_desu_aux() && t.form.is(JaForm::Volitional);
    let doubt = |ending| Some(Inflection::plain(ending, "chain.quote_toiu_nominal"));
    match clause {
        [.., guess] if guessed(guess) => {
            doubt(if asks { ir::WONDER_ADNOMINAL } else { ir::GUESS_ADNOMINAL })
        }
        [.., ka, muse] if is_ka(ka) && muse.is(pos::FINAL_PARTICLE) => {
            doubt(if toiu_clause_negated(clause) { ir::WONDER_ADNOMINAL } else { ir::WONDER_ADNOMINAL_NA })
        }
        [.., guess, ka] if is_ka(ka) && guessed(guess) => doubt(ir::WONDER_ADNOMINAL),
        [.., ka] if is_ka(ka) && toiu_clause_negated(clause) => doubt(ir::WONDER_ADNOMINAL),
        [.., ka] if is_ka(ka) => doubt(ir::quote_adnominal(QuoteMood::Question)),
        _ => None,
    }
    .map(|inflection| {
        let inflection = if clause.iter().any(Token::is_ta_aux) { inflection.with_tense(Tense::Past) } else { inflection };
        if toiu_clause_negated(clause) { inflection.with_polarity(Polarity::Negative) } else { inflection }
    })
}

fn toiu_cause(before_to: &[Token]) -> Option<Inflection> {
    let [clause @ .., to, _iu] = before_to else {
        return None;
    };
    let clause = match clause {
        [rest @ .., da] if da.is_da_aux() && da.form.is(JaForm::Terminal) => rest,
        all => all,
    };
    let [clause @ .., kara] = clause else {
        return None;
    };
    if !(kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && to.is_surface(pos::CASE_PARTICLE, "と"))
    {
        return None;
    }
    let mut inflection = Inflection::plain(ir::CAUSE_QUOTE_ADNOMINAL, "chain.cause_toiu_nominal");
    if clause.iter().any(Token::is_ta_aux) {
        inflection = inflection.with_tense(Tense::Past);
    }
    if let Some(tense) = negated_copula_tense(clause) {
        inflection = inflection.with_polarity(Polarity::Negative).with_tense(tense);
    }
    Some(inflection)
}

fn toiu_inflection(before_to: &[Token], asks: bool) -> Inflection {
    if let Some(cause) = toiu_cause(before_to) {
        return cause;
    }
    if let Some(doubted) = toiu_doubt(before_to, asks) {
        return doubted;
    }
    if toiu_quotes_conditional(before_to) {
        return toiu_conditional_inflection(before_to);
    }
    let mut inflection = Inflection::plain(
        ir::quote_adnominal(QuoteMood::Declarative),
        "chain.quote_toiu_nominal",
    );
    if let [da, ta, to, _iu] = before_to
        && da.is_da_aux()
        && ta.is_ta_aux()
        && marks_quote(to)
    {
        inflection = inflection.with_tense(Tense::Past);
    } else if let [de, aru, ta, to, _iu] = before_to
        && de.is_da_aux()
        && aru.is_lemma(pos::VERB, "有る")
        && ta.is_ta_aux()
        && marks_quote(to)
    {
        inflection = inflection.with_tense(Tense::Past);
    }
    if let [clause @ .., to, _iu] = before_to
        && marks_quote(to)
        && let Some(tense) = negated_copula_tense(clause)
    {
        inflection = inflection.with_polarity(Polarity::Negative).with_tense(tense);
    }
    inflection
}

fn denies_in_another_way(before_to: &[Token]) -> bool {
    matches!(before_to, [clause @ .., _to, _iu] if after_copula_negation(clause).is_some())
}

fn toiu_hearsay_chain(content: &[Token], noun: &str) -> NominalChainMatch {
    let stem = lexical_rashii_stem(content, noun)
        .filter(|_| content.len() == 1)
        .unwrap_or_else(|| RashiiStem::inferential(noun));
    NominalChainMatch::predicate(
        Stem::lexical(stem.text, PredKind::Descriptive),
        Inflection::plain(ir::quote_adnominal(QuoteMood::Declarative), "chain.quote_toiu_nominal"),
        "chain.quote_toiu_nominal",
    )
}

fn try_toiu_nominal(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { tokens, bunsetsu, dictionary, .. } = *p;
    if bunsetsu.rule_id != SegRule::ToiuNominal {
        return NominalStageStep::Pass;
    }
    let content_tokens = bunsetsu.content(tokens);
    let mut words = translate_content_words(dictionary, content_tokens);
    if let [only_content] = content_tokens
        && only_content.is_lemma(pos::NOUN, "訳")
        && let [word] = words.as_mut_slice()
        && settle_toiu_wake_word(tokens, bunsetsu, word)
    {
        return decide(NominalChainMatch {
            words,
            rule_id: "chain.quote_toiu_nominal",
            ..Default::default()
        });
    }
    if exclamative_nani_toiu(tokens, bunsetsu, content_tokens)
        && let [word] = words.as_mut_slice()
    {
        word.set_text("이 무슨");
        word.relabel("chain.exclamative_toiu_nominal");
        return decide(NominalChainMatch {
            words,
            rule_id: "chain.exclamative_toiu_nominal",
            ..Default::default()
        });
    }
    let asks = open_question_before(tokens, bunsetsu.content.end);
    let mut before_to = &tokens[bunsetsu.content.end..bunsetsu.span.end];
    if let [dake, rest @ ..] = before_to
        && dake.is_surface(pos::ADVERBIAL_PARTICLE, "だけ")
        && let Some(word) = words.last_mut()
    {
        word.push_text(if toiu_clause_negated(rest) { "만" } else { "뿐" });
        before_to = rest;
    }
    let limited = matches!(before_to, [made, ..] if made.is_surface(pos::ADVERBIAL_PARTICLE, "まで"));
    if limited {
        before_to = &before_to[1..];
    }
    if let [rashii, to, _iu] = before_to
        && rashii.lemma_untagged() == "らしい"
        && rashii.form.is_dictionary_form()
        && marks_quote(to)
        && let Some(noun) = join_nominal_words(&words)
    {
        return decide(toiu_hearsay_chain(content_tokens, &noun));
    }
    let mut inflection = toiu_inflection(before_to, asks);
    if let [clause @ .., kara, to, _iu] = before_to
        && kara.is_surface(pos::CONJUNCTIVE_PARTICLE, "から")
        && marks_quote(to)
        && p.quote_next.quote.reason_formal_head()
    {
        inflection.replace_ending(ir::CAUSE_QUOTE_ADNOMINAL);
        if clause.iter().any(Token::is_ta_aux) {
            inflection = inflection.with_tense(Tense::Past);
        }
        if toiu_clause_negated(clause) {
            inflection = inflection.with_polarity(Polarity::Negative);
        }
    }
    if inflection.polarity != Polarity::Negative && denies_in_another_way(before_to) {
        return NominalStageStep::Pass;
    }
    let limit_denied = limited && inflection.polarity == Polarity::Negative;
    if limited && let Some(word) = words.last_mut() {
        word.push_text(if limit_denied { "까지는" } else { "까지" });
    }
    if limit_denied {
        let stem = Stem::new("아니", PredKind::Descriptive).marked(PredOp::Negate(NegKind::Copula));
        return decide(NominalChainMatch {
            words,
            tail: NominalTail::Predicate(stem, inflection.with_polarity(Polarity::Affirmative)),
            rule_id: "chain.quote_toiu_nominal",
            ..Default::default()
        });
    }
    let tail = match predicate_gloss_head(dictionary, tokens, bunsetsu, &mut words) {
        Some(stem) => NominalTail::Predicate(stem, inflection),
        None => NominalTail::Copula(inflection),
    };
    decide(NominalChainMatch {
        words,
        tail,
        rule_id: "chain.quote_toiu_nominal",
        ..Default::default()
    })
}

fn try_compound_particle(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, dictionary, quote_next } = *p;
    if bunsetsu.rule_id != SegRule::CompoundParticle {
        return NominalStageStep::Pass;
    }
    NominalStageStep::decided(interpret_compound_particle(
        origins, tokens, bunsetsu, dictionary, quote_next,
    ))
}

fn dict_compound_fixed(
    dictionary: &Dictionary,
    content_surface: &str,
    function_tokens: &[Token],
    quote_next: QuoteNextContext<'_>,
    bunsetsu: &Bunsetsu,
) -> Option<NominalChainMatch> {
    if let Some(chain) =
        discourse_adverb_desu_ne_tail(dictionary, content_surface, function_tokens, quote_next, bunsetsu)
    {
        return Some(chain);
    }
    if function_tokens.is_empty()
        && quote_next.is_question_punct()
        && semantic_class::has(content_surface, SemClass::SokaSurface)
    {
        return Some(NominalChainMatch::fixed("그래", "lex.sou_ka_question"));
    }
    if !function_tokens.is_empty() {
        return None;
    }
    let korean = match content_surface {
        "そのように" => "그렇게",
        "あのように" => "저렇게",
        "どのように" => "어떻게",
        _ => return None,
    };
    Some(NominalChainMatch::fixed(korean, "lex.demonstrative_you"))
}

fn is_ka_final_particle(token: &Token) -> bool {
    token.is_lemma(pos::FINAL_PARTICLE, "か")
}

fn is_clause_closing_particle(token: &Token) -> bool {
    token.is(pos::CONJUNCTIVE_PARTICLE) && !token.is_te_de()
}

fn final_run_follows(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    absorbs: fn(&Token, &Token) -> bool,
) -> bool {
    let Some(last) = bunsetsu.content(tokens).last() else {
        return false;
    };
    let function = bunsetsu.function(tokens);
    let previous = std::iter::once(last).chain(function);
    let mut run = function.iter().zip(previous);
    !function.is_empty()
        && run.all(|(token, before)| absorbs(token, before))
        && final_run_closes_before(origins, tokens, bunsetsu.function.end)
}

pub(super) fn ka_compound_absorbs_finals(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) -> bool {
    bunsetsu.content(tokens).last().is_some_and(is_ka_final_particle)
        && final_run_follows(origins, tokens, bunsetsu, Token::is_statement_final_particle)
}

pub(super) fn clause_compound_absorbs_finals(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
) -> bool {
    bunsetsu.content(tokens).last().is_some_and(is_clause_closing_particle)
        && final_run_follows(origins, tokens, bunsetsu, Token::is_droppable_emphasis_final)
}

fn try_dict_compound(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, dictionary, quote_next } = *p;
    if bunsetsu.rule_id != SegRule::DictCompound {
        return NominalStageStep::Pass;
    }
    let content_surface = joined_surface(&tokens[bunsetsu.content.start..bunsetsu.content.end]);
    let function = bunsetsu.function(tokens);
    let unabsorbed: &[Token] = if ka_compound_absorbs_finals(origins, tokens, bunsetsu) {
        &[]
    } else {
        function
    };
    match dict_compound_fixed(dictionary, &content_surface, unabsorbed, quote_next, bunsetsu) {
        Some(chain) => decide(chain),
        None => NominalStageStep::Pass,
    }
}

fn try_demonstrative_you(p: &MergedProbe) -> NominalStageStep {
    let Some(ConstructionOp::DemonstrativeYou { demonstrative, adnominal }) = p.bunsetsu.own_op()
    else {
        return NominalStageStep::Pass;
    };
    let korean = demonstrative.you_korean(adnominal);
    let softened = p.tokens[..p.bunsetsu.span.end].last().is_some_and(Token::is_soft_final_particle);
    let korean = if softened { format!("{korean} 말이야") } else { korean.to_owned() };
    decide(NominalChainMatch::fixed(korean, "lex.demonstrative_you"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TopicParticle {
    Wa,
    Mo,
}

impl TopicParticle {
    fn of(token: &Token) -> Option<Self> {
        if token.is_surface(pos::BINDING_PARTICLE, "は") {
            Some(Self::Wa)
        } else if token.is_surface(pos::BINDING_PARTICLE, "も") {
            Some(Self::Mo)
        } else {
            None
        }
    }

    fn attach(self, phrase: &str) -> String {
        match self {
            Self::Wa => format!("{phrase}{}", crate::hangul::josa(phrase, "은", "는")),
            Self::Mo => format!("{phrase}도"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QuoteFollow {
    Particle,
    Adnominal,
    GenitiveParticle,
    AlternativeParticle,
    Topic(TopicParticle),
    QuotedTopic(TopicParticle),
}

impl QuoteFollow {
    fn of(p: &MergedProbe) -> Self {
        let MergedProbe { tokens, bunsetsu, .. } = *p;
        let last = &tokens[bunsetsu.span.end - 1];
        let says_passively = matches!(
            tokens.get(bunsetsu.span.end..),
            Some([verb, aux, ..]) if is_say_passive_pair(verb, aux)
        );
        let quote_marked = bunsetsu
            .span
            .end
            .checked_sub(2)
            .and_then(|index| tokens.get(index))
            .is_some_and(|before| before.is_surface(pos::CASE_PARTICLE, "と"));
        if last.is_surface(pos::CASE_PARTICLE, "の") {
            Self::GenitiveParticle
        } else if last.is_lemma(pos::ADVERBIAL_PARTICLE, "か") {
            Self::AlternativeParticle
        } else if let Some(topic) = TopicParticle::of(last) {
            if quote_marked {
                Self::QuotedTopic(topic)
            } else {
                Self::Topic(topic)
            }
        } else if last.is_say_verb() || last.is_tte_surface_quote() || says_passively {
            Self::Adnominal
        } else {
            Self::Particle
        }
    }

    fn carries_quote(self) -> bool {
        !matches!(self, Self::Particle | Self::Topic(_) | Self::QuotedTopic(_))
    }

    fn quote_marked(self) -> bool {
        matches!(self, Self::QuotedTopic(_))
    }

    fn topic(self) -> Option<TopicParticle> {
        match self {
            Self::Topic(topic) | Self::QuotedTopic(topic) => Some(topic),
            _ => None,
        }
    }

    fn quote_tail(self) -> &'static str {
        if self.quote_marked() {
            "라고"
        } else {
            ""
        }
    }

    fn directive_tail(self) -> &'static str {
        match self {
            Self::Particle | Self::Topic(_) | Self::QuotedTopic(_) => "라고",
            Self::Adnominal | Self::GenitiveParticle => "라는",
            Self::AlternativeParticle => "라든가",
        }
    }

    fn quoted_wish_tail(self) -> &'static str {
        match self {
            Self::Particle | Self::Topic(_) | Self::QuotedTopic(_) => "기를 바란다고",
            Self::Adnominal => "기를 바라는",
            Self::GenitiveParticle => "기를 바란다는",
            Self::AlternativeParticle => "기를 바란다든가",
        }
    }
}

fn you_ni_governor(p: &MergedProbe, follow: QuoteFollow) -> Governor {
    let MergedProbe { tokens, bunsetsu, quote_next, .. } = *p;
    let quoted = follow.carries_quote()
        || follow.quote_marked()
        || tokens[bunsetsu.span.end - 1].is_surface(pos::CASE_PARTICLE, "と");
    let facts = GovernorFacts {
        wishes: quote_next.next_is_wish_verb(),
        perceives: quote_next.next_is_perceive_verb(),
        becomes: quote_next.next_is_naru(),
        makes: quote_next.next_is_suru(),
        causes: false,
        unmet: false,
        directs: false,
        passive: false,
        addressed: false,
        quoted,
        says: quote_next.quote.licenses_tte_quote(),
        quote_extended: follow.carries_quote(),
        predicate_follows: quote_next.kind() == Some(BunsetsuKind::Predicate),
    };
    Governor::reading(&quote_next, facts)
}

enum YouNiHost {
    Shaped { stem: Stem, negative: bool, manner: Option<String> },
    Noun { noun: String },
    NegatedNoun { noun: String },
}

impl YouNiHost {
    fn of(p: &MergedProbe, host: YouHost) -> Option<Self> {
        let MergedProbe { tokens, bunsetsu, dictionary, .. } = *p;
        let content = bunsetsu.content(tokens);
        let shaped_host = content
            .last()
            .filter(|_| host.content == HostContent::Shaped)
            .and_then(|head| shaped_you_ni_host(dictionary, head));
        if let Some(ShapedYouNiHost { stem, manner }) = shaped_host {
            return Some(Self::Shaped { stem, negative: host.negative, manner });
        }
        let noun = join_nominal_words(&translate_content_words(dictionary, content))?;
        Some(if host.negative { Self::NegatedNoun { noun } } else { Self::Noun { noun } })
    }

    fn ending(&self, frame: AdverbialFrame, host: YouHost, governor: Governor) -> YouNiEnding {
        match self {
            Self::Shaped { manner: Some(_), .. } => {
                YouNiEnding::of_row_manner_host(frame, host, governor)
            }
            Self::Shaped { manner: None, .. } | Self::Noun { .. } | Self::NegatedNoun { .. } => {
                YouNiEnding::of(frame)
            }
        }
    }

    fn render(&self, ending: YouNiEnding, follow: QuoteFollow) -> String {
        let phrase = self.phrase(ending, follow);
        match follow.topic() {
            Some(topic) => topic.attach(&phrase),
            None => phrase,
        }
    }

    fn phrase(&self, ending: YouNiEnding, follow: QuoteFollow) -> String {
        let directive = follow.directive_tail();
        match self {
            Self::Shaped { manner: Some(manner), .. } if ending == YouNiEnding::RowManner => {
                format!("{manner}{}", follow.quote_tail())
            }
            Self::Shaped { manner: Some(manner), .. }
                if ending == YouNiEnding::RowMannerDirective =>
            {
                format!("{manner} 하{directive}")
            }
            Self::Shaped { stem, negative: true, .. } if ending == YouNiEnding::Directive => {
                stem.attach(&format!("지 말{directive}"))
            }
            Self::Shaped { stem, negative, .. } => {
                let stem = if *negative { negated_stem(stem) } else { stem.clone() };
                Self::stem_tail(&stem, ending, follow)
            }
            Self::Noun { noun } if ending == YouNiEnding::Directive => {
                let with_coda = format!("이{directive}");
                format!("{noun}{}", crate::hangul::josa(noun, &with_coda, directive))
            }
            Self::Noun { noun } => {
                let tail = Self::stem_tail(&Stem::new("이", PredKind::Copula), ending, follow);
                format!("{noun}{tail}")
            }
            Self::NegatedNoun { noun } => {
                let stem = Stem::new("아니", PredKind::Descriptive);
                let tail = Self::stem_tail(&stem, ending, follow);
                format!("{noun}{} {tail}", crate::hangul::josa(noun, "이", "가"))
            }
        }
    }

    fn stem_tail(stem: &Stem, ending: YouNiEnding, follow: QuoteFollow) -> String {
        match ending {
            YouNiEnding::Comparison => format!("{} 것처럼", realize_adnominal(stem, Tense::NonPast)),
            YouNiEnding::Impression => format!("{} 것", realize_adnominal(stem, Tense::NonPast)),
            YouNiEnding::Wish => stem.attach("기를"),
            YouNiEnding::QuotedWish => stem.attach(follow.quoted_wish_tail()),
            YouNiEnding::Directive | YouNiEnding::RowMannerDirective => {
                stem.attach_eu(follow.directive_tail())
            }
            YouNiEnding::Purpose | YouNiEnding::RowManner => stem.attach("도록"),
            YouNiEnding::Likeness => stem.attach("듯이"),
        }
    }
}

fn negated_stem(stem: &Stem) -> Stem {
    Stem::new(stem.attach("지 않"), PredKind::Descriptive)
}

fn try_shaped_you_ni(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { tokens, bunsetsu, .. } = *p;
    if bunsetsu.own_op() != Some(ConstructionOp::ShapedYouNi) {
        return NominalStageStep::Pass;
    }
    let Some(host) = YouHost::of_host(tokens, bunsetsu) else {
        return NominalStageStep::Decide(None);
    };
    let Some(you_ni_host) = YouNiHost::of(p, host) else {
        return NominalStageStep::Decide(None);
    };
    let follow = QuoteFollow::of(p);
    let governor = you_ni_governor(p, follow);
    let frame = separate_you_ni_frame(host, governor);
    if follow.carries_quote() && frame.carried_quote().is_none() {
        return NominalStageStep::Decide(None);
    }
    let states_impression = tokens.get(bunsetsu.span.end).is_some_and(Token::states_impression);
    let ending = match you_ni_host.ending(frame, host, governor) {
        YouNiEnding::Comparison if states_impression => YouNiEnding::Impression,
        ending => ending,
    };
    decide(NominalChainMatch::fixed(you_ni_host.render(ending, follow), "chain.shaped_you_ni"))
}

fn try_demonstrative_no(p: &MergedProbe) -> NominalStageStep {
    let MergedProbe { origins, tokens, bunsetsu, quote_next, .. } = *p;
    let Some(ConstructionOp::DemonstrativeNo { demonstrative }) = bunsetsu.own_op() else {
        return NominalStageStep::Pass;
    };
    let noun = if bunsetsu.function.is_empty() { "거" } else { "것" };
    let korean = format!("{} {noun}", demonstrative.iu_korean());
    let Some(head) = tokens[bunsetsu.content.start..bunsetsu.content.end].last() else {
        return NominalStageStep::Decide(None);
    };
    let means_de = quote_next.next_is_means_verb()
        && matches!(
            bunsetsu.function(tokens),
            [de] if de.surface.as_ref() == "で"
                && (de.is(pos::AUX_VERB) || de.is(pos::CASE_PARTICLE))
        );
    let (mut particles, tail) = if means_de {
        (vec![ParticleKind::Instrumental], NominalTail::None)
    } else {
        match interpret_function_part(origins, tokens, bunsetsu, head, quote_next) {
            Some(result) => result,
            None => return NominalStageStep::Decide(None),
        }
    };
    if tail == NominalTail::None {
        apply_case_frame(&mut particles, quote_next, head, tokens, bunsetsu);
    }
    decide(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain(korean, "lex.demonstrative_no")],
        particles,
        tail,
        rule_id: "chain.demonstrative_no",
    })
}
