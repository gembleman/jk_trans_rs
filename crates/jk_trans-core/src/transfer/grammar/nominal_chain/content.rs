use jk_trans_rules_ir::lexicon_rules::CollocCondSet;
use crate::noun_class::{self, NounClass};
use crate::transfer::grammar::{NextContext, headword_government_key_of};
use crate::transfer::grammar::predicate_chain::contrast_negation_host;
use crate::verb_government;
use crate::gloss_predicate;
use crate::transfer::lexicon::{SHAPED_POS, is_suru_capable_noun};
use super::*;

pub mod demonstrative;
pub mod person_host;
pub mod word_stages;
pub mod word_table;

pub use demonstrative::interpret_demonstrative_adverb_predicate;
pub use word_stages::{translate_content_words, translate_content_words_at};

pub fn is_ni_naru_complement(
    tail: &NominalTail,
    particles: &[ParticleKind],
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    matches!(
        tail,
        NominalTail::Copula(inflection)
            if inflection.ending.typed.ni_form && inflection.polarity == Polarity::Affirmative
    ) && particles.is_empty()
        && quote_next.next_is_naru()
        && matches!(bunsetsu.function(tokens), [ni] if ni.is_da_aux() && ni.surface.as_ref() == "に")
}

pub fn bare_mimetic_modifier(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    next: QuoteNextContext<'_>,
) -> bool {
    let function_is_bare_or_no = match bunsetsu.function(tokens) {
        [] => true,
        [no] => no.is_surface(pos::CASE_PARTICLE, "の"),
        _ => false,
    };
    head.is(pos::ADJECTIVAL_NOUN)
        && crate::kana::is_reduplicated_kana(&head.surface)
        && function_is_bare_or_no
        && next.head_attached
        && tokens
            .get(bunsetsu.span.end..)
            .and_then(|rest| rest.iter().find(|token| !token.is_surface(pos::COMMA, "、")))
            .is_some_and(|token| {
                let is_shii_adjective_fragment = semantic_class::has_sym(token.surface.sym(), SemClass::ShiiSuffixSurface);
                let repeats_mimetic_head = head.surface.starts_with(token.surface.as_ref())
                    || token.surface.starts_with(head.surface.as_ref());
                (token.is(pos::NOUN_COMMON) || token.is(pos::PRONOUN)) && !is_shii_adjective_fragment && !repeats_mimetic_head
            })
}

pub fn interrogative_compound(
    dictionary: &Dictionary,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    next: QuoteNextContext<'_>,
) -> Option<NominalWord> {
    let [token] = bunsetsu.content(tokens) else {
        return None;
    };
    let function = bunsetsu.function(tokens);
    if !function
        .first()
        .is_some_and(|copula| copula.is_da_or_desu_aux())
        || !(next.is_question_punct()
            || function
                .iter()
                .any(|tail| tail.is_surface(pos::FINAL_PARTICLE, "か")))
        || !token.is(pos::NOUN_COMMON)
        || peek_content_word(dictionary, token).is_some()
    {
        return None;
    }
    let noun = token
        .lemma
        .as_ref()
        .strip_prefix('何')
        .filter(|noun| !noun.is_empty())?;
    if counter_table(noun).is_some()
        || crate::transfer::rewrite_table::CommonList::UnitsAskedWithNani.contains(noun)
    {
        return None;
    }
    let head = Token::new(noun, "名詞-普通名詞-一般", noun);
    let entry = realize_content_word(dictionary, &head)?;
    if entry.shape.has(GlossShape::PREDICATE) || entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    Some(NominalWord::plain(
        format!("무슨 {}", entry.korean),
        "lex.interrogative_compound",
    ))
}

struct ShapedCall<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    head: &'a Token,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
}

impl ShapedCall<'_> {
    fn is_ni_naru_complement(&self, tail: &NominalTail, particles: &[ParticleKind]) -> bool {
        is_ni_naru_complement(tail, particles, self.tokens, self.bunsetsu, self.quote_next)
    }

    fn function_part(&self) -> Option<(Vec<ParticleKind>, NominalTail)> {
        interpret_function_part(self.origins, self.tokens, self.bunsetsu, self.head, self.quote_next)
    }

    fn is_indirect_question(&self) -> bool {
        let Some((particles, tail)) = self.function_part() else { return false };
        let [ParticleKind::IndirectQuestion] = particles.as_slice() else { return false };
        tail == NominalTail::None
    }

    fn noun_path_gloss_is_predicate(&self) -> bool {
        peek_content_word(self.dictionary, self.head)
            .is_some_and(|entry| entry.shape.has(GlossShape::PREDICATE))
    }

    fn quote_particle_ending(&self) -> Option<FrameEnding> {
        let function = self.bunsetsu.function(self.tokens);
        let is_ka = |token: &Token| token.is_surface(pos::ADVERBIAL_PARTICLE, "か");
        let ending = match function {
            [to, ka] if to.is_surface(pos::CASE_PARTICLE, "と") && is_ka(ka) => Some(ir::TOKA),
            [ka] if is_ka(ka) && !self.quote_next.is_final() => Some(ir::EMBEDDED_QUESTION_PLAIN),
            [ka, ..] if is_ka(ka) => {
                return copula_embedded_question_particle(function, &self.quote_next)
                    .map(|foci| ir::embedded_question(false, foci));
            }
            _ => None,
        };
        ending.filter(|_| self.noun_path_gloss_is_predicate())
    }

    fn apply_bare_case_frame(&self, particles: &mut Vec<ParticleKind>) {
        apply_case_frame(particles, self.quote_next, self.head, self.tokens, self.bunsetsu);
    }

    fn naru_complement_match(&self, words: Vec<NominalWord>) -> NominalChainMatch {
        NominalChainMatch {
            words,
            particles: vec![ParticleKind::Complement],
            rule_id: "chain.shaped_nominal_naru",
            ..Default::default()
        }
    }

    fn next_is_naru_verb(&self) -> bool {
        self.tokens
            .get(self.bunsetsu.function.end)
            .is_some_and(|next| next.has_naru_suru_lemma())
    }

    fn next_content_token(&self) -> Option<&Token> {
        self.tokens[self.bunsetsu.span.end..]
            .iter()
            .find(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
    }

    fn next_content_is_naru_or_suru(&self) -> bool {
        self.next_content_token().is_some_and(|verb| verb.has_naru_suru_lemma())
    }

    fn next_content_is_naru(&self) -> bool {
        self.next_content_token()
            .is_some_and(|verb| verb.is(pos::VERB) && verb.lemma.as_ref() == "成る")
    }

    fn is_object_complement_of_suru(&self) -> bool {
        self.next_content_is_naru_or_suru() && has_open_object_before(self.tokens, self.bunsetsu)
    }

    fn is_kimaru_certain_ni(&self) -> bool {
        self.quote_next.follow.next_is_kimatteru()
            && matches!(self.bunsetsu.function(self.tokens), [ni] if ni.is_ni_case_or_copula())
    }
}

pub(super) fn noun_path_predicate_stem(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    let entry = realize_content_word(dictionary, head)
        .or_else(|| lookup_gap_word(dictionary, head))?;
    if !entry.shape.has(GlossShape::PREDICATE) {
        return entry.ko.adnominal.then(|| adnominal_gloss_stem(entry.korean)).flatten();
    }
    ShapedAdjective::of_entry(head, entry)
        .filter(|adjective| !adjective.conj.is_finished())?
        .stem()
}

fn quote_adjective_hada_stem(first: ParticleKind, head: &Token, gloss: &str) -> Option<Stem> {
    if first != ParticleKind::QuoteAdjective {
        return None;
    }
    ShapedAdjective::of_noun_gloss(head, gloss)?.stem()
}

pub const BY_ONESELF: &str = " 스스로";
const ONESELF: &str = "자신";
const NOMINALIZED_ENDING: &str = "ㅁ";
const PREDICATE_TOPIC: &str = "는 건";

impl PredicateGlossForm {
    fn realize(self, stem: &Stem) -> String {
        match self {
            Self::AdnominalModifier | Self::AdnominalNominalizer => {
                realize_adnominal(stem, Tense::NonPast)
            }
            Self::Nominalized => stem.attach_eu(NOMINALIZED_ENDING),
            Self::Declarative => {
                crate::transfer::inflection::quotative_declarative_plain(stem, Tense::NonPast)
            }
            Self::Adverbial => crate::transfer::inflection::realize_adverbial(stem),
        }
    }

