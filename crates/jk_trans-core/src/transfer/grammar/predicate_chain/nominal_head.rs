use jk_trans_text::hangul::is_hangul_syllable;
use crate::token::{CType, ctype, godan_row_of_irrealis, pos};
use crate::transfer::rule_log::SpanSite;
use super::*;
use crate::transfer::NormalizedSpan;
use crate::transfer::bunsetsu::nominal_merge::negated_copula_len;
use crate::conjugate::{NegKind, PredOp};
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval::{RealizationFailure, enum_name};
use crate::transfer::grammar::nominal_chain::{copula_noun, kamo_noun_base};
use crate::transfer::inflection::negate_stem;
use super::te_aux::{UnknownStem, lexical_negation_stem};
use super::construction_frame::{
    close_ending, frame_confirm, frame_lookup, framed_noun_stem, host_form_of, NOMINAL_HOST_SLOTS,
};
use jk_trans_rules_ir::generate_schema::FrameSlot;
use jk_trans_rules_ir::table_ir::fixed::FrameOutcome;
use crate::transfer::construction::{
    AdjFollowKind, AdjSource, PermissionLead, PermissionVerb, TokoroDaShape, follow_second,
};

pub mod permission_de;

pub use self::permission_de::interpret_permission_de_nominal;

pub const RULE_PREDICATE_ACTIVE: &str = "chain.predicate_active";

const DEMONSTRATIVE_HOST_STEM: &str = "그렇";
const NOMINALIZING_MIEUM: &str = "ㅁ";

pub fn interpret_hearsay_sou_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    bunsetsu.construction.as_ref().filter(|record| record.op == ConstructionOp::HearsaySou)?;
    let content = bunsetsu.content(tokens);
    let (host, unknown) = if content.is_empty() {
        (Stem::new(DEMONSTRATIVE_HOST_STEM, PredKind::Descriptive), Vec::new())
    } else {
        let (noun, head_at, unknown) = joined_noun_with_unknown(dictionary, content)?;
        (hearsay_host_stem(dictionary, content, &noun, head_at), unknown)
    };

    let function = bunsetsu.function(tokens);
    let (host, function) = match (negated_copula_len(function), host.text.strip_suffix('이')) {
        (Some(len), Some(noun)) if host.kind == PredKind::Copula => {
            (denied_noun_host(noun), &function[len..])
        }
        _ => (host, function),
    };

    let after_token = tokens.get(bunsetsu.function.end);
    let input = nominal_host_input(bunsetsu, function, &[], after_token, ctx, dictionary);
    let (stem, inflection) = parse_function_chain(&host, &input, chain_trace)?;

    Some(PredicateChainMatch::unrecorded(stem, inflection, "chain.hearsay_sou_nominal", unknown))
}

fn denied_noun_host(noun: &str) -> Stem {
    let josa = if crate::hangul::has_coda(noun) { "이" } else { "가" };
    Stem::regular(format!("{noun}{josa} 아니"), PredKind::Copula)
        .marked(PredOp::Negate(NegKind::Copula))
}

fn joined_noun_with_unknown(
    dictionary: &Dictionary,
    content: &[Token],
) -> Option<(String, usize, Vec<String>)> {
    let words = translate_content_words(dictionary, content);
    let unknown =
        words.iter().filter(|word| word.unknown).map(|word| word.korean.clone()).collect();
    let (noun, head_at) = join_nominal_words_with_head(&words)?;
    Some((noun, head_at, unknown))
}

fn hearsay_host_stem(dictionary: &Dictionary, content: &[Token], noun: &str, head_at: usize) -> Stem {
    match content.split_last() {
        Some((head, prefixes)) if prefixes.iter().all(|prefix| prefix.is(pos::PREFIX)) => {
            kamo_head_base(dictionary, head, noun, head_at)
        }
        _ => kamo_noun_base(noun),
    }
}

fn is_negated_kamau_permission(verb: PermissionVerb, head: &Token, rest: &[Token]) -> bool {
    verb == PermissionVerb::Kamau
        && match rest {
            [mase, n, ..] => {
                head.form.is(JaForm::Continuative)
                    && mase.is_masu()
                    && n.is_lemma(pos::AUX_VERB, "ず")
                    && semantic_class::has_sym(n.surface.sym(), SemClass::NuNAuxSurface)
            }
            _ => false,
        }
        || verb == PermissionVerb::Kamau
            && head.form.is(JaForm::Irrealis)
            && rest.first().is_some_and(|t| {
                (t.is_lemma(pos::AUX_VERB, "ない")
                    || (t.is_lemma(pos::AUX_VERB, "ず")
                        && semantic_class::has_sym(t.surface.sym(), SemClass::NuNAuxSurface)))
                    && (t.form.is(JaForm::Terminal) || t.form.is(JaForm::Adnominal))
            })
            && !rest.get(1).is_some_and(|t| {
                t.is(pos::CONJUNCTIVE_PARTICLE)
                    && semantic_class::has_sym(t.surface.sym(), SemClass::TeDeSurface)
            })
}

