use std::borrow::Cow;
use super::*;
use super::stem::aux_verb::compound_layer::v2_after_voice_stem;
use crate::dictionary::Dictionary;
use crate::transfer::grammar::{thought_aspect_len, unforeseen_aspect_len};
use crate::conjugate::Negator;
use crate::teiru_aspect::SAHEN_LIGHT_VERB;
use jk_trans_lexicon::negation_potential::negates_as_potential;
use jk_trans_lexicon::negative_ability::{AfterDenial, BeforeVerb, denies_with_mot};

pub struct FunctionView<'t> {
    tokens: Cow<'t, [Token]>,
    skip: usize,
}

impl<'t> FunctionView<'t> {
    fn borrowed(tokens: &'t [Token]) -> Self {
        Self { tokens: Cow::Borrowed(tokens), skip: 0 }
    }

    fn owned(tokens: Vec<Token>) -> Self {
        Self { tokens: Cow::Owned(tokens), skip: 0 }
    }

    pub fn tokens(&self) -> &[Token] {
        &self.tokens[self.skip..]
    }

    fn drop_front(&mut self, count: usize) {
        self.skip += count;
    }

    fn drop_all(&mut self) {
        self.skip = self.tokens.len();
    }

    fn rewrite(&mut self, tokens: Vec<Token>) {
        *self = Self::owned(tokens);
    }

    fn swap_in(&mut self, tokens: Vec<Token>) -> Self {
        std::mem::replace(self, Self::owned(tokens))
    }
}

pub struct SugiRewrite<'t> {
    pub original: FunctionView<'t>,
    pub content: Option<Vec<Token>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WonderClose {
    Deoni,
    Go,
}

#[derive(Clone, Copy)]
pub struct TailFacts {
    pub kudasai_request: bool,
    pub is_kizuku: bool,
    pub is_notice: bool,
    pub progressive_negation: Option<ProgressiveNegation>,
    pub perfect_negation_at: Option<usize>,
    pub wonder_close: Option<WonderClose>,
}

pub struct PreparedTail<'t> {
    pub function: FunctionView<'t>,
    pub stem: Stem,
    pub unadjusted_stem: Stem,
    pub sugi: Option<SugiRewrite<'t>>,
    pub absorbed_content: Option<Vec<Token>>,
    pub facts: TailFacts,
}

impl PreparedTail<'_> {
    pub fn chain_content(&self) -> Option<&[Token]> {
        self.sugi
            .as_ref()
            .and_then(|rewrite| rewrite.content.as_deref())
            .or(self.absorbed_content.as_deref())
    }
}

pub fn function_start_of(bunsetsu: &Bunsetsu, function_tokens: &[Token]) -> Option<usize> {
    bunsetsu
        .function
        .end
        .checked_sub(function_tokens.len())
        .filter(|&start| start >= bunsetsu.function.start)
}

pub struct ChainStems {
    pub passive_lexical_stem: Option<LexicalPassive>,
    pub te_aru_passive_stem: Option<LexicalPassive>,
    pub sino_verbal_passive_stem: Option<Stem>,
    pub move_verb_stem: Option<Stem>,
}

pub fn prepare_tail<'t>(
    head: &PredicateHead<'t>,
    fixed_record: Option<(FixedKind, FixedCopula)>,
    short_causative_passive: Option<&ShortCausativePassive>,
    ki_idiom: Option<KiIdiom>,
    stem: Stem,
) -> PreparedTail<'t> {
    let mut function = initial_function_view(head.tokens, head.bunsetsu);
    let stem = lift_te_focus(&mut function, stem);
    let sugi = rewrite_sugi_tail(head, &mut function);
    let unadjusted_stem = stem.clone();
    let mut stem = stem;
    let absorbed_content = absorb_passive_reru(
        head.dictionary,
        head.content_tokens,
        &mut function,
        short_causative_passive,
        &mut stem,
    );
    let stem = rewrite_fixed_tail(fixed_record, &mut function, stem);
    let (stem, facts) = adjust_function_tail(head, ki_idiom, &mut function, stem);
    let stem = lift_contrast_focus(head, stem);
    PreparedTail { function, stem, unadjusted_stem, sugi, absorbed_content, facts }
}