    fn retarget(self, particles: &mut Vec<ParticleKind>) {
        match self {
            Self::AdnominalModifier => particles.clear(),
            Self::AdnominalNominalizer => particles[0] = ParticleKind::NominalizerNoAdnominal,
            Self::Adverbial => {
                particles.remove(0);
            }
            Self::Nominalized | Self::Declarative => {}
        }
    }
}

fn is_adnominal_only_shaped_head(head: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN_TARI)
        || head.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
        || head.is_deictic_adnominal_lemma()
}

const ADVERBIAL_CASE_E: &str = "에";

fn is_noun_slot_particle(kind: ParticleKind) -> bool {
    match kind.josa_slot() {
        KoJosaSlot::FinalCase | KoJosaSlot::FinalDelimiter => true,
        KoJosaSlot::Semantic => {
            !matches!(kind, ParticleKind::Comitative | ParticleKind::Dative { .. })
        }
        KoJosaSlot::Postposition | KoJosaSlot::NonJosa => kind == ParticleKind::Genitive,
    }
}

fn slot_predicate_form(
    first: ParticleKind,
    particles: &[ParticleKind],
    quote_next: QuoteNextContext<'_>,
) -> Option<PredicateGlossForm> {
    let form = first.predicate_gloss_form()?;
    if form != PredicateGlossForm::AdnominalModifier {
        return Some(form);
    }
    if particles.len() != 1 {
        return None;
    }
    if quote_next.head_is_nominal || quote_next.site.is_comma() {
        return Some(form);
    }
    quote_next.is_final().then_some(PredicateGlossForm::AdnominalNominalizer)
}

pub fn drop_adverbial_case_before_genitive(content: &[Token], chain: &mut NominalChainMatch) {
    let Some(head) = content.last() else { return };
    if chain.tail != NominalTail::None
        || chain.particles != [ParticleKind::Genitive]
        || !head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE)
    {
        return;
    }
    let Some(word) = chain.words.last_mut() else { return };
    if !word.is_untouched(&[head.lemma.as_ref()]) {
        return;
    }
    let stem = word
        .korean
        .strip_suffix(ADVERBIAL_CASE_E)
        .filter(|stem| !stem.is_empty())
        .map(str::to_owned);
    if let Some(stem) = stem {
        word.set_text(stem);
    }
}

const HALF_DONE_NOUN: &str = "掛け";
const HALF_DONE_THING: &str = "다 만 것";
const HALF_DONE_MODIFIER: &str = "다 만";

pub fn modify_as_half_done(content: &[Token], chain: &mut NominalChainMatch) {
    let Some(head) = content.last() else { return };
    if chain.tail != NominalTail::None
        || chain.particles != [ParticleKind::Genitive]
        || !head.is(pos::NOUN)
        || !head.lemma_base().ends_with(HALF_DONE_NOUN)
    {
        return;
    }
    let Some(word) = chain.words.last_mut() else { return };
    let Some(verb) = word.korean.strip_suffix(HALF_DONE_THING) else { return };
    let modifier = format!("{verb}{HALF_DONE_MODIFIER}");
    word.set_text(modifier);
    chain.particles.clear();
}

fn mimetic_noun_stem(dictionary: &Dictionary, head: &Token, word: &NominalWord) -> Option<Stem> {
    if !(word.adverb_gloss
        || crate::transfer::lexicon::is_adverb_row_gloss(dictionary, head, &word.korean))
    {
        return None;
    }
    let entry = crate::transfer::lexicon::shaped_hada_row_of_shared_sense(dictionary, head)?;
    ShapedAdjective::of_entry(head, entry)
        .filter(|adjective| !adjective.conj.is_finished())?
        .stem()
}

fn adverb_attribute_stem(
    dictionary: &Dictionary,
    head: &Token,
    word: &NominalWord,
) -> Option<Stem> {
    if !(word.adverb_gloss
        || crate::transfer::lexicon::is_adverb_row_gloss(dictionary, head, &word.korean))
    {
        return None;
    }
    let adjective = adjective_of_adverb_gloss(&word.korean)?;
    let conj = crate::conjugate::ConjOverride::Auto;
    Stem::from_dictionary_form_with(&adjective, PredKind::Descriptive, conj)
}

fn realize_adverb_gloss_in_noun_slot(
    dictionary: &Dictionary,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
    words: &mut [NominalWord],
    particles: &mut Vec<ParticleKind>,
) -> bool {
    let Some(&first) = particles.first() else { return false };
    if !head.is(pos::NOUN) || head.is(pos::ADJECTIVAL_NOUN_LIKE) {
        return false;
    }
    let Some(word) = words.last_mut() else { return false };
    if !word.is_untouched(&[head.lemma.as_ref()]) {
        return false;
    }
    if !is_noun_slot_particle(first) {
        return false;
    }
    let adverb_attribute = || {
        (first == ParticleKind::Genitive)
            .then(|| adverb_attribute_stem(dictionary, head, word))
            .flatten()
    };
    let Some(stem) = mimetic_noun_stem(dictionary, head, word).or_else(adverb_attribute) else {
        return false;
    };
    let Some(form) = slot_predicate_form(first, particles, quote_next) else { return false };
    word.set_text(form.realize(&stem));
    form.retarget(particles);
    true
}

const REPLY_ADJECTIVE: &str = "大丈夫";
const LAUGH_MARK: &str = "w";

pub fn adjective_closes_before_next(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    let Some(next) = tokens.get(bunsetsu.span.end).filter(|_| quote_next.head_attached) else { return false };
    let repeats_head = next.lemma == head.lemma;
    let laughs = next.is(pos::SYMBOL_CHARACTER) && next.surface.chars().all(|c| LAUGH_MARK.contains(c));
    let likes_without_noun = head.is(pos::ADJECTIVAL_NOUN)
        && semantic_class::has_sym(head.lemma.sym(), SemClass::LikeDislikeAdjective)
        && !next.is(pos::NOUN)
        && !next.is(pos::SUFFIX);
    repeats_head || laughs || likes_without_noun || head.lemma.as_ref() == REPLY_ADJECTIVE
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BareAdjectiveForm {
    BeforeNoun,
    BeforeAction,
    BeforeAnd,
}

impl BareAdjectiveForm {
    fn before(following: &[Token]) -> Option<Self> {
        let next = following.first()?;
        let next_is_inflected = following
            .get(1)
            .is_some_and(|after| after.is(pos::AUX_VERB));
        if next.is(pos::ADJECTIVAL_NOUN) && next_is_inflected {
            return Some(Self::BeforeAction);
        }
        if next.is_lemma(pos::CONJUNCTION, "且つ") {
            return Some(Self::BeforeAnd);
        }
        if next.is(pos::VERB) && !next.is(pos::VERB_NON_INDEPENDENT) {
            return Some(Self::BeforeAction);
        }
        let opens_noun = next.is(pos::NOUN)
            || next.is(pos::PREFIX)
            || next.is(pos::ADJECTIVAL_NOUN)
            || next.is(pos::SYMBOL_CHARACTER);
        let reads_as_adverb = next.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) && next.lemma.as_ref() != "所";
        (opens_noun && !reads_as_adverb).then_some(Self::BeforeNoun)
    }

    fn realize(self, stem: &Stem) -> String {
        match self {
            Self::BeforeNoun => realize_adnominal(stem, Tense::NonPast),
            Self::BeforeAction => crate::transfer::inflection::realize_adverbial(stem),
            Self::BeforeAnd => stem.attach("고"),
        }
    }
}