fn base_lemma_with_sense(dictionary: &Dictionary, head: &Token, base: &str) -> String {
    let sense_tail = head.lemma.sense_tail();
    let sensed = format!("{base}{sense_tail}");
    if !sense_tail.is_empty() && dictionary.lookup(&sensed, "動詞").is_some() {
        sensed
    } else {
        base.to_owned()
    }
}

pub struct ShortCausativePassive {
    pub stem: Stem,
    pub agent_active: bool,
}

impl ShortCausativePassive {
    fn compelled(stem: Stem) -> Self {
        Self { stem, agent_active: false }
    }

    fn agent_promoted(stem: Stem) -> Self {
        Self { stem, agent_active: true }
    }
}

pub fn short_causative_passive_stem(
    dictionary: &Dictionary,
    content: &[Token],
    function: &[Token],
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
) -> Option<ShortCausativePassive> {
    let [head] = content else {
        return None;
    };
    if !(head.is(pos::VERB) && head.conjugation_type.is(ctype::GODAN_SA)) {
        return None;
    }
    let passive = head.form.is(JaForm::Irrealis)
        && head.surface.ends_with('さ')
        && function.first().is_some_and(|aux| aux.is_lemma(pos::AUX_VERB, "れる"));
    let lemma = head.lemma.as_ref();
    if semantic_class::has(lemma, SemClass::PcShortCausativePassiveStem)
        || head.lemma.sense_free().ends_with("散らす")
        || head.surface.as_ref() == "しらす"
        || head.surface.starts_with("やらし")
        || head.surface.starts_with("おわ")
        || head.lemma.sense_free().chars().rev().nth(1).is_some_and(|row| !head.surface.contains(row))
        || function.first().is_some_and(|t| t.has_causative_lemma())
    {
        return None;
    }
    let base_lemma = head.lemma.sense_free().strip_suffix('す')?;
    let mut chars: Vec<char> = base_lemma.chars().collect();
    let (dictionary_form, row) = match chars.pop()? {
        'さ' => ('る', "下一段-ア行"),
        irrealis => {
            let godan = godan_row_of_irrealis(irrealis)?;
            (godan.dictionary, godan.conjugation_type)
        }
    };
    let lexical_causative = dictionary.lookup(lemma, "動詞").is_some()
        && !(passive && crate::semantic_class::has(lemma, crate::semantic_class::SemClass::SaCausativeVerb));
    if chars.is_empty() || lexical_causative {
        return None;
    }
    chars.push(dictionary_form);
    let base: String = chars.into_iter().collect();
    let base_lemma = base_lemma_with_sense(dictionary, head, &base);
    let synthetic = Token {
        surface: base.as_str().into(),
        lemma: base_lemma.as_str().into(),
        conjugation_type: CType::of(row),
        form: CForm::TERMINAL_GENERAL,
        ..head.clone()
    };
    let stem = predicate_stem(dictionary, std::slice::from_ref(&synthetic), &mut Vec::new())?;
    (stem.kind == PredKind::Action).then(|| {
        if !passive {
            let caused = Stem::layered_regular(&stem, Layer::causative());
            return ShortCausativePassive::compelled(caused);
        }
        let after_passive = function.get(1..);
        let promoted = after_passive
            .and_then(|tail| {
                person_agent_causative_stem(&stem, ctx, lemma, &base_lemma, false, false, tail)
            });
        match promoted {
            Some(caused) => ShortCausativePassive::agent_promoted(caused),
            None => ShortCausativePassive::compelled(compelled_become_stem(
                &stem,
                ctx,
                lemma,
                CompelledForm::Short,
                after_passive,
            )),
        }
    })
}

fn short_causative_lexeme(verb: &Token, function: &[Token]) -> Option<String> {
    let [causative, rest @ ..] = function else {
        return None;
    };
    let reads_as_short_causative = verb.form.is_stem_irrealis()
        && causative.is_lemma(pos::AUX_VERB, "せる")
        && !rest.first().is_some_and(Token::is_passive_aux)
        && !rest.iter().any(Token::is_benefactive_verb);
    reads_as_short_causative.then(|| verb.short_causative_lemma_of_godan()).flatten()
}