pub fn lexical_chain_stems(
    head: &PredicateHead<'_>,
    function_tokens: &[Token],
    stem: &Stem,
    has_honorific_prefix: bool,
    is_suru_bunsetsu: bool,
) -> ChainStems {
    let passive_lexical_stem = lexical_passive_stem(&PassiveSite {
        dictionary: head.dictionary,
        ctx: head.ctx,
        content_tokens: head.content_tokens,
        function_tokens,
        host_tokens: attached_host_tokens(head),
        stem,
        is_suru_bunsetsu,
        has_honorific_prefix,
    })
    .map(LexicalPassive::new);
    let te_aru_passive_stem = te_aru_passive_stem(head, function_tokens, is_suru_bunsetsu);
    let sino_verbal_passive_stem =
        sino_verbal_passive_stem(head.dictionary, stem, passive_lexical_stem.is_some());
    let move_verb_stem = move_verb_stem(head.dictionary, function_tokens);
    ChainStems { passive_lexical_stem, te_aru_passive_stem, sino_verbal_passive_stem, move_verb_stem }
}

fn te_aru_passive_stem(
    head: &PredicateHead<'_>,
    function_tokens: &[Token],
    is_suru_bunsetsu: bool,
) -> Option<LexicalPassive> {
    let [te, aru, ..] = function_tokens else { return None };
    let is_te_aru = te.is_te_de() && aru.is_lemma(pos::VERB_NON_INDEPENDENT, "有る");
    if !is_te_aru || is_suru_bunsetsu {
        return None;
    }
    passive_stem_from_content(head.dictionary, head.content_tokens).map(LexicalPassive::new)
}

pub fn is_suru_head(head: &PredicateHead<'_>) -> bool {
    is_suru_content(head.content_tokens)
        && !head.phrase_stem.is_some_and(|phrase| !phrase.text.ends_with('하'))
}

pub fn fixed_predicate_record(bunsetsu: &Bunsetsu) -> Option<(FixedKind, FixedCopula)> {
    match bunsetsu.own_op() {
        Some(ConstructionOp::FixedPredicate { kind, copula }) => Some((kind, copula)),
        _ => None,
    }
}

pub fn initial_function_view<'t>(
    tokens: &'t [Token],
    bunsetsu: &Bunsetsu,
) -> FunctionView<'t> {
    let base = bunsetsu.function(tokens);
    let gachi_function = (bunsetsu.rule_id == SegRule::GachiSuffix)
        .then(|| gachi_easy_function(base))
        .flatten();
    let expanded_function = expand_contracted_te(
        gachi_function.as_deref().unwrap_or(base),
        &tokens[bunsetsu.span.end.min(tokens.len())..],
    );
    match expanded_function.or(gachi_function) {
        Some(rewritten) => FunctionView::owned(rewritten),
        None => FunctionView::borrowed(base),
    }
}

fn lift_te_focus(function: &mut FunctionView<'_>, stem: Stem) -> Stem {
    let tokens = function.tokens();
    let focused = (0..tokens.len()).find_map(|te| {
        crate::transfer::bunsetsu::te_focus_joining_auxiliary(tokens, te).map(|focused| (te, focused))
    });
    let Some((te, focused)) = focused else {
        return stem;
    };
    let mut without_focus = tokens.to_vec();
    if focused.contracted {
        without_focus[te] = tokens[te].te_without_wa();
    } else {
        without_focus.remove(te + 1);
    }
    function.rewrite(without_focus);
    stem.with_focus(Some(focused.focus))
}

fn lift_contrast_focus(head: &PredicateHead<'_>, stem: Stem) -> Stem {
    let head_token = head.content_tokens.first();
    let hosts = head.ctx.prev.previous_contrast_focus
        && contrast_negation_host(head_token, head.bunsetsu.function(head.tokens));
    if hosts { contrast_focused_stem(head_token, stem) } else { stem }
}

pub fn rewrite_sugi_tail<'t>(
    head: &PredicateHead<'t>,
    function: &mut FunctionView<'t>,
) -> Option<SugiRewrite<'t>> {
    if !matches!(head.bunsetsu.own_op(), Some(ConstructionOp::SugiNominal { .. })) {
        return None;
    }
    if let Some(nanja) = sugi_janai_as_nanja(function.tokens()) {
        function.rewrite(nanja);
    }
    let (rewritten, form) = sugi_shaped_function(function.tokens())?;
    let original = function.swap_in(rewritten);
    let content = head.content_tokens.split_last().map(|(sugi, before)| {
        let mut sugi_content = before.to_vec();
        sugi_content.push(sugi_head_token(sugi, form));
        sugi_content
    });
    Some(SugiRewrite { original, content })
}