pub fn inflect_bare_adjective_gloss(
    dictionary: &Dictionary,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
    words: &mut [NominalWord],
) {
    let [head] = bunsetsu.content(tokens) else { return };
    if !bunsetsu.function(tokens).is_empty()
        || !quote_next.head_attached
        || !head.is(pos::ADJECTIVAL_NOUN_LIKE)
        || contains_punctuation(&head.surface)
    {
        return;
    }
    let Some(form) = tokens.get(bunsetsu.span.end..).and_then(BareAdjectiveForm::before) else { return };
    let form = if form == BareAdjectiveForm::BeforeNoun && quote_next.site.kind() == Some(BunsetsuKind::Predicate) {
        BareAdjectiveForm::BeforeAction
    } else {
        form
    };
    let [word] = words else { return };
    if !word.is_untouched(&[head.lemma.as_ref()]) {
        return;
    }
    if let Some(stem) = noun_path_predicate_stem(dictionary, head) {
        word.set_text(form.realize(&stem));
    }
}

pub fn restore_scaled_adjective(
    dictionary: &Dictionary,
    head: &Token,
    words: &mut [NominalWord],
    particles: &[ParticleKind],
) {
    if particles.first().copied().is_some_and(scales_adjective) {
        restore_adjective_gloss(dictionary, head, words);
    }
}

pub fn act_by_oneself(words: &mut [NominalWord], particles: &mut Vec<ParticleKind>) {
    if particles[..] != [ParticleKind::LikeText(BY_ONESELF)] {
        return;
    }
    let Some(word) = words.last_mut() else { return };
    let by_oneself = BY_ONESELF.trim_start();
    if let Some(owner) = word.korean.strip_suffix(ONESELF) {
        let text = format!("{owner}{by_oneself}");
        word.set_text(text);
    } else if !word.korean.ends_with(by_oneself) {
        return;
    }
    particles.clear();
}

fn scales_adjective(particle: ParticleKind) -> bool {
    matches!(
        particle,
        ParticleKind::CopulaOnly { shaped: true, .. } | ParticleKind::CopulaAsMuch { shaped: true, .. }
    )
}

fn restore_adjective_gloss(dictionary: &Dictionary, head: &Token, words: &mut [NominalWord]) {
    let Some(word) = words.last_mut() else { return };
    if word.korean.ends_with('다') {
        return;
    }
    let own_gloss = || {
        realize_content_word(dictionary, head)
            .filter(|entry| entry.shape.has(GlossShape::PREDICATE))
            .and_then(|entry| ShapedAdjective::of_entry(head, entry))
            .or_else(|| ShapedAdjective::of_noun_gloss(head, &word.korean))
    };
    let nominalized_gloss = || {
        crate::transfer::lexicon::shaped_hada_row_of_root(dictionary, head, &word.korean)
            .and_then(|entry| ShapedAdjective::of_entry(head, entry))
    };
    let adjective = word
        .is_untouched(&[head.lemma.as_ref()])
        .then(own_gloss)
        .flatten()
        .or_else(nominalized_gloss);
    if let Some(adjective) = adjective {
        word.set_text(adjective.korean.into_owned());
    }
}

pub fn inflect_predicate_gloss_before_particle(
    dictionary: &Dictionary,
    head: &Token,
    quote_next: QuoteNextContext<'_>,
    words: &mut [NominalWord],
    particles: &mut Vec<ParticleKind>,
) {
    let Some(&first) = particles.first() else { return };
    if realize_adverb_gloss_in_noun_slot(dictionary, head, quote_next, words, particles) {
        return;
    }
    let Some(form) = slot_predicate_form(first, particles, quote_next) else { return };
    if !head.is(pos::ADJECTIVAL_NOUN_LIKE) || contains_punctuation(&head.surface) {
        return;
    }
    if form != PredicateGlossForm::AdnominalModifier && is_adnominal_only_shaped_head(head) {
        return;
    }
    let Some(word) = words.last_mut() else { return };
    if !word.is_untouched(&[head.lemma.as_ref()]) {
        return;
    }
    let Some(stem) = noun_path_predicate_stem(dictionary, head)
        .or_else(|| quote_adjective_hada_stem(first, head, &word.korean))
    else {
        return;
    };
    let text = form.realize(&stem);
    if text != word.korean {
        word.set_text(text);
    }
    form.retarget(particles);
    let is_topic_of_clause = first == ParticleKind::QuoteTopic
        && !quote_next.is_final()
        && !quote_next.quote.licenses_tte_quote();
    if is_topic_of_clause {
        particles[0] = ParticleKind::LikeText(PREDICATE_TOPIC);
    }
}

const NI_ARGUMENT_SCAN_TOKENS: usize = 12;
const ATTENTION_LEMMA: &str = "気";

const ARGUMENT_NOUN_CLASSES: [NounClass; 8] = [
    NounClass::Abstract,
    NounClass::Emotion,
    NounClass::Place,
    NounClass::Setting,
    NounClass::Event,
    NounClass::Cause,
    NounClass::Weather,
    NounClass::Activity,
];

fn is_argument_noun(head: &Token) -> bool {
    noun_class::token_noun_classes(head)
        .first()
        .is_some_and(|class| ARGUMENT_NOUN_CLASSES.contains(class))
}

fn may_name_argument(head: &Token) -> bool {
    noun_class::token_noun_classes(head).iter().any(|class| ARGUMENT_NOUN_CLASSES.contains(class))
}

fn ni_scan_window<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> &'a [Token] {
    let rest = &tokens[bunsetsu.span.end..];
    let length = rest
        .iter()
        .take(NI_ARGUMENT_SCAN_TOKENS)
        .take_while(|token| !token.is(pos::PERIOD) && !token.is(pos::COMMA))
        .count();
    &rest[..length]
}