pub fn long_causative_lemma(
    dictionary: &Dictionary,
    verb: &Token,
    function: &[Token],
) -> Option<String> {
    let lemma = short_causative_lexeme(verb, function)?;
    let causative_entry = dictionary.lookup(&lemma, "動詞")?;
    let keeps_causative_meaning = dictionary
        .lookup(verb.lemma_base_untagged(), "動詞")
        .is_none_or(|base_entry| base_entry.korean != causative_entry.korean);
    keeps_causative_meaning.then_some(lemma)
}

fn derives_from_base_gloss(dictionary: &Dictionary, verb: &Token, lemma: &str) -> bool {
    let first_syllable = |lemma: &str| {
        let gloss = dictionary.lookup(lemma, "動詞")?.korean;
        gloss.trim_start().chars().next().filter(|syllable| is_hangul_syllable(*syllable))
    };
    let causative = first_syllable(lemma);
    causative.is_some() && causative == first_syllable(verb.lemma_base_untagged())
}

pub fn long_causative_stem(
    dictionary: &Dictionary,
    content: &[Token],
    function: &[Token],
) -> Option<Stem> {
    let [head] = content else {
        return None;
    };
    let sense_paired = short_causative_lexeme(head, function).and_then(|lexeme| {
        let sensed = base_lemma_with_sense(dictionary, head, &lexeme);
        (sensed != lexeme).then_some((lexeme, sensed))
    });
    let (surface, lemma) = match sense_paired {
        Some(paired) => paired,
        None => {
            let lemma = long_causative_lemma(dictionary, head, function)
                .filter(|lemma| derives_from_base_gloss(dictionary, head, lemma))?;
            (lemma.clone(), lemma)
        }
    };
    let lexeme = Token {
        surface: surface.as_str().into(),
        lemma: lemma.as_str().into(),
        pos: pos!("動詞-一般"),
        conjugation_type: ctype!("五段-サ行"),
        form: CForm::TERMINAL_GENERAL,
        goshu: "和",
        ..Token::default()
    };
    let stem = predicate_stem(dictionary, std::slice::from_ref(&lexeme), &mut Vec::new())?;
    (stem.kind == PredKind::Action).then_some(stem)
}

const RULE_TOKORO_DA: &str = "chain.tokoro_da";

fn names_tokoro_place(stem: &Stem) -> bool {
    let root = stem.layer_data().map_or(stem, |data| &*data.root);
    root.source.as_ref().is_some_and(|source| {
        semantic_class::has(source.lemma.as_ref(), SemClass::TokoroPlaceVerb)
    })
}

fn is_progressive_action(stem: &Stem) -> bool {
    stem.outer_is_progressive()
        && !names_tokoro_place(stem)
        && stem
            .without_outer_layer(LayerOp::Progressive)
            .is_some_and(|verb| matches!(verb.kind, PredKind::Action))
}

pub fn tokoro_progressive_chain(
    verb: &PredicateChainMatch,
    copula: &Inflection,
) -> Option<PredicateChainMatch> {
    let adnominal = &verb.inflection;
    let plain = adnominal.is_plain_adnominal()
        && adnominal.polarity == Polarity::Affirmative
        && adnominal.negated_op().is_none()
        && !adnominal.past_korean_only;
    if !plain || !is_progressive_action(&verb.stem) {
        return None;
    }
    let verb_past = adnominal.tense == Tense::Past;
    let frame = if verb_past || copula.tense == Tense::Past { "던 참이" } else { "는 중이" };
    Some(PredicateChainMatch {
        stem: Stem::layered(&verb.stem, Layer::phrase(Join::Text, frame, PredKind::Copula)),
        inflection: copula.clone().with_past_folded_into_adnominal(verb_past),
        rule_id: RULE_TOKORO_DA,
        argument_shift: verb.argument_shift,
        unknown: verb.unknown.clone(),
        read_roles: verb.read_roles.clone(),
    })
}