pub fn absorb_passive_reru(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    function: &mut FunctionView<'_>,
    short_causative_passive: Option<&ShortCausativePassive>,
    stem: &mut Stem,
) -> Option<Vec<Token>> {
    if short_causative_passive.is_some_and(|short| {
        short.agent_active
            || short.stem.outer_is_passive_ge_doe()
            || crate::transfer::inflection::outer_is_obligation(&short.stem)
    })
        && function.tokens().first().is_some_and(|aux| aux.is_lemma(pos::AUX_VERB, "れる"))
    {
        let second_verb =
            v2_after_voice_stem(dictionary, content_tokens, function.tokens(), 1, stem);
        let absorbed = 1 + usize::from(second_verb.is_some());
        let mut absorbed_content = None;
        if function.tokens().len() == absorbed {
            absorbed_content = content_tokens.last().map(|head| {
                vec![Token { form: function.tokens()[absorbed - 1].form, ..head.clone() }]
            });
        }
        function.drop_front(absorbed);
        if let Some(wrapped) = second_verb {
            *stem = wrapped;
        }
        return absorbed_content;
    }
    None
}

pub fn rewrite_fixed_tail(
    fixed_record: Option<(FixedKind, FixedCopula)>,
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> Stem {
    let Some((kind, copula)) = fixed_record else {
        return stem;
    };
    let (rewritten, replaced) = fixed_predicate_tail(kind, copula, function.tokens());
    function.rewrite(rewritten);
    replaced.unwrap_or(stem)
}

pub fn adjust_function_tail(
    head: &PredicateHead<'_>,
    ki_idiom: Option<KiIdiom>,
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> (Stem, TailFacts) {
    let PredicateHead { tokens, bunsetsu, ctx, content_tokens, .. } = *head;
    let kudasai_request = is_kudasai_request(content_tokens, function.tokens());
    if kudasai_request {
        function.drop_all();
    }
    let casual_function = normalize_casual_tail(
        content_tokens,
        function.tokens(),
        ctx.previous_content_last_token,
        ctx.next.content_first_token,
    );
    if let Some(rewritten) = casual_function {
        function.rewrite(rewritten);
    }
    let mut stem = mark_japanese_negator(content_tokens, function.tokens(), stem);
    stem.ability_denied_with_mot = denies_ability_with_mot(tokens, bunsetsu);
    let stem = apply_dou_ka_suru(ctx, function, stem);
    let stem = apply_hear_role(tokens, bunsetsu, content_tokens, function, stem);
    let is_notice = ki_idiom == Some(KiIdiom::Notice);
    let is_kizuku = is_notice
        || matches!(
            content_tokens,
            [only] if only.is(pos::VERB) && only.lemma.as_ref() == "気付く"
        );
    let kizuku_progressive_negation = is_kizuku
        && progressive_prefix_len(function.tokens(), 0)
            .is_some_and(|skip| starts_with_negation(&function.tokens()[skip..]));
    let stem = apply_kizuku(ki_idiom, (is_kizuku, is_notice), function, stem);
    let (stem, progressive_negation) =
        apply_progressive_negation(head, ki_idiom, is_kizuku, function, stem);
    let perfect_negation_at = if progressive_negation.is_none()
        && progressive_negation_allowed(head, ki_idiom, is_kizuku)
    {
        perfect_negation_behind_auxiliaries(head, function, &stem)
    } else {
        None
    };
    let progressive_negation = if kizuku_progressive_negation {
        Some(ProgressiveNegation::NoticeMissed)
    } else {
        progressive_negation
    };
    let follows_quote =
        tokens[..bunsetsu.span.start].last().is_some_and(Token::is_quote_particle);
    let stem = think_unless_framed(ctx, content_tokens, follows_quote, stem);
    let (stem, wonder_close) = apply_wonder_thought(ctx, content_tokens, function, stem);
    let facts = TailFacts {
        kudasai_request,
        is_kizuku,
        is_notice,
        progressive_negation,
        perfect_negation_at,
        wonder_close,
    };
    (stem, facts)
}

fn denies_ability_with_mot(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let end = bunsetsu.function.end.max(bunsetsu.content.end);
    let Some(negation_at) = (bunsetsu.content.start..end).find(|&at| is_verb_negation(&tokens[at]))
    else {
        return false;
    };
    let denied_twice = tokens[negation_at].surface.as_ref() == "ざる";
    if denied_twice {
        return false;
    }
    let inside = &tokens[bunsetsu.content.start..negation_at];
    let Some(verb_at) = inside
        .iter()
        .rposition(|token| !token.is_masu() && !is_ability_auxiliary(token))
        .map(|at| at + bunsetsu.content.start)
        .filter(|&at| tokens[at].is(pos::VERB) && !tokens[at].mark.repeated_potential)
        .filter(|&at| !semantic_class::has_exact_lemma(&tokens[at], SemClass::UnableToSayVerb))
    else {
        return false;
    };
    let before = match verb_at.checked_sub(1).map(|at| &tokens[at]) {
        Some(noun) if noun.is(pos::NOUN) => BeforeVerb::Noun(noun.lemma.sense_free()),
        Some(link) if link.is_lemma(pos::PARTICLE, "て") => BeforeVerb::Link,
        _ => BeforeVerb::Other,
    };
    denies_with_mot(
        before,
        tokens[verb_at].lemma.sense_free(),
        after_denial(&tokens[negation_at + 1..]),
    )
}

fn is_verb_negation(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "ない") || token.is_lemma(pos::AUX_VERB, "ず")
}

fn is_ability_auxiliary(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "られる") || token.is_lemma(pos::AUX_VERB, "れる")
}