fn scanned_verb_at(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<usize> {
    ni_scan_window(tokens, bunsetsu)
        .iter()
        .position(|token| token.is(pos::VERB))
        .map(|offset| bunsetsu.span.end + offset)
}

fn heads_adjective_predicate(window: &[Token], at: usize) -> bool {
    window[at].is(pos::ADJECTIVE)
        && (!window[at].form.is_adjective_adverbial()
            || window.get(at + 1).is_some_and(Token::is_nai))
}

fn minds_ni_target(before_verb: &[Token]) -> bool {
    matches!(before_verb, [.., ki, wo]
        if ki.lemma.as_ref() == ATTENTION_LEMMA && wo.is_surface(pos::CASE_PARTICLE, "を"))
}

fn scanned_predicate_aims_at_ni(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let window = ni_scan_window(tokens, bunsetsu);
    (0..window.len())
        .find(|&at| window[at].is(pos::VERB) || heads_adjective_predicate(window, at))
        .is_some_and(|at| !window[at].is(pos::VERB) || minds_ni_target(&window[..at]))
}

fn scanned_attention_aims_at_ni(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let window = ni_scan_window(tokens, bunsetsu);
    window
        .iter()
        .position(|token| token.is(pos::VERB))
        .is_some_and(|at| minds_ni_target(&window[..at]))
}

fn scanned_verb_takes_ni_argument(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    scanned_verb_at(tokens, bunsetsu).is_some_and(|at| {
        verb_government::every_row_takes_ni_argument(headword_government_key_of(&tokens[at], false))
    })
}

fn scanned_verb_often_takes_ni(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    scanned_verb_at(tokens, bunsetsu).is_some_and(|at| {
        let passive = tokens.get(at + 1).is_some_and(Token::is_passive_aux);
        let verb = &tokens[at];
        match tokens[..at].last().filter(|noun| verb.is_suru_verb() && is_suru_capable_noun(noun)) {
            Some(noun) => {
                verb_government::often_takes_ni_argument(&format!("{}する", noun.lemma_base()), passive)
            }
            None => verb_government::often_takes_ni_argument(verb.lemma_base(), passive),
        }
    })
}

fn governor_takes_ni_argument(call: &ShapedCall<'_>) -> bool {
    if scanned_verb_often_takes_ni(call.tokens, call.bunsetsu) {
        return true;
    }
    match call.quote_next.next_verb().headword_argument_governor {
        Some(governor) => verb_government::every_row_takes_ni_argument(governor),
        None => scanned_verb_takes_ni_argument(call.tokens, call.bunsetsu),
    }
}

fn is_ni_target(call: &ShapedCall<'_>) -> bool {
    let argument_noun = is_argument_noun(call.head);
    may_name_argument(call.head) && scanned_attention_aims_at_ni(call.tokens, call.bunsetsu)
        || argument_noun && scanned_predicate_aims_at_ni(call.tokens, call.bunsetsu)
        || (argument_noun || has_adnominal_modifier(call.tokens, call.bunsetsu))
            && governor_takes_ni_argument(call)
}

pub(crate) fn ni_argument_marker(function: &[Token]) -> Option<DativeMarker> {
    match function {
        [ni] if ni.surface.as_ref() == "に" => Some(DativeMarker::None),
        [ni, wa] if ni.surface.as_ref() == "に" && wa.is_lemma(pos::BINDING_PARTICLE, "は") => {
            Some(DativeMarker::Topic)
        }
        [ni, mo] if ni.surface.as_ref() == "に" && mo.is_surface(pos::BINDING_PARTICLE, "も") => {
            Some(DativeMarker::Also)
        }
        _ => None,
    }
}

fn is_manner_modifier(token: &Token) -> bool {
    token.is_deictic_adnominal_lemma() || token.is(pos::ADJECTIVE)
}

fn has_adnominal_modifier(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    token_before_head(tokens, bunsetsu).is_some_and(|before| {
        !is_manner_modifier(before)
            && (is_adnominally_modified(tokens, bunsetsu) || before.is_plain_adnominal_predicate())
    })
}

fn shaped_ni_argument(call: &ShapedCall<'_>, dictionary: &Dictionary) -> Option<NominalChainMatch> {
    let noun = realize_content_word(dictionary, call.head)
        .filter(|entry| !entry.korean.ends_with('다'))?;
    let marker = ni_argument_marker(call.bunsetsu.function(call.tokens))?;
    if !call.head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
        || call.next_content_is_naru_or_suru()
        || !is_ni_target(call)
    {
        return None;
    }
    let words = vec![NominalWord {
        korean: noun.korean.to_owned(),
        spaced: noun.spaced,
        rule_id: "lex.word",
        ..Default::default()
    }
    .with_row(&noun, None)];
    let mut particles = vec![dative_kind(None, marker)];
    call.apply_bare_case_frame(&mut particles);
    Some(NominalChainMatch {
        words,
        particles,
        rule_id: "chain.shaped_ni_argument",
        ..Default::default()
    })
}

pub(super) fn is_affirmative_ni_form(inflection: &Inflection) -> bool {
    inflection.ending.typed.ni_form && inflection.polarity == Polarity::Affirmative
}

pub fn interpret_shaped(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    if contains_punctuation(&head.surface) {
        return None;
    }
    let entry = shaped_entry_row(dictionary, head)?.realize();
    let call = ShapedCall { origins, tokens, bunsetsu, head, dictionary, quote_next };
    if let Some(argument) = shaped_ni_argument(&call, dictionary) {
        return Some(argument);
    }
    let Some(adjective) = ShapedAdjective::of_entry(head, entry) else {
        return shaped_nominal(&call, &entry);
    };
    let predicate = shaped_predicate(&call, &adjective, dictionary);
    match adjective.gloss {
        AdjectiveGloss::Predicate => predicate,
        AdjectiveGloss::BasicHadaNoun | AdjectiveGloss::NominalPredicate => {
            predicate.or_else(|| shaped_nominal(&call, &entry))
        }
    }
}

pub fn quote_particle_licenses_predicate(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> bool {
    let call = ShapedCall { origins, tokens, bunsetsu, head, dictionary, quote_next };
    let Some(entry) = peek_shaped_entry(dictionary, head) else { return false };
    (call.is_indirect_question() || call.quote_particle_ending().is_some())
        && !is_adnominally_modified(tokens, bunsetsu)
        && ShapedAdjective::of_entry(head, entry).is_some()
}

fn token_before_head<'a>(tokens: &'a [Token], bunsetsu: &Bunsetsu) -> Option<&'a Token> {
    bunsetsu.content.end.checked_sub(2).and_then(|index| tokens.get(index))
}

pub(super) fn is_adnominally_modified(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    token_before_head(tokens, bunsetsu).is_some_and(|before| {
        before.is(pos::ADNOMINAL) || before.is_lemma(pos::CASE_PARTICLE, "の")
    })
}

const PREDICATIVE_QUOTE_DEGREE: &str = "고 할 정도";
const PREDICATIVE_QUOTE_DEGREE_ADVERBIAL: &str = "고 할 만큼";

pub fn interpret_shaped_quote_degree(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    if contains_punctuation(&head.surface) {
        return None;
    }
    let row = shaped_entry_row(dictionary, head)?;
    let spaced = row.entry.spaced;
    let adjective = ShapedAdjective::of_entry(head, row.entry)?;
    if adjective.shape.has(GlossShape::NOUN_COPULA) {
        return None;
    }
    row.realize();
    let call = ShapedCall { origins, tokens, bunsetsu, head, dictionary, quote_next };
    let (mut particles, tail) = call.function_part()?;
    let degree = match particles.first()? {
        ParticleKind::QuoteDegree => PREDICATIVE_QUOTE_DEGREE,
        ParticleKind::QuoteDegreeAdverbial => PREDICATIVE_QUOTE_DEGREE_ADVERBIAL,
        _ => return None,
    };
    particles[0] = ParticleKind::LikeText(degree);
    if tail == NominalTail::None {
        call.apply_bare_case_frame(&mut particles);
    }
    let stem = adjective.stem()?;
    let word = NominalWord {
        korean: crate::transfer::inflection::quotative_declarative_plain(&stem, Tense::NonPast),
        spaced,
        rule_id: "lex.word",
        ..Default::default()
    };
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![word],
        particles,
        tail,
        rule_id: "chain.shaped_quote_degree",
    })
}

const TARI_COPULA_LEMMA: &str = "たり-断定";

pub fn is_tari_copula_adnominal(copula: &Token) -> bool {
    copula.is_lemma(pos::AUX_VERB, TARI_COPULA_LEMMA) && copula.form.is_plain(JaForm::Adnominal)
}

fn is_tari_adnominal(head: &Token, copula: &Token) -> bool {
    head.is(pos::ADJECTIVAL_NOUN_TARI) && is_tari_copula_adnominal(copula)
}

pub fn basic_hada_adjective_adnominal(head: &Token, korean: &str) -> Option<NominalChainMatch> {
    let stem = ShapedAdjective::of_noun_gloss(head, korean)?
        .stem()?
        .with_source(head.lemma.clone(), crate::conjugate::LexVia::Dictionary);
    let inflection = Inflection::plain(FrameEnding::ADNOMINAL, "chain.tari_basic_adjective");
    Some(NominalChainMatch::predicate(stem, inflection, "chain.tari_basic_adjective"))
}

pub fn tari_suru_adjective_stem(dictionary: &Dictionary, head: &Token) -> Option<Stem> {
    ShapedAdjective::of_tari_head(dictionary, head)?.stem()
}

fn is_content_predicate(token: &Token) -> bool {
    (token.is(pos::VERB) && !token.is(pos::VERB_NON_INDEPENDENT))
        || (token.is(pos::ADJECTIVE) && !token.is(pos::ADJECTIVE_NON_INDEPENDENT))
}

fn is_adverbial_te_link(rest: &[Token]) -> bool {
    matches!(rest, [te, linked, ..] if te.is_te_de() && is_content_predicate(linked))
}

pub fn is_tari_suru_host(after_to: &[Token]) -> bool {
    let [suru, rest @ ..] = after_to else { return false };
    suru.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        && !rest.first().is_some_and(is_content_predicate)
        && !is_adverbial_te_link(rest)
}

const SUBJECT_SCAN_TOKENS: usize = 8;

fn clause_subject(tokens: &[Token], index: usize) -> Option<&Token> {
    let before = tokens.get(..index)?;
    let mut scanned = before
        .iter()
        .rev()
        .take(SUBJECT_SCAN_TOKENS)
        .take_while(|token| !token.is(pos::PERIOD) && !token.is(pos::COMMA));
    let marker = scanned.position(|token| {
        token.is_lemma(pos::CASE_PARTICLE, "が") || token.is_lemma(pos::BINDING_PARTICLE, "は")
    })?;
    before.len().checked_sub(marker + 2).and_then(|at| tokens.get(at))
}