pub fn interpret_tokoro_da(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
    phrase_stem: Option<&Stem>,
) -> Option<PredicateChainMatch> {
    let record = bunsetsu.construction.as_ref()?.tokoro_da()?;
    let ConstructionOp::TokoroDa { shape, polite, copula_past, verb_rule, tail_ending } =
        record.op
    else {
        return None;
    };
    let verb_span = NormalizedSpan::new(bunsetsu.span.start, record.tail.start);
    let construction = record
        .inner
        .as_deref()
        .filter(|inner| verb_span.start <= inner.tail.start && inner.tail.end <= verb_span.end)
        .cloned();
    let verb = Bunsetsu {
        span: verb_span,
        content: bunsetsu.content.clone(),
        function: NormalizedSpan::new(bunsetsu.content.end, record.tail.start),
        kind: BunsetsuKind::Predicate,
        content_kind: bunsetsu.content_kind,
        rule_id: verb_rule,
        merged_from: None,
        construction,
        frame_match: None,
        absorbs: None,
        accepted: bunsetsu.accepted,
    };
    let base = interpret_predicate_chain_with(
        tokens, &verb, dictionary, ctx, chain_trace, None, phrase_stem,
    )?;
    let kind_fits = match shape {
        TokoroDaShape::JustFinished | TokoroDaShape::ImminentVerb => {
            matches!(base.stem.kind, PredKind::Action)
        }
        TokoroDaShape::Desiderative => {
            matches!(base.stem.kind, PredKind::Action | PredKind::Descriptive)
        }
    };
    if !kind_fits {
        return None;
    }
    let copula_len = 1 + usize::from(copula_past);
    let tail = &tokens[record.tail.start + 1..record.tail.end];
    let ending = if tail.len() > copula_len {
        tail_ending
    } else {
        terminal_ending(ctx.next.is_final_or_comma())?
    };
    let tense = if copula_past { Tense::Past } else { Tense::NonPast };
    let (stem, tense) = match shape {
        TokoroDaShape::JustFinished => {
            let mut stem = base.stem.clone();
            stem.insert_prefix("막 ");
            (stem, Tense::Past)
        }
        TokoroDaShape::ImminentVerb => {
            let layer = Layer::phrase(Join::Eu, "으려던 참이", PredKind::Copula);
            (Stem::layered(&base.stem, layer), tense)
        }
        TokoroDaShape::Desiderative => (base.stem.clone(), tense),
    };
    Some(PredicateChainMatch::unrecorded(
        stem,
        Inflection::plain(ending, RULE_TOKORO_DA)
            .with_tense(tense)
            .with_polite(polite),
        RULE_TOKORO_DA,
        base.unknown,
    ))
}

pub fn adjective_naru_stem(
    dictionary: &Dictionary,
    content: &[Token],
    shaped: bool,
) -> Option<Stem> {
    if !shaped {
        return predicate_stem(dictionary, content, &mut Vec::new())
            .filter(|stem| matches!(stem.kind, PredKind::Descriptive | PredKind::Existence | PredKind::Action));
    }
    let [head] = content else {
        return None;
    };
    shaped_adjective_stem(dictionary, head)
        .filter(|stem| matches!(stem.kind, PredKind::Descriptive | PredKind::Existence))
}

pub fn lexical_ppoi_stem(content: &[Token]) -> Option<Stem> {
    let [only] = content else {
        return None;
    };
    let text = match only.lemma.as_ref() {
        "色" => "요염하",
        "熱" => "뜨겁",
        word if semantic_class::has(word, SemClass::SorePronounLemma) => "그럴듯하",
        "安" => "싸구려 같",
        "荒" => "거칠",
        "俗" => "속되",
        _ => return None,
    };
    Some(Stem::new(text, PredKind::Descriptive))
}

pub fn suffix_adjective_stem(
    dictionary: &Dictionary,
    content: &[Token],
    suffix: &Token,
) -> Option<Stem> {
    let last = content.last()?;
    let ppoi = suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい");
    let rashii = suffix.is_lemma(pos::SUFFIX_ADJECTIVAL, "らしい");
    if ppoi && let Some(lexical) = lexical_ppoi_stem(content) {
        return Some(lexical);
    }
    if !(ppoi || rashii)
        || !(last.is(pos::NOUN)
            || last.is(pos::PRONOUN)
            || (rashii && (last.is(pos::SUFFIX_NOMINAL) || last.is_lemma(pos::ADJECTIVAL_NOUN_GENERAL, "嫌"))))
    {
        return None;
    }
    let words = translate_content_words(dictionary, content);
    if words.iter().any(|word| word.unknown) {
        return None;
    }
    let noun = join_nominal_words(&words)?;
    let text = if ppoi {
        format!("{noun} 같")
    } else {
        match last.lemma.as_ref() {
            "嫌" => "야하".to_owned(),
            "女性" => format!("{noun}스럽"),
            _ => format!("{noun}답"),
        }
    };
    Some(Stem::new(text, PredKind::Descriptive))
}