fn is_question_particle(token: &Token) -> bool {
    token.is(pos::PARTICLE) && token.lemma.sense_free() == "か"
}

fn is_guess(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "だ") || token.is_lemma(pos::AUX_VERB, "です")
}

fn asks_after_denial(rest: &[Token]) -> bool {
    match rest {
        [asked, ..] if is_question_particle(asked) => true,
        [guess, asked, ..] => is_guess(guess) && is_question_particle(asked),
        _ => false,
    }
}

fn after_denial(rest: &[Token]) -> AfterDenial {
    let Some(next) = rest.first().filter(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL)) else {
        return AfterDenial::End;
    };
    match next.lemma.sense_free() {
        "た" if next.is(pos::AUX_VERB) => AfterDenial::Past,
        "て" => AfterDenial::Te,
        "成る" => AfterDenial::Become,
        "の" => AfterDenial::No,
        _ if next.is(pos::NOUN) || next.is(pos::PRONOUN) || next.is(pos::PREFIX) => {
            AfterDenial::Noun
        }
        _ if asks_after_denial(rest) => AfterDenial::Wonder,
        _ => AfterDenial::Other,
    }
}

fn mark_japanese_negator(content: &[Token], function: &[Token], stem: Stem) -> Stem {
    match plain_negation_of(content, function) {
        Some((verb, past)) if negates_as_potential(&verb, past) => stem.negated_by(Negator::Mot),
        _ => stem,
    }
}

fn plain_negation_of(content: &[Token], function: &[Token]) -> Option<(String, bool)> {
    let tokens: Vec<&Token> = content.iter().chain(function).collect();
    let negation_at = tokens.iter().position(|token| is_verb_negation(token))?;
    let mut before = tokens[..negation_at].iter().rev().skip_while(|token| token.is_masu());
    let verb = before.next()?;
    if !verb.is(pos::VERB) {
        return None;
    }
    let lemma = verb.lemma.sense_free();
    let key = if lemma == SAHEN_LIGHT_VERB {
        let noun = before.next().filter(|noun| noun.is(pos::NOUN))?;
        format!("{}{lemma}", noun.lemma.sense_free())
    } else {
        lemma.to_string()
    };
    let past = tokens[negation_at + 1..]
        .iter()
        .take(2)
        .any(|token| token.is_lemma(pos::AUX_VERB, "た") && token.surface.as_ref() != "たら");
    Some((key, past))
}

pub fn is_kudasai_request_form(aux: &Token, function_tokens: &[Token]) -> bool {
    aux.lemma.as_ref() == "下さる"
        && (aux.form.is(JaForm::Imperative) || request_mase_follows(function_tokens))
}