fn subject_class_shaped_stem(
    call: &ShapedCall<'_>,
    dictionary: &Dictionary,
    adjective: &ShapedAdjective<'_>,
) -> Option<Stem> {
    let subject = clause_subject(call.tokens, call.bunsetsu.span.start)?;
    let class = *noun_class::token_noun_classes(subject).first()?;
    let class_key = noun_class::class_key(class);
    let verbs = [call.head.lemma.as_ref(), call.head.lemma_base(), call.head.surface.as_ref()];
    let hit = crate::dictionary::CollocationTable::IN_PRIORITY_ORDER.into_iter().find_map(|table| {
        ["は", "が"]
            .into_iter()
            .find_map(|particle| dictionary.collocation_in_table(table, &[subject.lemma.as_ref(), &class_key], particle, &verbs, CollocCondSet::NONE))
    })?;
    let kind = if hit.descriptive { PredKind::Descriptive } else { PredKind::Action };
    let conj = if hit.conj.is_explicit_class() { hit.conj } else { adjective.conj };
    Stem::from_dictionary_form_with(hit.phrase, kind, conj)
}

const LIKING_VERB_STEMS: [(&str, &str); 2] = [("좋아하고", "좋다"), ("싫어하고", "싫다")];
const LINKING_ENDING: &str = "고";

pub(super) fn liked_state_stem(
    tokens: &[Token],
    predicate_at: usize,
    adjective: &ShapedAdjective<'_>,
) -> Option<Stem> {
    if !super::role::likes_a_state(tokens, predicate_at) {
        return None;
    }
    let linked = adjective.stem()?.attach(LINKING_ENDING);
    let (lead, state) = LIKING_VERB_STEMS
        .iter()
        .find_map(|&(verb, state)| linked.strip_suffix(verb).map(|lead| (lead, state)))?;
    let predicate = crate::hangul::concat(lead, state);
    Stem::from_dictionary_form_with(&predicate, PredKind::Descriptive, ConjOverride::Auto)
}

fn shaped_predicate(
    call: &ShapedCall<'_>,
    adjective: &ShapedAdjective<'_>,
    dictionary: &Dictionary,
) -> Option<NominalChainMatch> {
    let class_stem = subject_class_shaped_stem(call, dictionary, adjective);
    let reads_row_gloss = class_stem.is_none();
    let stem = class_stem
        .or_else(|| liked_state_stem(call.tokens, call.bunsetsu.span.start, adjective))
        .or_else(|| adjective.stem())?
        .with_source(call.head.lemma.clone(), crate::conjugate::LexVia::Dictionary);
    if adjective.shape.has(GlossShape::NOUN_COPULA)
        && let Some(noun) = stem.text.strip_suffix('이')
    {
        return shaped_copula_noun(call, noun);
    }
    let mut inflection = shaped_inflection(call)?;
    if states_no_verb_deed(adjective, &inflection) {
        return None;
    }
    if reads_row_gloss
        && let Some(row_adverbial) = shaped_row_adverbial(call, adjective, &inflection)
    {
        return Some(row_adverbial);
    }
    if let Some(fixed) = shaped_hi_adverbial(&stem, &inflection) {
        return Some(fixed);
    }
    if ir::has_relation(inflection.ending, Rel::And) && is_fullness_shaped(call.head) {
        let sequence = ir::retarget_relation(inflection.ending, ir::relation(Rel::Sequence));
        inflection.replace_ending(sequence);
    }
    if is_affirmative_ni_form(&inflection)
        && crate::transfer::bunsetsu::is_kana_ippai_noun(call.head)
        && !call.next_content_is_naru_or_suru()
    {
        return Some(NominalChainMatch::fixed("가득", "chain.shaped_gadeuk_adverbial"));
    }
    if ir::has_relation(inflection.ending, Rel::CondDeclarative)
        && inflection.tense != crate::transfer::inflection::Tense::Past
    {
        let condition = ir::retarget_relation(inflection.ending, ir::relation(Rel::Condition));
        inflection.replace_ending(condition);
    }
    Some(NominalChainMatch::predicate(stem, inflection, "chain.shaped_predicate"))
}

fn shaped_copula_noun(call: &ShapedCall<'_>, noun: &str) -> Option<NominalChainMatch> {
    let (mut particles, tail) = call.function_part()?;
    if !particles.is_empty() {
        return None;
    }
    let words = vec![NominalWord::plain(noun, "lex.word")];
    if let NominalTail::Copula(inflection) = &tail
        && is_affirmative_ni_form(inflection)
        && noun.ends_with("대로")
        && !call.is_ni_naru_complement(&tail, &particles)
        && !call.next_is_naru_verb()
    {
        return Some(NominalChainMatch {
            words,
            particles,
            rule_id: "chain.shaped_nominal_adverb",
            ..Default::default()
        });
    }
    if call.is_ni_naru_complement(&tail, &particles) {
        return Some(call.naru_complement_match(words));
    }
    if tail == NominalTail::None {
        call.apply_bare_case_frame(&mut particles);
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words,
        particles,
        tail,
        rule_id: "chain.shaped_copula_noun",
    })
}

fn is_conditional_nara(token: &Token) -> bool {
    token.is_da_aux() && token.surface.as_ref() == "なら" && token.form == CForm::CONDITIONAL_GENERAL
}

fn is_conditional_function(function: &[Token]) -> bool {
    match function {
        [nara] => is_conditional_nara(nara),
        [nara, ba] => is_conditional_nara(nara) && ba.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"),
        _ => false,
    }
}

fn is_adnominal_hodo_function(function: &[Token]) -> bool {
    matches!(
        function,
        [na, hodo]
            if na.is_da_aux()
                && na.surface.as_ref() == "な"
                && na.form == CForm::ADNOMINAL_GENERAL
                && hodo.is_lemma(pos::ADVERBIAL_PARTICLE, "ほど")
    )
}

fn repeats_content(previous: &[Token], current: &[Token]) -> bool {
    !current.is_empty()
        && previous.len() == current.len()
        && previous
            .iter()
            .zip(current)
            .all(|(before, now)| before.pos == now.pos && before.lemma_untagged() == now.lemma_untagged())
}

fn same_conditional_degree(call: &ShapedCall<'_>) -> bool {
    let Some(previous) = call.quote_next.host else { return false };
    let current = call.bunsetsu;
    previous.kind == BunsetsuKind::Nominal
        && current.kind == BunsetsuKind::Nominal
        && call.origins.adjoins(&previous.span, &current.span)
        && call.origins.run_is_boundary_free(previous.span.start..current.span.end)
        && repeats_content(previous.content(call.tokens), current.content(call.tokens))
        && is_conditional_function(previous.function(call.tokens))
        && is_adnominal_hodo_function(current.function(call.tokens))
}

fn shaped_inflection(call: &ShapedCall<'_>) -> Option<Inflection> {
    if same_conditional_degree(call) {
        return Some(Inflection::plain(ir::EVER_MORE, "chain.shaped_proportional"));
    }
    let to_naru = call.quote_next.next_is_naru()
        && matches!(
            call.bunsetsu.function(call.tokens),
            [to] if to.is_surface(pos::CASE_PARTICLE, "と")
        );
    if bare_mimetic_modifier(call.tokens, call.bunsetsu, call.head, call.quote_next) {
        return Some(Inflection::plain(FrameEnding::ADNOMINAL, "chain.bare_shaped_adnominal"));
    }
    if to_naru {
        return Some(Inflection::plain(FrameEnding::ADVERBIAL.with_ni_form(), "chain.ni_adverbial"));
    }
    if call.is_kimaru_certain_ni() {
        return Some(Inflection::plain(ir::CERTAIN_FUTURE, "chain.kimaru_certain_nominal"));
    }
    if let [copula] = call.bunsetsu.function(call.tokens)
        && is_tari_adnominal(call.head, copula)
    {
        return Some(Inflection::plain(FrameEnding::ADNOMINAL, "chain.tari_adnominal"));
    }
    if call.is_indirect_question() {
        return Some(Inflection::plain(
            ir::EMBEDDED_QUESTION_PLAIN,
            "chain.shaped_indirect_question",
        ));
    }
    if let Some(ending) = call.quote_particle_ending() {
        return Some(Inflection::plain(ending, "chain.shaped_quote_particle"));
    }
    parse_copula_chain(call.tokens, call.bunsetsu.content.end, call.bunsetsu, call.quote_next, false, true)
}