fn voiced_predicate_stem(dictionary: &Dictionary, content: &[Token]) -> Option<Stem> {
    let mut unknown_words = Vec::new();
    let (base, voice) = match content {
        [base @ .., voice]
            if voice.is(pos::AUX_VERB)
                && voice.has_voice_lemma() =>
        {
            (base, Some(voice))
        }
        _ => (content, None),
    };
    let mut inner = predicate_stem(dictionary, base, &mut unknown_words)?;
    if let Some(voice) = voice {
        inner = match voice.lemma.as_ref() {
            word if semantic_class::has(word, SemClass::ReruLemma) => {
                let lexical = passive_lexical_stem_from_dictionary(
                    dictionary,
                    &[],
                    base,
                    std::slice::from_ref(voice),
                )
                .map(LexicalPassive::new);
                passive_stem(&inner, false, lexical.as_ref(), None)
            }
            _ => Stem::layered_regular(&inner, Layer::causative()),
        };
    }
    unknown_words.is_empty().then_some(inner)
}

fn negation_noun(dictionary: &Dictionary, content: &[Token]) -> Option<String> {
    let inner = voiced_predicate_stem(dictionary, content)?;
    let negated = lexical_negation_stem(&inner, UnknownStem::Moreu)
        .unwrap_or_else(|| negate_stem(&inner));
    Some(negated.attach_eu(NOMINALIZING_MIEUM))
}

fn easy_hard_noun(dictionary: &Dictionary, content: &[Token], suffix: &Token) -> Option<String> {
    let inner = voiced_predicate_stem(dictionary, content)?;
    let text = easy_hard_stem(&inner, suffix).text;
    let (head, noun_ending) = [("쉽", "쉬움"), ("어렵", "어려움"), ("힘들", "힘듦")]
        .into_iter()
        .find_map(|(adjective, noun_ending)| {
            text.strip_suffix(adjective).map(|head| (head.to_owned(), noun_ending))
        })?;
    Some(format!("{head}{noun_ending}"))
}

pub fn suffix_noun_korean(
    dictionary: &Dictionary,
    content: &[Token],
    suffix: &Token,
) -> Option<String> {
    if is_easy_hard_suffix(suffix) {
        return easy_hard_noun(dictionary, content, suffix);
    }
    if suffix.is_nai() {
        return negation_noun(dictionary, content);
    }
    let stem = suffix_adjective_stem(dictionary, content, suffix)?;
    if let Some(noun) = stem.text.strip_suffix('답') {
        return Some(format!("{noun}다움"));
    }
    stem.text.strip_suffix("스럽").map(|noun| format!("{noun}스러움"))
}

pub fn interpret_adj_follow(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let record = bunsetsu.construction.as_ref()?.adj_follow()?;
    let ConstructionOp::AdjFollow { source, follow, second_rule } = record.op else {
        return None;
    };
    let adjective = adj_follow_stem(tokens, bunsetsu, dictionary, source)?;
    let phrase = match follow {
        AdjFollowKind::Ari => adjective,
        AdjFollowKind::Mieru => {
            Stem::layered_regular(&adjective, Layer::te_aux(TeAuxKind::Show))
        }
        AdjFollowKind::NakuNaru => Stem::layered_regular(
            &adjective,
            Layer::passive(PassiveForm::GeDoe, Join::Text, "지 않게 되"),
        ),
        AdjFollowKind::Naru => return None,
    };
    let tail = follow_second(bunsetsu, record, second_rule);
    interpret_suffix_adjective_chain(tokens, &tail, dictionary, ctx, chain_trace, &phrase)
}

fn adj_follow_stem(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    source: AdjSource,
) -> Option<Stem> {
    let content = bunsetsu.content(tokens);
    match source {
        AdjSource::Suffix => {
            suffix_adjective_stem(dictionary, content, bunsetsu.function(tokens).first()?)
        }
        AdjSource::Shaped => adjective_naru_stem(dictionary, content, true),
        AdjSource::Adjective => adjective_naru_stem(dictionary, content, false),
    }
}

pub fn interpret_ppanashi_ni_suru(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let record = bunsetsu.construction.as_ref()?.ppanashi_ni_suru()?;
    let ConstructionOp::PpanashiNiSuru { second_rule, .. } = record.op else {
        return None;
    };
    let content = bunsetsu.content(tokens);
    let (text, _) =
        ppanashi_text(dictionary, content, bunsetsu.accepted.as_ref(), SpanSite::UNLOCATED)?;
    let phrase = Stem::layered_text_regular(
        &text,
        PredKind::Action,
        Layer::phrase(Join::Text, "로 두", PredKind::Action),
    );
    let suru = follow_second(bunsetsu, record, second_rule);
    interpret_collocation_chain(tokens, &suru, dictionary, ctx, chain_trace, &phrase)
}