fn request_mase_follows(function_tokens: &[Token]) -> bool {
    match function_tokens {
        [mase, ..] if mase.form.is(JaForm::Imperative) => is_kudasai_mase(mase),
        [mase, rest @ ..] => is_kudasai_mase(mase) && only_request_trailing(rest),
        [] => false,
    }
}

fn is_kudasai_request(content_tokens: &[Token], function_tokens: &[Token]) -> bool {
    content_tokens.last().is_some_and(|aux| {
        is_kudasai_request_form(aux, function_tokens)
            && (matches!(
                function_tokens,
                [mase, rest @ ..] if is_kudasai_mase(mase) && only_request_trailing(rest)
            ) || aux.form.is(JaForm::Imperative) && trailing_final_particles_only(function_tokens))
    })
}

fn apply_dou_ka_suru(
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> Stem {
    match ctx.pair.dou_ka_suru {
        Some(DouKaSuruRole::Event { honorific }) => {
            let event_function = dou_ka_suru_event_function(function.tokens());
            function.rewrite(event_function);
            if honorific {
                Stem::regular("있으시", PredKind::Existence).as_honorific_si()
            } else {
                Stem::new("있", PredKind::Existence)
            }
        }
        Some(DouKaSuruRole::Strange) => {
            if let Some(skip) = progressive_prefix_len(function.tokens(), 0) {
                function.drop_front(skip);
            }
            Stem::new("이상하", PredKind::Descriptive)
        }
        None => stem,
    }
}

fn apply_hear_role(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    content_tokens: &[Token],
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> Stem {
    if is_hear_past(tokens, bunsetsu, content_tokens)
        && let Some(replaced) = hear_past_function_of(function.tokens())
    {
        function.rewrite(replaced);
    }
    stem
}

fn apply_kizuku(
    ki_idiom: Option<KiIdiom>,
    (is_kizuku, is_notice): (bool, bool),
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> Stem {
    if (is_kizuku || ki_idiom == Some(KiIdiom::Care))
        && let Some(skip) = progressive_prefix_len(function.tokens(), 0)
        && starts_with_negation(&function.tokens()[skip..])
    {
        function.drop_front(skip);
    }
    if is_kizuku
        && !is_notice
        && stem.text == "깨닫"
        && progressive_prefix_len(function.tokens(), 0).is_some()
    {
        Stem::new("눈치채", PredKind::Action)
    } else {
        stem
    }
}

fn has_ready_sahen_noun(head: &PredicateHead<'_>) -> bool {
    let is_ready = |noun: &Token| semantic_class::has_base(&noun.lemma, SemClass::SahenReady);
    head.content_tokens.iter().any(is_ready)
        || head.ctx.prev.previous_nominal_ga_content_last_token.is_some_and(is_ready)
}

fn progressive_negation_allowed(
    head: &PredicateHead<'_>,
    ki_idiom: Option<KiIdiom>,
    is_kizuku: bool,
) -> bool {
    !is_kizuku && ki_idiom != Some(KiIdiom::Care) && head.ctx.prev.previous_wonder.is_none()
}

fn perfect_negation_behind_auxiliaries(
    head: &PredicateHead<'_>,
    function: &FunctionView<'_>,
    stem: &Stem,
) -> Option<usize> {
    let tokens = function.tokens();
    let span = progressive_span_after_auxiliaries(tokens).filter(|span| span.start > 0)?;
    let negation = &tokens[span.end..];
    let is_action = progressive_negation_class(head.content_tokens, stem, negation)
        == Some(ProgressiveNegation::Action);
    (starts_with_negation(negation) && is_action).then_some(span.end)
}

fn apply_progressive_negation(
    head: &PredicateHead<'_>,
    ki_idiom: Option<KiIdiom>,
    is_kizuku: bool,
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> (Stem, Option<ProgressiveNegation>) {
    let mut progressive_negation = None;
    if progressive_negation_allowed(head, ki_idiom, is_kizuku)
        && let Some(skip) = progressive_prefix_len(function.tokens(), 0)
        && starts_with_negation(&function.tokens()[skip..])
        && let Some(class) =
            adjacent_teiru_negation_class(head.content_tokens, &stem, &function.tokens()[skip..])
    {
        function.drop_front(skip);
        progressive_negation = Some(class);
    }
    let stem = if progressive_negation == Some(ProgressiveNegation::State)
        && is_korean_adjective_stative(head.content_tokens, &stem)
    {
        stative_descriptive_stem(&stem)
    } else {
        stem
    };
    if let Some(resultative) = sahen_resultative_stem(&stem)
        && progressive_negation == Some(ProgressiveNegation::Action)
        && has_ready_sahen_noun(head)
    {
        (resultative, Some(ProgressiveNegation::Completed))
    } else if progressive_negation == Some(ProgressiveNegation::Recall) {
        (Stem::new("기억나", PredKind::Action), progressive_negation)
    } else {
        (stem, progressive_negation)
    }
}

const KNOW_STEM: &str = "알";
const THINK_STEM: &str = "생각하";

fn think_unless_framed(
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    content_tokens: &[Token],
    follows_quote: bool,
    stem: Stem,
) -> Stem {
    let thinks = matches!(content_tokens, [only] if only.is(pos::VERB) && only.lemma.as_ref() == "思う");
    let framed = ctx.prev.previous_wonder == Some(WonderIdiom::Jul);
    if thinks && follows_quote && !framed && stem.text == KNOW_STEM {
        Stem::new(THINK_STEM, PredKind::Action)
    } else {
        stem
    }
}

fn apply_wonder_thought(
    ctx: &crate::transfer::grammar::NeighborContext<'_>,
    content_tokens: &[Token],
    function: &mut FunctionView<'_>,
    stem: Stem,
) -> (Stem, Option<WonderClose>) {
    let mut wonder_close = None;
    let stem = match (ctx.prev.previous_wonder, content_tokens) {
        (Some(idiom), [only]) if only.is(pos::VERB) && only.lemma.as_ref() == "思う" => {
            let follow = classify_thought_follow(function.tokens());
            match (idiom, follow) {
                (_, ThoughtFollow::Tara) => {
                    wonder_close = Some(WonderClose::Deoni);
                    Stem::new("하", PredKind::Action)
                }
                (WonderIdiom::Gat, _) => Stem::new("같", PredKind::Descriptive),
                (WonderIdiom::Sip, _) => {
                    if let Some(skip) = progressive_prefix_len(function.tokens(), 0) {
                        function.drop_front(skip);
                    }
                    Stem::new("싶", PredKind::Descriptive)
                }
                (WonderIdiom::Bare, _)
                | (
                    WonderIdiom::Jul | WonderIdiom::Na,
                    ThoughtFollow::Past | ThoughtFollow::Held | ThoughtFollow::Joined,
                )
                | (WonderIdiom::Jul, ThoughtFollow::Unforeseen) => {
                    if follow == ThoughtFollow::Joined && idiom == WonderIdiom::Jul {
                        wonder_close = Some(WonderClose::Go);
                    }
                    let aspect = unforeseen_aspect_len(function.tokens())
                        .unwrap_or_else(|| thought_aspect_len(function.tokens()));
                    function.drop_front(aspect);
                    let lemma = if idiom == WonderIdiom::Jul { KNOW_STEM } else { "하" };
                    Stem::new(lemma, PredKind::Action)
                }
                (_, ThoughtFollow::Other | ThoughtFollow::Unforeseen) if stem.text == KNOW_STEM => Stem::new(THINK_STEM, PredKind::Action),
                _ => stem,
            }
        }
        _ => stem,
    };
    (stem, wonder_close)
}

pub fn sino_verbal_passive_stem(
    dictionary: &Dictionary,
    stem: &Stem,
    has_lexical_passive: bool,
) -> Option<Stem> {
    if has_lexical_passive {
        return None;
    }
    stem.text.strip_suffix('하').and_then(|noun| {
        if noun.chars().count() >= 2 && dictionary.is_sino_verbal_noun(noun) {
            let layer = Layer::passive(PassiveForm::Doe, Join::Text, "되");
            Some(Stem::layered_text_over(stem, noun, PredKind::Action, layer))
        } else {
            None
        }
    })
}

pub fn move_verb_stem(dictionary: &Dictionary, function_tokens: &[Token]) -> Option<Stem> {
    let ni = function_tokens.first()?;
    if !ni.is_surface(pos::CASE_PARTICLE, "に") {
        return None;
    }
    let verb = function_tokens.get(1)?;
    if !is_move_verb(verb) {
        return None;
    }
    let entry = realize_content_word(dictionary, verb)?;
    Stem::from_entry(entry, PredKind::Action)
}