fn shaped_row_adverbial(
    call: &ShapedCall<'_>,
    adjective: &ShapedAdjective<'_>,
    inflection: &Inflection,
) -> Option<NominalChainMatch> {
    let stem = adjective.adverbial_stem()?;
    let is_manner_adverbial = inflection.ending.typed.manner
        && inflection.polarity == Polarity::Affirmative
        && inflection.tense == Tense::NonPast
        && !call.next_content_is_naru()
        && !(adjective.kind == Some(PredKind::Action) && call.is_object_complement_of_suru());
    if !is_manner_adverbial {
        return None;
    }
    let stem = stem.with_source(call.head.lemma.clone(), crate::conjugate::LexVia::Dictionary);
    Some(NominalChainMatch::predicate(stem, inflection.clone(), "chain.shaped_row_adverbial"))
}

fn shaped_hi_adverbial(stem: &Stem, inflection: &Inflection) -> Option<NominalChainMatch> {
    if !is_affirmative_ni_form(inflection) {
        return None;
    }
    let adverb = hi_adverb(&stem.text)?;
    Some(NominalChainMatch::fixed(adverb, "chain.shaped_hi_adverbial"))
}

fn shaped_nominal(
    call: &ShapedCall<'_>,
    entry: &crate::dictionary::EntryRef<'_>,
) -> Option<NominalChainMatch> {
    let words = vec![NominalWord {
        korean: entry.korean.to_owned(),
        spaced: entry.spaced,
        rule_id: "lex.word",
        ..Default::default()
    }
    .with_row(entry, None)];
    let (mut particles, mut tail) = call.function_part()?;
    if let NominalTail::Copula(inflection) = &tail
        && is_affirmative_ni_form(inflection)
        && particles.is_empty()
        && entry.shape.has(GlossShape::ADVERB_I)
    {
        tail = NominalTail::None;
    }
    if call.is_ni_naru_complement(&tail, &particles) {
        return Some(call.naru_complement_match(words));
    }
    if tail == NominalTail::None {
        call.apply_bare_case_frame(&mut particles);
    }
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words,
        particles,
        tail,
        rule_id: "chain.shaped_nominal",
    })
}

pub fn interpret_tari_compound(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    head: &Token,
    noun: &str,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let stem = Stem::from_dictionary_form(&format!("{noun}하다"), PredKind::Descriptive)?
        .with_source(head.lemma.clone(), crate::conjugate::LexVia::Dictionary);
    let mut inflection = parse_copula_chain(tokens, bunsetsu.content.end, bunsetsu, quote_next, false, true)?;
    if ir::has_relation(inflection.ending, Rel::CondDeclarative)
        && inflection.tense != crate::transfer::inflection::Tense::Past
    {
        let condition = ir::retarget_relation(inflection.ending, ir::relation(Rel::Condition));
        inflection.replace_ending(condition);
    }
    Some(NominalChainMatch::predicate(stem, inflection, "chain.tari_compound_predicate"))
}

pub fn interpret_bare_shaped_final(
    tokens: &[Token],
    predicate_at: usize,
    head: &Token,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    if contains_punctuation(&head.surface) {
        return None;
    }
    let adjective = shaped_adjective(dictionary, head)
        .filter(|adjective| adjective.gloss == AdjectiveGloss::Predicate)?;
    let stem = liked_state_stem(tokens, predicate_at, &adjective)
        .or_else(|| adjective.stem())?
        .with_source(head.lemma.clone(), crate::conjugate::LexVia::Dictionary);
    if adjective.shape.has(GlossShape::NOUN_COPULA) {
        return None;
    }
    if quote_next.follow.orphan_no_follows {
        return Some(NominalChainMatch::predicate(
            stem,
            Inflection::plain(FrameEnding::ADNOMINAL, "chain.bare_shaped_orphan_no"),
            "chain.bare_shaped_orphan_no",
        ));
    }
    let mood = if quote_next.is_question_punct() { FrameEnding::QUESTION } else { FrameEnding::ASSERTIVE };
    Some(NominalChainMatch::predicate(
        stem,
        Inflection::plain(mood, "chain.bare_shaped_final"),
        "chain.bare_shaped_final",
    ))
}

pub fn is_lone_ne_final(function_tokens: &[Token]) -> bool {
    let [only] = function_tokens else { return false };
    only.is_lemma(pos::FINAL_PARTICLE, "ね") && !only.has_wave_dash()
}

pub fn interpret_adverbial_particles(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<(Vec<ParticleKind>, NominalTail)> {
    let function_tokens = &tokens[bunsetsu.content.end..bunsetsu.function.end];
    if let [only] = function_tokens
        && only.is_surface(pos::CASE_PARTICLE, "と")
    {
        return Some((Vec::new(), NominalTail::None));
    }
    if is_lone_ne_final(function_tokens) {
        return Some((Vec::new(), NominalTail::None));
    }

    let head = tokens[bunsetsu.content.start..bunsetsu.content.end]
        .last()
        ?;
    interpret_function_part(origins, tokens, bunsetsu, head, quote_next)
}

const ADVERBIAL_CASE_WITH_CODA: &str = "으로";
const ADVERBIAL_CASE_WITHOUT_CODA: &str = "로";

pub fn adverbial_noun_stem(words: &[NominalWord], content: &[Token]) -> Option<String> {
    let ([word], [token]) = (words, content) else {
        return None;
    };
    if !(token.is(pos::ADVERB) && word.adverbial_gloss) {
        return None;
    }
    [ADVERBIAL_CASE_WITH_CODA, ADVERBIAL_CASE_WITHOUT_CODA].into_iter().find_map(|case| {
        word.korean
            .strip_suffix(case)
            .filter(|stem| !stem.is_empty() && crate::hangul::josa_ro(stem) == case)
            .map(str::to_owned)
    })
}

fn thinks_quote(next_verb: &NextVerb) -> bool {
    next_verb.has_class(SemClass::QuoteVerbThink)
}

fn next_names_symmetric_relation(next: &NextContext<'_>) -> bool {
    next.ni_verb_token().is_some_and(|verb| {
        semantic_class::has_text(verb.lemma.text(), SemClass::SymmetricRelation)
    })
}

fn negated_predicate_follows(next: &NextContext<'_>) -> bool {
    next.kind() == Some(BunsetsuKind::Predicate)
        && !thinks_quote(&next.next_verb())
        && !next_names_symmetric_relation(next)
        && contrast_negation_host(next.content_first_token, next.function_tokens)
}

fn is_hada_adjective_word(word: &NominalWord, head: &Token) -> bool {
    crate::hada_verb::is_basic_hada_adjective(&word.korean, &head.surface)
}

fn is_mimetic_gloss(word: &NominalWord, head: &Token) -> bool {
    head.is(pos::ADVERB)
        && word.korean.chars().count() > 1
        && crate::dictionary::is_reduplicated(&word.korean)
        && (!word.adverb_gloss || is_hada_adjective_word(word, head))
}

fn adjective_root_of_adverb<'w>(word: &'w NominalWord, head: &Token) -> Option<&'w str> {
    let root = word.korean.strip_suffix(ADVERB_MARKER_I).filter(|_| head.is(pos::ADVERB))?;
    crate::hada_verb::is_basic_hada_adjective(root, &head.surface).then_some(root)
}

fn adjective_of_content_gloss(word: &NominalWord, head: &Token) -> Option<String> {
    adjective_of_adverb_gloss(&word.korean).or_else(|| {
        adjective_root_of_adverb(word, head)
            .or_else(|| is_mimetic_gloss(word, head).then_some(word.korean.as_str()))
            .map(|root| format!("{root}{HADA_ADJECTIVE_ENDING}"))
    })
}

fn listed_hada_adjective_of_adverb(
    word: &NominalWord,
    head: &Token,
    attributive: bool,
) -> Option<String> {
    let root = ADVERBIAL_HADA_MARKS
        .iter()
        .find_map(|mark| word.korean.strip_suffix(mark))
        .unwrap_or(&word.korean);
    crate::hada_verb::is_attributive_hada_adjective(root, &head.surface, attributive)
        .then(|| format!("{root}{HADA_ADJECTIVE_ENDING}"))
}