pub fn interpret_adj_naru(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let record = bunsetsu.construction.as_ref()?.adj_follow()?;
    let ConstructionOp::AdjFollow { source, second_rule, .. } = record.op else {
        return None;
    };
    let adjective = adj_follow_stem(tokens, bunsetsu, dictionary, source)?;
    let naru = follow_second(bunsetsu, record, second_rule);
    interpret_predicate_chain_with(
        tokens,
        &naru,
        dictionary,
        ctx,
        chain_trace,
        Some(&adjective),
        None,
    )
}

pub(super) fn nominal_host_input<'a>(
    bunsetsu: &'a Bunsetsu,
    tokens: &'a [Token],
    content: &'a [Token],
    after_token: Option<&'a Token>,
    ctx: &'a crate::transfer::grammar::NeighborContext<'a>,
    dictionary: &'a Dictionary,
) -> ChainInput<'a> {
    ChainInput {
        tokens,
        ctx,
        dictionary,
        content,
        honored_verb: None,
        head_is_potential_like: false,
        has_honorific_prefix: false,
        head_single_token: None,
        is_suru_bunsetsu: false,
        content_ends_in_suru: false,
        previous_ga_is_wake: false,
        has_godan_potential_base: false,
        passive_lexical_stem: None,
        te_aru_passive_stem: None,
        sino_verbal_passive_stem: None,
        move_verb_stem: None,
        long_causative: None,
        tail_negated_teiru: None,
        perfect_negation_at: None,
        construction: bunsetsu.construction.as_ref(),
        frame_match: None,
        function_start: bunsetsu.function.end - tokens.len(),
        after_token,
        merged: false,
    }
}

pub fn interpret_shaped_de_iru(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let [shaped] = bunsetsu.content(tokens) else {
        return None;
    };
    let [de, iru, rest @ ..] = bunsetsu.function(tokens) else {
        return None;
    };
    if !shaped.is(pos::ADJECTIVAL_NOUN)
        || !de.is_de_copula()
        || !iru.is_lemma(pos::VERB_NON_INDEPENDENT, "居る")
    {
        return None;
    }
    let words = translate_content_words(dictionary, bunsetsu.content(tokens));
    if words.iter().any(|word| word.unknown) {
        return None;
    }
    let noun = join_nominal_words(&words)?;
    let root = gloss_shape::hada_root(&noun)?;
    if !(root.ends_with('아') || root.ends_with('어')) {
        return None;
    }
    let layer = Layer::new(LayerOp::Progressive, Join::Text, "하고 있", PredKind::Existence);
    let stem = Stem::layered_text(root, PredKind::Action, layer);
    let after_token = tokens.get(bunsetsu.function.end);
    let tail = consumed_tail(tokens, bunsetsu, rest);
    let input = nominal_host_input(bunsetsu, rest, tail, after_token, ctx, dictionary);
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    Some(PredicateChainMatch::unrecorded(final_stem, inflection, "chain.shaped_de_iru", Vec::new()))
}

fn consumed_tail<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu, rest: &[Token]) -> &'a [Token] {
    let end = bunsetsu.function.end - rest.len();
    if end <= bunsetsu.function.start {
        return &[];
    }
    &tokens[end - 1..end]
}

pub fn interpret_obligation_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let content_tokens = bunsetsu.content(tokens);
    let head = content_tokens.last()?;
    let (noun, head_at, unknown) = joined_noun_with_unknown(dictionary, content_tokens)?;

    let record = bunsetsu.construction.as_ref()?;
    let ConstructionOp::ObligationNominal { polite_masen: polite_nai } = record.op else {
        return None;
    };
    let rest = bunsetsu.function_after(tokens, &record.tail)?;
    let nai = &tokens[record.tail.end - 1];
    let (rest, polite_masen): (&[Token], bool) = if polite_nai {
        match rest {
            [n, after @ ..] if n.is_lemma(pos::AUX_VERB, "ず") => (after, true),
            _ => return None,
        }
    } else {
        (rest, false)
    };

    let base = kamo_head_base(dictionary, head, &noun, head_at);
    let stem = if base.kind == PredKind::Copula {
        let layer = necessity_layer(necessity::named::MUST_DE_NAKEREBA, NecessityForm::DeNakereba);
        Stem::layered_text(copula_noun(&base, &noun), PredKind::Action, layer)
    } else {
        Stem::layered(&base, necessity_layer(necessity::named::MUST_PLAIN, NecessityForm::Nakereba))
    };

    if rest.is_empty()
        && nai.form.is_plain(JaForm::Adnominal)
        && ctx.next.head_is_nominal
    {
        return Some(PredicateChainMatch::unrecorded(
            stem,
            Inflection::plain(FrameEnding::ADNOMINAL, "chain.obligation_nominal"),
            "chain.obligation_nominal",
            unknown,
        ));
    }

    let after_token = tokens.get(bunsetsu.function.end);
    let content = consumed_tail(tokens, bunsetsu, rest);
    let input = nominal_host_input(bunsetsu, rest, content, after_token, ctx, dictionary);
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    let polite = inflection.polite || polite_masen;
    Some(PredicateChainMatch::unrecorded(
        final_stem,
        inflection.with_polite(polite),
        "chain.obligation_nominal",
        unknown,
    ))
}

fn nominal_host_stem(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    slot: FrameSlot,
) -> Option<(Stem, String, Vec<String>)> {
    let content_tokens = bunsetsu.content(tokens);
    let head = content_tokens.last()?;
    let (noun, head_at, unknown) = joined_noun_with_unknown(dictionary, content_tokens)?;
    let stem = match slot {
        FrameSlot::NominalEvent => {
            super::stem::predicative_host_stem(dictionary, content_tokens, &noun)?
        }
        FrameSlot::Construction | FrameSlot::AfterAux | FrameSlot::NominalHost => {
            kamo_head_base(dictionary, head, &noun, head_at)
        }
    };
    let noun = copula_noun(&stem, &noun).to_owned();
    Some((stem, noun, unknown))
}

pub fn interpret_frame_nominal(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let function = bunsetsu.function(tokens);
    let after_token = tokens.get(bunsetsu.function.end);
    let host_prev = bunsetsu.content(tokens).last();
    let confirmed = |cond| ctx.prev.frame_cond(cond);
    let (slot, (row, frame, run_len), connector) = match bunsetsu.frame_match.as_deref() {
        Some(record) => {
            let Some(after_connector) = function.get(record.connector..) else {
                RealizationFailure::HostForm.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
                    trace.number("connector", record.connector).number("function_tokens", function.len());
                });
                return None;
            };
            let Some((slot, hit)) = record.candidates().find_map(|candidate| {
                let found = frame_confirm(
                    &candidate.select,
                    candidate.slot,
                    record.host_form,
                    after_connector,
                    host_prev,
                    after_token,
                    &confirmed,
                );
                Some((candidate.slot, found.ok()?))
            }) else {
                RealizationFailure::NoCandidate.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
                    trace.text("detail", "recorded_candidates").text("host", enum_name(record.host_form));
                });
                return None;
            };
            (slot, hit, record.connector)
        }
        None => {
            let (host_form, connector) = host_form_of(function);
            let Some(after_connector) = function.get(connector..) else {
                RealizationFailure::HostForm.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
                    trace.number("connector", connector).number("function_tokens", function.len());
                });
                return None;
            };
            let Some((slot, hit)) = NOMINAL_HOST_SLOTS
                .into_iter()
                .find_map(|slot| {
                    let found = frame_lookup(
                        slot,
                        host_form,
                        after_connector,
                        host_prev,
                        after_token,
                        &confirmed,
                    );
                    Some((slot, found.ok()?))
                })
            else {
                RealizationFailure::NoCandidate.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
                    trace.text("detail", "host_slots").text("host", enum_name(host_form));
                });
                return None;
            };
            (slot, hit, connector)
        }
    };
    let consumed = connector + run_len;
    pattern_trace::record(|trace| {
        trace
            .phase(Phase::Interpret)
            .event("frame_nominal")
            .result(Outcome::Selected)
            .text("row", row)
            .text("slot", enum_name(slot))
            .number("connector", connector)
            .number("consumed", consumed);
    });
    let Some((stem, noun, unknown)) = nominal_host_stem(tokens, bunsetsu, dictionary, slot) else {
        RealizationFailure::StemUnavailable.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
            trace.text("row", row).text("slot", enum_name(slot));
        });
        return None;
    };
    let Some(rest) = function.get(consumed..) else {
        RealizationFailure::TailUnconsumed.record(Phase::Interpret, "interpret_frame_nominal", |trace| {
            trace.text("row", row).number("consumed", consumed).number("function_tokens", function.len());
        });
        return None;
    };
    let (stem, inflection) = match frame.outcome {
        FrameOutcome::Layer { layer, regular, .. } => {
            let polite = function[..consumed].iter().any(Token::is_masu);
            let tail = consumed_tail(tokens, bunsetsu, rest);
            let framed = framed_noun_stem(&stem, &noun, layer, regular, Tense::NonPast);
            let input = nominal_host_input(bunsetsu, rest, tail, after_token, ctx, dictionary);
            let Some((final_stem, inflection)) = parse_function_chain(&framed, &input, chain_trace) else {
                RealizationFailure::RealizationFailed.record(Phase::Realize, "interpret_frame_nominal", |trace| {
                    trace.text("row", row).text("detail", "layered_tail").number("rest_tokens", rest.len());
                });
                return None;
            };
            let polite = inflection.polite || polite;
            (final_stem, inflection.with_polite(polite))
        }
        FrameOutcome::Close { tense, .. } => {
            let Some(ending) = close_ending(row, rest, &ctx.next) else {
                RealizationFailure::RealizationFailed.record(Phase::Realize, "interpret_frame_nominal", |trace| {
                    trace.text("row", row).text("detail", "close_ending").number("rest_tokens", rest.len());
                });
                return None;
            };
            let inflection = Inflection::plain(ending, "chain.frame_nominal");
            let inflection = match tense {
                Some(tense) => inflection.with_tense(tense.into()),
                None => inflection,
            };
            (stem, inflection)
        }
    };
    Some(PredicateChainMatch::unrecorded(stem, inflection, "chain.frame_nominal", unknown))
}