fn turns_or_makes(next: &NextContext<'_>) -> bool {
    next.ni_verb_token()
        .is_some_and(|verb| verb.is_lemma(pos::VERB, "成る") || verb.is_lemma(pos::VERB, "為る"))
}

fn mimetic_manner(
    words: &[NominalWord],
    content: &[Token],
    next: &NextContext<'_>,
) -> Option<String> {
    let (word, head) = (words.last()?, content.last()?);
    if adjective_of_adverb_gloss(&word.korean).is_some()
        || !is_mimetic_gloss(word, head)
        || !(turns_or_makes(next) || (!word.adverb_gloss && is_hada_adjective_word(word, head)))
    {
        return None;
    }
    Some(format!("{}{HADA_ADVERB_ENDING}", word.korean))
}

pub fn drop_adverb_case(
    words: &mut [NominalWord],
    content: &[Token],
    particles: &mut Vec<ParticleKind>,
    next: &NextContext<'_>,
) -> ChainEffect {
    let adverb_token = content.last().is_some_and(|token| token.is(pos::ADVERB));
    let adverb_gloss = words.last().is_some_and(|word| word.adverb_gloss);
    let adverbial_form =
        words.last().is_some_and(|word| adjective_of_adverb_gloss(&word.korean).is_some());
    let marks_place = matches!(
        particles.first(),
        Some(ParticleKind::Locative | ParticleKind::Dative { personal: false })
    );
    if marks_place
        && let Some(manner) = mimetic_manner(words, content, next)
        && let Some(word) = words.last_mut()
    {
        word.set_text(manner);
        particles.remove(0);
        return ChainEffect::Plain;
    }
    if adverb_token && (adverb_gloss || adverbial_form) && marks_place {
        particles.remove(0);
        return ChainEffect::Plain;
    }
    if !(adverb_token && adverb_gloss) {
        return ChainEffect::Plain;
    }
    release_adverb_comitative(particles, || negated_predicate_follows(next))
}

fn release_adverb_comitative(
    particles: &mut Vec<ParticleKind>,
    contrast_to_negation: impl Fn() -> bool,
) -> ChainEffect {
    match particles.as_slice() {
        [ParticleKind::TopicWith] if contrast_to_negation() => {
            particles.clear();
            ChainEffect::ContrastToNegation
        }
        [ParticleKind::TopicWith, ..] => {
            particles[0] = ParticleKind::Topic;
            ChainEffect::Plain
        }
        [ParticleKind::Comitative, ParticleKind::Additive, ..] => {
            particles.remove(0);
            ChainEffect::Plain
        }
        _ => ChainEffect::Plain,
    }
}

pub fn release_adverb_to(particles: &mut Vec<ParticleKind>) -> ChainEffect {
    if matches!(particles.as_slice(), [ParticleKind::Comitative]) {
        particles.clear();
        return ChainEffect::Plain;
    }
    release_adverb_comitative(particles, || false)
}

pub fn reads_as_quote(particles: &[ParticleKind]) -> bool {
    particles
        .iter()
        .any(|particle| matches!(particle, ParticleKind::NanteQuote | ParticleKind::QuoteAdjective))
}

const ADVERBIAL_ADJECTIVE_ENDING: &str = "게";
const PREDICATE_GLOSS_ENDING: &str = "다";

fn adverbialized_adjective_gloss(korean: &str) -> Option<String> {
    let root = korean.strip_suffix(ADVERBIAL_ADJECTIVE_ENDING).filter(|root| !root.is_empty())?;
    let predicate = format!("{root}{PREDICATE_GLOSS_ENDING}");
    (crate::korean_verb::predicate_kind(&predicate) == Some(PredKind::Descriptive))
        .then_some(predicate)
}

const ADVERB_PREDICATE_ENDINGS: &[(char, &str)] = &[('게', "다"), ('이', "다"), ('히', "하다")];
const HADA_ADJECTIVE_ENDING: &str = "하다";
const HADA_ADVERB_ENDING: &str = "하게";
const ADVERB_MARKER_I: char = '이';
const ADVERBIAL_HADA_MARKS: [&str; 3] = [HADA_ADVERB_ENDING, "히", "이"];
const ADDITIVE_KEEPING_ADVERB_ENDS: [char; 3] = ['히', '게', '에'];
const TEKI_SUFFIX: char = '的';

fn adjective_of_adverb_gloss(korean: &str) -> Option<String> {
    ADVERB_PREDICATE_ENDINGS.iter().find_map(|&(adverbial, ending)| {
        let root = korean.strip_suffix(adverbial).filter(|root| !root.is_empty())?;
        let predicate = format!("{root}{ending}");
        (crate::korean_verb::predicate_kind(&predicate) == Some(PredKind::Descriptive))
            .then_some(predicate)
    })
}

fn listed_adnominal_form<'d>(
    dictionary: &'d Dictionary,
    head: &Token,
    function: &[Token],
) -> Option<&'d str> {
    let [link] = function else { return None };
    let endings: &[&str] = match link.surface.as_ref() {
        "の" => &["の"],
        "な" => &["な", "の"],
        _ => return None,
    };
    endings
        .iter()
        .find_map(|ending| crate::transfer::lexicon::listed_adverb_form(dictionary, head, ending))
}

fn listed_adverb_before_additive<'d>(
    dictionary: &'d Dictionary,
    content: &[Token],
    function: &[Token],
) -> Option<&'d str> {
    let ([head], [ni, mo]) = (content, function) else { return None };
    if !(ni.is(pos::AUX_VERB) && ni.surface.as_ref() == "に" && mo.is_mo_particle()) {
        return None;
    }
    crate::transfer::lexicon::listed_adverb_form(dictionary, head, "に")
}

fn is_time_noun_glossed_as_adverb_phrase(content: &[Token], korean: &str) -> bool {
    content.first().is_some_and(|first| first.is(pos::ADVERBIAL_CAPABLE))
        && korean.rsplit_once(' ').is_some_and(|(_, last)| {
            crate::korean_verb::analysis(last).is_some_and(|gloss| gloss.adverb)
        })
}

fn fit_particles_to_adverb_gloss(
    chain: &mut NominalChainMatch,
    content: &[Token],
    function: &[Token],
    dictionary: &Dictionary,
) {
    let Some(word) = chain.words.last_mut() else { return };
    if let Some(adverb) = listed_adverb_before_additive(dictionary, content, function) {
        let keeps_additive = adverb.ends_with(ADDITIVE_KEEPING_ADVERB_ENDS)
            || content.last().is_some_and(|head| head.surface.ends_with(TEKI_SUFFIX));
        word.set_text(adverb);
        chain.tail = NominalTail::None;
        chain.particles = if keeps_additive {
            vec![ParticleKind::Additive]
        } else {
            Vec::new()
        };
        return;
    }
    let dative_without_tail = chain.tail == NominalTail::None
        && matches!(chain.particles.first(), Some(ParticleKind::Dative { personal: false }));
    if dative_without_tail && is_time_noun_glossed_as_adverb_phrase(content, &word.korean) {
        chain.particles.remove(0);
        return;
    }
    if dative_without_tail
        && word.adverb_gloss
        && let Some(head) = content
            .iter()
            .rfind(|token| token.surface.as_ref() != "に")
            .filter(|head| head.is(pos::NOUN_COMMON_GENERAL))
        && let Some(adverb) =
            crate::transfer::lexicon::ni_adverb_spelling(dictionary, head, &word.korean)
    {
        word.set_text(adverb);
        chain.particles.remove(0);
    }
}

fn drop_adverbial_case_before_copula(chain: &mut NominalChainMatch, content: &[Token]) {
    if !matches!(chain.tail, NominalTail::Copula(_)) || !chain.particles.is_empty() {
        return;
    }
    if let Some(noun) = adverbial_noun_stem(&chain.words, content) {
        chain.words[0].set_text(noun);
    }
}