pub fn interpret_dearu_beki(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let (stem, _, unknown) =
        nominal_host_stem(tokens, bunsetsu, dictionary, FrameSlot::NominalHost)?;
    let rest = bunsetsu.function(tokens).get(2..)?;
    let after_token = tokens.get(bunsetsu.function.end);
    let tail = consumed_tail(tokens, bunsetsu, rest);
    let input = nominal_host_input(bunsetsu, rest, tail, after_token, ctx, dictionary);
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    Some(PredicateChainMatch::unrecorded(final_stem, inflection, "chain.dearu_beki", unknown))
}

pub fn interpret_copula_eru(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let content_tokens = bunsetsu.content(tokens);
    let function_tokens = bunsetsu.function(tokens);
    let orphan = bunsetsu.kind == BunsetsuKind::Predicate && content_tokens.len() == 1
        && content_tokens[0].is_da_aux();
    let (eru, chain_tokens, potential) = match function_tokens {
        [_ari, eru, rest @ ..] if orphan && eru.is_lemma(pos::VERB, "得る") => (eru, rest, true),
        [_de, _ari, eru, rest @ ..] if !orphan && eru.is_lemma(pos::VERB, "得る") => {
            (eru, rest, true)
        }
        [to, aru, ..] if !orphan && is_to_particle(to) && aru.is_lemma(pos::VERB, "有る") => {
            (aru, function_tokens, false)
        }
        _ => return None,
    };
    let (base, unknown) = if !orphan && let Some(head) = content_tokens.last() {
        let words = translate_content_words(dictionary, bunsetsu.content(tokens));
        let unknown: Vec<String> =
            words.iter().filter(|word| word.unknown).map(|word| word.korean.clone()).collect();
        let (noun, head_at) = join_nominal_words_with_head(&words)?;
        (kamo_head_base(dictionary, head, &noun, head_at), unknown)
    } else {
        (Stem::new("이", PredKind::Copula), Vec::new())
    };
    let stem = if potential { potential_stem(&base) } else { base };

    let content = std::slice::from_ref(eru);
    let after_token = tokens.get(bunsetsu.function.end);
    let input = nominal_host_input(bunsetsu, chain_tokens, content, after_token, ctx, dictionary);
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    Some(PredicateChainMatch::unrecorded(final_stem, inflection, "chain.copula_eru", unknown))
}

pub fn interpret_chigai_nai(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    chain_trace: Option<&mut Vec<String>>,
) -> Option<PredicateChainMatch> {
    let record = bunsetsu.construction.as_ref()?;
    let ConstructionOp::ChigaiNai { ari } = record.op else {
        return None;
    };
    let after = bunsetsu.function_after(tokens, &record.tail)?;
    let (rest, polite) = match after {
        [mase, n, rest @ ..]
            if ari && mase.is_masu() && n.is_lemma(pos::AUX_VERB, "ず") =>
        {
            (rest, true)
        }
        _ if !ari => (after, false),
        _ => return None,
    };
    let stem = Stem::new("틀림없", PredKind::Descriptive);
    let after_token = tokens.get(bunsetsu.function.end);
    let tail = consumed_tail(tokens, bunsetsu, rest);
    let input = nominal_host_input(bunsetsu, rest, tail, after_token, ctx, dictionary);
    let (final_stem, inflection) = parse_function_chain(&stem, &input, chain_trace)?;
    let polite = polite || inflection.polite;
    Some(PredicateChainMatch::unrecorded(
        final_stem,
        inflection.with_polite(polite),
        "chain.chigai_nai",
        Vec::new(),
    ))
}