pub fn predicate_over_adverb_gloss(
    chain: &mut NominalChainMatch,
    content: &[Token],
    function: &[Token],
    dictionary: &Dictionary,
) {
    fit_particles_to_adverb_gloss(chain, content, function, dictionary);
    drop_adverbial_case_before_copula(chain, content);
    let ([word], Some(head)) = (chain.words.as_slice(), content.last()) else {
        return;
    };
    let adverbial =
        |token: &Token| token.is(pos::ADVERB) || token.is(pos::ADJECTIVAL_NOUN);
    let merged_without_ni = word.dictionary_phrase_merge().is_some() && head.surface.as_ref() != "に";
    if !(word.adverb_gloss || merged_without_ni || content.iter().all(adverbial)) {
        return;
    }
    let inflection = match &chain.tail {
        NominalTail::Copula(inflection)
            if chain.particles.is_empty()
                && !crate::transfer::ir::has_relation(inflection.ending, Rel::Replace) =>
        {
            inflection.clone()
        }
        NominalTail::None
            if head.is(pos::ADVERB) && chain.particles == [ParticleKind::Genitive] =>
        {
            Inflection::plain(FrameEnding::ADNOMINAL, "chain.nominal_predicate_genitive")
        }
        _ => return,
    };
    let gloss_unchosen = head.chosen_sense().is_none() && word.is_untouched(&[head.lemma.as_ref()]);
    let listed = (head.is(pos::ADVERB) && gloss_unchosen)
        .then(|| listed_adnominal_form(dictionary, head, function))
        .flatten();
    let adjective = match listed {
        Some(form) => adjective_of_adverb_gloss(form),
        None => adjective_of_content_gloss(word, head).or_else(|| {
            let attributive = chain.tail == NominalTail::None;
            head.is(pos::ADVERB)
                .then(|| listed_hada_adjective_of_adverb(word, head, attributive))
                .flatten()
        }),
    };
    let Some(stem) = adjective.and_then(|adjective| {
        Stem::from_dictionary_form_with(&adjective, PredKind::Descriptive, crate::conjugate::ConjOverride::Auto)
    }) else {
        if let (Some(form), [word]) = (listed, chain.words.as_mut_slice()) {
            word.set_text(form);
            chain.tail = NominalTail::None;
            chain.particles.clear();
        }
        return;
    };
    let lemma = joined_field(content, |token| token.lemma.as_str());
    let via = match word.dictionary_phrase_merge() {
        Some((entry, tokens)) => crate::conjugate::LexVia::CompoundPhrase { entry, tokens },
        None => crate::conjugate::LexVia::Dictionary,
    };
    let stem = stem.with_source(lemma, via);
    chain.tail = NominalTail::Predicate(stem, inflection);
    chain.words.clear();
    chain.particles.clear();
}

fn predicate_slot_inflection(chain: &NominalChainMatch, head: &Token) -> Option<Inflection> {
    match &chain.tail {
        NominalTail::Copula(inflection)
            if chain.particles.is_empty()
                && !crate::transfer::ir::has_relation(inflection.ending, Rel::Replace) =>
        {
            Some(inflection.clone())
        }
        NominalTail::None
            if matches!(chain.particles.as_slice(), [ParticleKind::Genitive])
                && head.is(pos::ADJECTIVAL_NOUN) =>
        {
            Some(Inflection::plain(FrameEnding::ADNOMINAL, "chain.nominal_predicate_genitive"))
        }
        _ => None,
    }
}

fn noun_written_predicate<'d>(
    dictionary: &'d Dictionary,
    content: &[Token],
    head: &Token,
    korean: &str,
) -> Option<ShapedAdjective<'d>> {
    let row = || {
        dictionary
            .lookup_typed(&joined_surface(content), SHAPED_POS)
            .filter(|entry| entry.shape.has(GlossShape::PREDICATE))
    };
    if gloss_predicate::recovered(korean).is_some() {
        return row()
            .and_then(|entry| ShapedAdjective::of_entry(head, entry))
            .or_else(|| ShapedAdjective::of_nominal_gloss(head, korean));
    }
    if content.len() == 1 {
        return None;
    }
    row()
        .filter(|entry| gloss_shape::hada_root(entry.korean) == Some(korean))
        .and_then(|entry| ShapedAdjective::of_entry(head, entry))
}

fn states_no_verb_deed(adjective: &ShapedAdjective<'_>, inflection: &Inflection) -> bool {
    adjective.gloss == AdjectiveGloss::NominalPredicate
        && adjective.kind == Some(PredKind::Action)
        && inflection.ending != FrameEnding::ADNOMINAL
        && !inflection.ending.typed.ni_form
}

pub fn predicate_over_nominal_copula(
    chain: &mut NominalChainMatch,
    content: &[Token],
    dictionary: &Dictionary,
) {
    let Some(head) = content.last() else { return };
    let Some(inflection) = predicate_slot_inflection(chain, head) else { return };
    let Some(korean) = join_nominal_words(&chain.words) else { return };
    let Some(stem) = noun_written_predicate(dictionary, content, head, &korean)
        .filter(|adjective| !states_no_verb_deed(adjective, &inflection))
        .and_then(|adjective| adjective.stem())
    else {
        return;
    };
    let lemma = joined_field(content, |token| token.lemma.as_str());
    let stem = stem.with_source(lemma, crate::conjugate::LexVia::Dictionary);
    chain.tail = NominalTail::Predicate(stem, inflection);
    chain.words.clear();
    chain.particles.clear();
}

pub enum AdverbQuoteGloss {
    Noun,
    Adjective,
    Adverb,
}

pub fn quote_adverb_gloss(words: &mut [NominalWord], content: &[Token]) -> AdverbQuoteGloss {
    if let Some(noun) = adverbial_noun_stem(words, content) {
        words[0].set_text(noun);
        AdverbQuoteGloss::Noun
    } else if let [word] = words
        && let Some(adjective) = adverbialized_adjective_gloss(&word.korean)
    {
        word.set_text(adjective);
        AdverbQuoteGloss::Adjective
    } else {
        AdverbQuoteGloss::Adverb
    }
}

pub fn function_opens_with_de(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu.content.end < bunsetsu.function.end
        && tokens[bunsetsu.content.end].is_surface(pos::CASE_PARTICLE, "で")
}

pub fn adverb_copula_de_tail(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalTail> {
    if !function_opens_with_de(tokens, bunsetsu) {
        return None;
    }
    let de_at = bunsetsu.content.end;
    let mut copula_tokens = tokens.to_vec();
    let de = &mut copula_tokens[de_at];
    de.pos = pos!("助動詞");
    de.lemma = "だ".into();
    de.conjugation_type = ctype!("助動詞-ダ");
    de.form = CForm::CONTINUATIVE_GENERAL;
    parse_copula_chain(&copula_tokens, de_at, bunsetsu, quote_next, false, false)
        .map(NominalTail::Copula)
}

pub fn nanka_particle_text(head: &Token, particle: &Token) -> Option<&'static str> {
    let person = head.is(pos::NOUN_PROPER_PERSON)
        || (head.is(pos::SUFFIX)
            && !head.is_shop_host_honorific()
            && semantic_class::has_sym(head.lemma.sym(), SemClass::HonorificWithShiSuffix))
        || (head.is(pos::NOUN)
            && semantic_class::has_base(&head.lemma, SemClass::HonorificPersonNounBase));
    let kind = if particle.is(pos::CASE_PARTICLE) || particle.is(pos::BINDING_PARTICLE) {
        particle.surface.as_ref()
    } else {
        return None;
    };
    Some(match (person, kind) {
        (false, "に") if is_disparaged_pronoun(head) => " 같은 것한테",
        (false, "に") if is_dative_personal(head) => " 같은 사람한테",
        (true, "より") => " 같은 사람보다",
        (true, "の") => " 같은 사람의",
        (true, "を") => " 같은 사람을",
        (true, "が") => " 같은 사람이",
        (true, "は") => " 같은 사람은",
        (true, "と") => " 같은 사람이랑",
        (true, "も") => " 같은 사람도",
        (true, "に") => " 같은 사람한테",
        (false, "より") => " 같은 것보다",
        (false, "の") => " 같은 거",
        (false, "を") => " 같은 걸",
        (false, "が") => " 같은 게",
        (false, "は") => " 같은 건",
        (false, "で") => " 같은 데서",
        (false, "と") => " 같은 거랑",
        (false, "も") => " 같은 것도",
        (false, "に") => " 같은 데에",
        _ => return None,
    })
}

fn is_fullness_shaped(head: &Token) -> bool {
    semantic_class::has_sym(head.lemma.sym(), SemClass::FullCapacityWord)
}
