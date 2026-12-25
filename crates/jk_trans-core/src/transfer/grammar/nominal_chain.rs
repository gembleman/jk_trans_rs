use std::cell::Cell;

use crate::transfer::layers::StemLayers;
use crate::transfer::rewrite_table::guards::restore_verb::compound_object_noun;
use crate::token::{CType, pos, CopulaForm, is_sugi_shape_noun, joined_surface};
use crate::ja_form::{CForm, JaForm};
use crate::conjugate::{ConjOverride, LexVia, NegKind, PredKind, PredOp, Stem};
use crate::layer::{Join, Layer, LayerOp};
use crate::dictionary::{Dictionary, EntryRef};
use crate::gloss_shape::{self, GlossShape};
use jk_trans_text::hangul::{Syllable, jong};
use jk_trans_text::kanji_char::is_unified_kanji;
use crate::transfer::bunsetsu::{
    Bunsetsu, BunsetsuKind, CompoundParticle, CompoundRealization, CompoundSuffix, CompoundSuffixLead, SegRule,
    compound_particle_realization, compound_stem_start,
    demonstrative_iu_korean, is_quote_verb, routes_adverb_quote, span_tokens,
};
use crate::transfer::construction::{
    ConstructionMatch, ConstructionOp, DerivedKind, KamoHead, KamoPrefix, KamoReading, KamoShape, KamoShireru,
    ResemblanceKind, kamo_nominal_shape, kamo_shape, kamo_tail_ending, no_kamo_tail_ending,
};
use crate::transfer::lexicon::{
    contains_punctuation, is_arabic_digit_token, is_ascii_graphic_run, is_kana_transliteration_pos,
    is_kanji_char, is_kanji_numeral_token, starts_with_kanji_numeral, is_latin_letter_token, is_number_separator_symbol, is_renyou_host_of_noun, lookup_compound_entry,
    has_person_name_row, is_suru_capable_noun, lookup_gap_word, peek_content_word,
    realize_content_word,
    prefixed_shaped_entry, renyou_noun_entry, renyou_suffix, RenyouSuffix,
    joined_field, joined_hada_adjective, PrefixedHeadReading, PREFIXED_SHAPED_POS,
};
use crate::transfer::carry_log::{CarrySite, CarryStage};
use crate::transfer::normalize::NormalizedSpan;
use crate::transfer::grammar::predicate_chain::{
    CondSite, CondTailContext, QuoteTail, cond_tail_kind, explanation_tail_ending, haeche_zo_copula, haeche_zo_explanation, ExplanationSite, polite_yo_explanation, keep_plain_before_zo, honorific_si_base_stem, not_that_tail_ending, interpret_suffix_adjective_chain, is_quote_tone,
    is_tte_or_tsuu,
    embedded_clause_particle_tail, governed_foci, is_tsuu_rentai,
    quote_no_tail_kind, quote_particle_tail_kind, quote_tail_from,
    quote_tail_from_connective_to, finals_or_empty, trailing_final_particles_only, tsuu_n_idiom_kind, bakari_text,
    is_progressive_result_state_content, lexical_ppoi_stem, nante_tail_kind, suffix_noun_korean,
};
use crate::transfer::grammar::{
    MoodSite, WonderIdiom, adverbial_ka_run_len, final_particle_mood, finalize_connective,
    mood_token_before, predicate_chain, wonder_idiom,
};
use crate::transfer::inflection::{
    Inflection, Polarity, Tense,
    RULE_DE_WA_ARU, RULE_DE_WA_ARU_SHAPED, negate_stem, negate_stem_layered, realize_adnominal,
};
use crate::semantic_class::{self, SemClass};
use crate::transfer::ir::{self, CopulaBody, FrameEnding, Particle, QuoteMood, Rel};
use crate::transfer::is_punctuation;
use crate::transfer::Origins;
use crate::transfer::line::LineRegister;
use crate::transfer::spoken_gloss::WordSite;
use crate::Token;

pub mod affix_tight;
pub mod content;
pub mod copula;
pub mod derived;
pub mod final_na;
pub mod fixed;
pub mod general;
mod guard;
pub mod head;
pub mod idiom;
mod memo_site;
pub mod merged_segments;
pub mod na_adnominal;
pub mod nominal_predicate;
pub mod particle;
pub mod reading;
pub mod resemblance;
pub mod resemblance_head;
pub mod rewrite;
pub mod role;
pub mod sino_suffix;
pub mod stages;
pub mod time_topic;
pub mod types;

use self::content::word_stages::{TekiGate, is_teki_token, teki_is_unlicensed};
use self::copula::*;
use self::fixed::*;
pub use self::{
    content::*, derived::*, head::*, idiom::*, nominal_predicate::*, particle::*, reading::*,
    resemblance::*, rewrite::*, role::*, time_topic::*, types::*,
};
pub use self::fixed::pronoun_de::place::PLACE_PRONOUNS;
use self::final_na::settle_final_na;
use self::general::nominal_general;
use self::merged_segments::nominal_merged_segments;
use self::resemblance_head::nominal_resemblance;
use self::sino_suffix::*;
use self::stages::first_hit;
pub use self::sino_suffix::is_merged_sahen_suffix;

use crate::case_frame::{
    self, BaseCond, BaseKey, BaseRole, CaseParticle, DeAtom, DeCond, DeVerb, FromAtom,
    FromCond, HeadAt, HeadAtom, HeadCond,
};
pub use crate::case_frame::{CaseRole, NextVerb};

type RewrittenBunsetsu = (Vec<Token>, Bunsetsu);

fn memo(slot: &Cell<Option<bool>>, judge: impl FnOnce() -> bool) -> bool {
    if let Some(found) = slot.get() {
        return found;
    }
    let found = judge();
    slot.set(Some(found));
    found
}

fn dashi_as_da_shi_rewrite(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) -> Option<RewrittenBunsetsu> {
    if let [head, dashi] = bunsetsu.content(tokens)
        && dashi.is_lemma(pos::NOUN, "出し")
        && dashi.surface.as_ref() == "だし"
        && renyou_noun_entry(dictionary, head).is_some()
        && quote_next.is_final_or_symbol()
        && !dictionary.has_compound_key(&format!("{}{}", head.surface, dashi.surface))
    {
        let split = bunsetsu.content.end - 1;
        let mut virtual_tokens = tokens.to_vec();
        virtual_tokens[split] = Token {
            surface: "だ".into(),
            lemma: "だ".into(),
            pos: pos!("助動詞"),
            conjugation_type: ctype!("助動詞-ダ"),
            form: CForm::TERMINAL_GENERAL,
            kana: "ダ".into(),
            orth_base: "だ".into(),
            ..Token::default()
        };
        virtual_tokens.insert(split + 1, Token::new("し", "助詞-接続助詞", "し"));
        let mut virtual_bunsetsu = bunsetsu.clone();
        virtual_bunsetsu.recontent(
            NormalizedSpan::new(bunsetsu.content.start, split),
            CarrySite::NominalChainCut,
        );
        virtual_bunsetsu.function = NormalizedSpan::new(split, bunsetsu.span.end + 1);
        virtual_bunsetsu.span.end += 1;
        virtual_bunsetsu.drop_merged_pieces();
        return Some((virtual_tokens, virtual_bunsetsu));
    }
    None
}

fn is_hoka_ni_nante(tokens: &[Token], bunsetsu: &Bunsetsu, quote_next: QuoteNextContext<'_>) -> bool {
    quote_next.quote.nante_quote()
        && bunsetsu.content.end == bunsetsu.content.start + 1
        && tokens[bunsetsu.content.start].surface.as_ref() == "他"
        && matches!(
            &tokens[bunsetsu.function.start..bunsetsu.function.end],
            [ni, nante]
                if ni.is_surface(pos::CASE_PARTICLE, "に") && nante.is_surface(pos::ADVERBIAL_PARTICLE, "なんて")
        )
}

fn de_suru_rewrite(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<RewrittenBunsetsu> {
    if bunsetsu.function.start == bunsetsu.function.end
        && bunsetsu.content.end > 0
        && tokens[bunsetsu.content.end - 1].mark.retag == Some(crate::token::RetagMark::DeSuru)
    {
        let end = bunsetsu.content.end;
        let mut virtual_tokens: Vec<Token> = Vec::with_capacity(tokens.len() + 1);
        virtual_tokens.extend_from_slice(&tokens[..end]);
        virtual_tokens[end - 1].kana = "".into();
        virtual_tokens.push(Token::new("で", "助詞-格助詞", "で"));
        virtual_tokens.extend_from_slice(&tokens[end..]);
        let mut virtual_bunsetsu = bunsetsu.clone();
        virtual_bunsetsu.function = NormalizedSpan::new(end, end + 1);
        virtual_bunsetsu.span = NormalizedSpan::new(bunsetsu.span.start, end + 1);
        virtual_bunsetsu.drop_merged_pieces();
        return Some((virtual_tokens, virtual_bunsetsu));
    }
    None
}

fn adverb_quote_as_shaped_rewrite(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<RewrittenBunsetsu> {
    let adverb_at = bunsetsu.content.start;
    if !routes_adverb_quote(tokens, &bunsetsu.content)
        || shaped_adjective_stem(dictionary, &tokens[adverb_at]).is_none()
    {
        return None;
    }
    let mut virtual_tokens = tokens.to_vec();
    virtual_tokens[adverb_at].pos = pos!("形状詞-一般");
    Some((virtual_tokens, bunsetsu.clone()))
}

fn is_lone_de_particle(function: &[Token]) -> bool {
    matches!(function, [de] if de.is_surface(pos::CASE_PARTICLE, "で"))
}

fn opens_prefixed_shaped(function: &[Token]) -> bool {
    is_lone_de_particle(function)
        || function.first().is_some_and(|follower| {
            follower.is_surface(pos::CASE_PARTICLE, "に") || follower.is_da_or_desu_aux()
        })
}

fn is_shaped_copula(follower: &Token) -> bool {
    follower.is_plain_adnominal_da()
        || (follower.is_da_aux() && follower.form == CForm::CONTINUATIVE_NI)
}

fn head_reading_before(follower: &Token) -> PrefixedHeadReading {
    if is_shaped_copula(follower) {
        PrefixedHeadReading::ShapedByCopula
    } else {
        PrefixedHeadReading::ByTags
    }
}

fn reads_joined_shaped(
    dictionary: &Dictionary,
    content: &[Token],
    follower: &Token,
    reads_hada: bool,
) -> bool {
    prefixed_shaped_entry(dictionary, content, head_reading_before(follower)).is_some()
        || (reads_hada && reads_joined_hada(dictionary, content))
}

fn reads_joined_hada(dictionary: &Dictionary, content: &[Token]) -> bool {
    joined_hada_adjective(dictionary, content)
        && prefixed_shaped_head(content)
            .is_some_and(|head| shaped_adjective(dictionary, &head).is_some())
}

fn is_joined_shaped_word(dictionary: &Dictionary, content: &[Token]) -> bool {
    prefixed_shaped_entry(dictionary, content, PrefixedHeadReading::ShapedByCopula).is_some()
        || reads_joined_hada(dictionary, content)
}

pub fn joined_shaped_tail_start(dictionary: &Dictionary, content: &[Token]) -> Option<usize> {
    let lead_nouns = content.iter().take_while(|token| token.is(pos::NOUN)).count();
    (0..=lead_nouns.min(content.len().saturating_sub(2)))
        .find(|&start| is_joined_shaped_word(dictionary, &content[start..]))
}

pub fn prefixed_shaped_head(content: &[Token]) -> Option<Token> {
    let surface = joined_surface(content).into_owned();
    let mut head = content.last()?.clone();
    head.lemma = surface.as_str().into();
    head.orth_base = surface.as_str().into();
    head.kana = joined_field(content, |token| token.kana.as_ref()).into();
    head.lemma_kana = joined_field(content, |token| token.lemma_kana.as_ref()).into();
    head.surface = surface.into();
    head.pos = pos!(PREFIXED_SHAPED_POS);
    Some(head)
}

fn as_copula(particle: &mut Token) {
    particle.form = if particle.surface.as_ref() == "で" {
        CForm::CONTINUATIVE_GENERAL
    } else {
        CForm::CONTINUATIVE_NI
    };
    particle.pos = pos!("助動詞");
    particle.lemma = "だ".into();
    particle.conjugation_type = ctype!("助動詞-ダ");
}

fn prefixed_shaped_rewrite(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
) -> Option<RewrittenBunsetsu> {
    let content = bunsetsu.content(tokens);
    let function_start = bunsetsu.content.end;
    if bunsetsu.function.end <= function_start {
        return None;
    }
    let follower = &tokens[function_start];
    if !opens_prefixed_shaped(bunsetsu.function(tokens)) {
        return None;
    }
    let owned_by_modifier = !is_shaped_copula(follower) && is_adnominally_headed(tokens, bunsetsu);
    if owned_by_modifier && is_lone_de_particle(bunsetsu.function(tokens)) {
        return None;
    }
    let states_quality = follower.is_da_or_desu_aux()
        || crate::transfer::bunsetsu::has_ni_naru_at(tokens, function_start);
    let reads_hada = states_quality && !owned_by_modifier;
    if !reads_joined_shaped(dictionary, content, follower, reads_hada) {
        return None;
    }
    let head_at = function_start - 1;
    let mut virtual_tokens = tokens.to_vec();
    virtual_tokens[head_at] = prefixed_shaped_head(content)?;
    if virtual_tokens[function_start].is(pos::CASE_PARTICLE) {
        as_copula(&mut virtual_tokens[function_start]);
    }
    let mut virtual_bunsetsu = bunsetsu.clone();
    virtual_bunsetsu.span.start = head_at;
    virtual_bunsetsu.recontent(
        NormalizedSpan::new(head_at, bunsetsu.content.end),
        CarrySite::NominalChainHead,
    );
    virtual_bunsetsu.drop_merged_pieces();
    Some((virtual_tokens, virtual_bunsetsu))
}

fn swallows_quote_verb(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu.function(tokens).iter().any(is_quote_verb)
}

fn realizes_quote(chain: &NominalChainMatch, tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    reads_as_quote(&chain.particles) || swallows_quote_verb(tokens, bunsetsu)
}

fn settle_adverb_quote(chain: &mut NominalChainMatch, tokens: &[Token], bunsetsu: &Bunsetsu) {
    if !routes_adverb_quote(tokens, &bunsetsu.content) {
        return;
    }
    if !realizes_quote(chain, tokens, bunsetsu) {
        chain.effect = release_adverb_to(&mut chain.particles);
        return;
    }
    let reading = quote_adverb_gloss(&mut chain.words, bunsetsu.content(tokens));
    if matches!(reading, AdverbQuoteGloss::Adjective)
        && let Some(quote) =
            chain.particles.iter_mut().find(|particle| **particle == ParticleKind::NanteQuote)
    {
        *quote = ParticleKind::QuoteAdjective;
    }
}

fn settle_matched_chain(
    chain: &mut NominalChainMatch,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) {
    settle_adverb_quote(chain, tokens, bunsetsu);
    let (content, function) = (bunsetsu.content(tokens), bunsetsu.function(tokens));
    predicate_over_adverb_gloss(chain, content, function, dictionary);
    settle_final_na(chain, tokens, bunsetsu, dictionary, quote_next);
    if !tokens.get(bunsetsu.span.end).is_some_and(|next| next.is_lemma(pos::VERB, "有る")) {
        predicate_over_nominal_copula(chain, bunsetsu.content(tokens), dictionary);
    }
    mark_tokoro_copula_join(chain, tokens, bunsetsu, quote_next);
    if matches!(bunsetsu.content(tokens), [futari] if is_futari_token(futari))
        && matches!(bunsetsu.function(tokens), [no] if no.is_surface(pos::CASE_PARTICLE, "の"))
        && quote_next.head_is_nominal
        && let [word] = chain.words.as_mut_slice()
        && word.is_untouched(&["二人"])
    {
        word.set_text("두 사람");
    }
    if let [content] = bunsetsu.content(tokens)
        && let [word] = chain.words.as_mut_slice()
        && matches!(word.kind, WordKind::SinoFallback | WordKind::Unknown)
        && let Some(korean) = wago_name_reading(content)
        && name_signal_after_bunsetsu(tokens, bunsetsu)
    {
        *word = NominalWord::plain(korean, "lex.wago_name");
    }
}

fn chain_on_rewrite(
    origins: Origins,
    rewritten: &RewrittenBunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
    register: LineRegister,
) -> Option<NominalChainMatch> {
    let (virtual_tokens, virtual_bunsetsu) = rewritten;
    interpret_nominal_chain_core(
        origins,
        virtual_tokens,
        virtual_bunsetsu,
        dictionary,
        quote_next,
        register,
    )
}

pub fn check_copula_particle_tables() -> Result<(), String> {
    copula::check_particle_tables()
}

const HADA_ADNOMINAL: char = '한';
const HADA_PREDICATE_SUFFIX: &str = "하다";

pub(super) fn adnominal_gloss_stem(korean: &str) -> Option<Stem> {
    let root = korean.strip_suffix(HADA_ADNOMINAL)?;
    let predicate = crate::hangul::concat(root, HADA_PREDICATE_SUFFIX);
    Stem::from_dictionary_form_with(&predicate, PredKind::Descriptive, ConjOverride::Auto)
}

const THING_GLOSS_TAIL: &str = " 것";
const NAMED_THING_ENDINGS: [char; 3] = ['事', '物', '所'];
const PRESENT_ADNOMINAL: char = '는';

pub fn attributive_thing_gloss(word: &NominalWord) -> Option<String> {
    if word.kind != WordKind::Dictionary || names_a_thing(&word.source.as_ref()?.lemma) {
        return None;
    }
    let modifier = word.korean.strip_suffix(THING_GLOSS_TAIL)?;
    let last = modifier.chars().next_back()?;
    let adnominal = last == PRESENT_ADNOMINAL
        || Syllable::from_char(last).is_some_and(|syllable| syllable.jong == jong::N);
    adnominal.then(|| modifier.to_owned())
}

fn names_a_thing(lemma: &str) -> bool {
    let lemma = lemma.split('-').next().unwrap_or(lemma);
    let mut reversed = lemma.chars().rev();
    let Some(last) = reversed.next() else { return false };
    let compound_of_kanji = reversed.next().is_some_and(is_unified_kanji);
    NAMED_THING_ENDINGS.contains(&last) && !(last == '物' && compound_of_kanji)
}

pub fn attribute_thing_glosses(content: &[Token], chain: &mut NominalChainMatch) {
    for index in 1..chain.words.len() {
        if !chain.words[index].source.as_ref().is_some_and(|source| {
            content.windows(2).any(|pair| {
                let [before, noun] = pair else { return false };
                !before.is(pos::CASE_PARTICLE)
                    && is_attributed_noun(noun)
                    && noun.lemma.as_str() == source.lemma.as_ref()
            })
        }) {
            continue;
        }
        let word = &mut chain.words[index - 1];
        if let Some(text) = attributive_thing_gloss(word) {
            word.set_text(text);
        }
    }
}

fn is_attributed_noun(token: &Token) -> bool {
    token.is(pos::NOUN) && !token.is(pos::NOUN_NUMERAL) && !token.is_formal_noun()
}

pub fn conjugate_adnominal_gloss_before_copula(chain: &mut NominalChainMatch) {
    if !chain.particles.is_empty() || !matches!(chain.tail, NominalTail::Copula(_)) {
        return;
    }
    let [word] = chain.words.as_slice() else { return };
    if !word.adnominal_gloss {
        return;
    }
    let Some(stem) = adnominal_gloss_stem(&word.korean) else { return };
    if let NominalTail::Copula(inflection) = std::mem::replace(&mut chain.tail, NominalTail::None) {
        chain.words.clear();
        chain.tail = NominalTail::Predicate(stem, inflection);
    }
}

pub fn interpret_nominal_chain(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
    register: LineRegister,
) -> Option<NominalChainMatch> {
    let mut chain = matched_nominal_chain(origins, tokens, bunsetsu, dictionary, quote_next, register)?;
    na_adnominal::settle_na_reference(&mut chain, tokens, bunsetsu);
    join_coordinated_quality(&mut chain, tokens, bunsetsu, dictionary, quote_next);
    takes_pro_predicate(&mut chain, tokens, bunsetsu);
    conjugate_predicate_glosses_before_words(&mut chain, quote_next);
    Some(chain)
}

fn conjugate_predicate_glosses_before_words(chain: &mut NominalChainMatch, quote_next: QuoteNextContext<'_>) {
    let last_modifies = chain.particles.is_empty()
        && matches!(chain.tail, NominalTail::None)
        && !quote_next.is_final_or_comma()
        && quote_next.next_content_last_token().is_some_and(|token| token.is(pos::NOUN));
    let modifiers = if last_modifies { chain.words.len() } else { chain.words.len().saturating_sub(1) };
    for word in &mut chain.words[..modifiers] {
        let Some(kind) = word.predicate_gloss else { continue };
        if let Some(text) = adnominal_of_dictionary_form(&word.korean, kind) {
            word.set_text(text);
        }
    }
}

fn adnominal_of_dictionary_form(korean: &str, kind: PredKind) -> Option<String> {
    let stem = korean
        .ends_with(DICTIONARY_FORM_ENDING)
        .then(|| Stem::from_dictionary_form(korean, kind))
        .flatten()?;
    let existence = stem.text.ends_with(EXISTENCE_STEMS);
    Some(if kind == PredKind::Descriptive && !existence { stem.attach_eu("ㄴ") } else { stem.attach("는") })
}

const DICTIONARY_FORM_ENDING: char = '다';
const EXISTENCE_STEMS: [char; 2] = ['있', '없'];

const PRO_PREDICATE_STEM: &str = "그렇";

fn echoes_person(head: &Token, function: &[Token], inflection: &Inflection) -> bool {
    !matches!(inflection.ending.role, ir::Role::Relation(_))
        && inflection.tense == Tense::NonPast
        && inflection.polarity == Polarity::Affirmative
        && !function.iter().any(|token| token.form.is(JaForm::Volitional))
        && (is_personal_pronoun(head)
            || head.is(pos::NOUN_PROPER_PERSON)
            || head.is(pos::SUFFIX_NOMINAL))
}

fn takes_pro_predicate(chain: &mut NominalChainMatch, tokens: &[Token], bunsetsu: &Bunsetsu) {
    let additive = matches!(
        chain.particles.last(),
        Some(
            ParticleKind::Additive
                | ParticleKind::AlsoAt
                | ParticleKind::AlsoIn
                | ParticleKind::AlsoInPerson
                | ParticleKind::AlsoFrom(_)
        )
    );
    let NominalTail::Copula(inflection) = &chain.tail else { return };
    let content = bunsetsu.content(tokens);
    let Some(head) = content.last() else { return };
    let predicative = !matches!(
        inflection.ending.role,
        ir::Role::Adnominal(_) | ir::Role::Adverbial(_) | ir::Role::Nominal(_)
    );
    let exclaimed = bunsetsu
        .function(tokens)
        .last()
        .is_some_and(|token| token.is_surface(pos::ADVERBIAL_PARTICLE, "なんて"));
    if !additive
        || !predicative
        || exclaimed
        || chain.particles.contains(&ParticleKind::Comparative)
        || content.iter().any(|token| token.is(pos::NOUN_NUMERAL))
        || is_interrogative_pronoun(head)
        || echoes_person(head, bunsetsu.function(tokens), inflection)
    {
        return;
    }
    if let NominalTail::Copula(inflection) = std::mem::replace(&mut chain.tail, NominalTail::None) {
        let stem = Stem::new(PRO_PREDICATE_STEM, PredKind::Descriptive);
        chain.tail = NominalTail::Predicate(stem, inflection);
    }
}

const TEKI_READING: char = '적';
const TEKI_CONNECTIVE: &str = "이고";
const PURPOSE_NOMINALIZER: char = '기';

fn join_coordinated_quality(
    chain: &mut NominalChainMatch,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
) {
    let content = bunsetsu.content(tokens);
    let coordinated = quote_next.head_attached
        && bunsetsu.function(tokens).is_empty()
        && tokens
            .get(bunsetsu.span.end)
            .is_some_and(|next| next.is_lemma(pos::CONJUNCTION, "且つ"));
    let ([_, .., last], [word]) = (content, chain.words.as_mut_slice()) else { return };
    if !coordinated || chain.tail != NominalTail::None || !chain.particles.is_empty() {
        return;
    }
    if is_teki_token(last) {
        if word.korean.ends_with(TEKI_READING) {
            word.set_text(format!("{}{TEKI_CONNECTIVE}", word.korean));
        }
        return;
    }
    if prefixed_shaped_entry(dictionary, content, PrefixedHeadReading::ShapedByCopula).is_none() {
        return;
    }
    let stem = prefixed_shaped_head(content)
        .and_then(|head| content::noun_path_predicate_stem(dictionary, &head));
    if let Some(stem) = stem {
        word.set_text(stem.attach("고"));
    }
}

fn matched_nominal_chain(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
    register: LineRegister,
) -> Option<NominalChainMatch> {
    if let Some(rewritten) = dashi_as_da_shi_rewrite(tokens, bunsetsu, dictionary, quote_next) {
        return chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register);
    }
    if let Some(chain) = standalone_sou_na_explanation(tokens, bunsetsu, quote_next) {
        return Some(chain);
    }
    if is_hoka_ni_nante(tokens, bunsetsu, quote_next) {
        return Some(NominalChainMatch::fixed("그 밖에 뭐라고".to_string(), "chain.nante_what"));
    }
    if let Some(rewritten) = de_suru_rewrite(tokens, bunsetsu) {
        return chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register);
    }
    if let Some(rewritten) = adverb_quote_as_shaped_rewrite(tokens, bunsetsu, dictionary)
        && let Some(chain) = chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register)
        && realizes_quote(&chain, tokens, bunsetsu)
    {
        return Some(chain);
    }
    if let Some(rewritten) = prefixed_shaped_rewrite(tokens, bunsetsu, dictionary)
        && let Some(chain) = chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register)
    {
        return Some(chain);
    }
    if let Some(chain) =
        interpret_de_irassharu(origins, tokens, bunsetsu, dictionary, quote_next, register)
    {
        return Some(chain);
    }
    let mut matched =
        interpret_nominal_chain_core(origins, tokens, bunsetsu, dictionary, quote_next, register);
    if let Some(chain) = matched.as_mut() {
        settle_matched_chain(chain, tokens, bunsetsu, dictionary, quote_next);
        return matched;
    }
    if !quote_next.quote.nante_quote()
        && let Some(rewritten) = rewrite_ni_nante(tokens, bunsetsu)
    {
        let matched = chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register);
        if matched.is_some() {
            return matched;
        }
    }
    if let Some(rewritten) = rewrite_shaped_nante(tokens, bunsetsu, quote_next) {
        let matched = chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register);
        if matched.is_some() {
            return matched;
        }
    }
    let rewritten = rewrite_de_aru(tokens, bunsetsu, bunsetsu.function.start)?;
    chain_on_rewrite(origins, &rewritten, dictionary, quote_next, register)
}

fn standalone_sou_na_explanation(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    quote_next: QuoteNextContext<'_>,
) -> Option<NominalChainMatch> {
    let [sou] = bunsetsu.content(tokens) else {
        return None;
    };
    if !sou.is_appearance_sou() {
        return None;
    }
    let [na, no, desu, ..] = bunsetsu.function(tokens) else {
        return None;
    };
    if !na.is_da_aux()
        || na.surface.as_ref() != "な"
        || !na.form.is_plain(JaForm::Adnominal)
        || !no.is(pos::NOMINALIZING_PARTICLE)
        || !no.is_explanatory_no()
        || !desu.is_copula(CopulaForm::Polite)
    {
        return None;
    }

    if bunsetsu.span.start > 0 {
        let previous = &tokens[bunsetsu.span.start - 1];
        if !previous.is(pos::SUPPLEMENTARY_SYMBOL) && !previous.is(pos::ADVERB) {
            return None;
        }
    }
    let function = bunsetsu.function(tokens);
    let (ending, polite, negate) = explanation_tail_ending(&function[2..], &quote_next, &quote_next.quote)?;
    if negate {
        return None;
    }
    Some(NominalChainMatch::predicate(
        Stem::new("그렇", PredKind::Descriptive),
        Inflection::plain(ending, "chain.sou_na_explanation").with_polite(polite),
        "chain.sou_na_explanation",
    ))
}

fn after_copula_negation(clause: &[Token]) -> Option<&[Token]> {
    let (copula, rest) = clause.split_first()?;
    if !copula.is_de_copula_or_case() && !copula.is_ja_copula_or_case() {
        return None;
    }
    let rest = match rest {
        [wa, rest @ ..] if wa.is_lemma(pos::BINDING_PARTICLE, "は") => rest,
        _ => rest,
    };
    match rest {
        [nai, rest @ ..] if nai.is(pos::ADJECTIVE) && nai.lemma_untagged() == "無い" => Some(rest),
        [aru, masu, nu, rest @ ..] if aru.is_lemma(pos::VERB, "有る") && masu.is_masu() && nu.is_lemma(pos::AUX_VERB, "ず") => {
            Some(rest)
        }
        _ => None,
    }
}

fn negated_copula_tense(clause: &[Token]) -> Option<Tense> {
    let rest = after_copula_negation(clause)?;
    let states_plainly = |t: &Token| t.is_ta_aux() || t.is_da_or_desu_aux() || t.is(pos::NOMINALIZING_PARTICLE);
    rest.iter()
        .all(states_plainly)
        .then(|| if rest.iter().any(Token::is_ta_aux) { Tense::Past } else { Tense::NonPast })
}

pub fn janai_omitted_head(head: &Token) -> bool {
    head.is(pos::NOUN) && semantic_class::has_exact_lemma(head, SemClass::JanaiOmittedNounLemma)
}

pub fn negation_follows(tokens: &[Token], from: usize) -> bool {
    let Some(rest) = tokens.get(from..) else {
        return false;
    };
    let Some(offset) = rest
        .iter()
        .position(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL))
    else {
        return false;
    };
    let next = &rest[offset];
    next.is_nai_negation()
        || (next.is(pos::VERB)
            && semantic_class::has_exact_lemma(next, SemClass::NakunaruVerbLemma))
        || (next.is(pos::VERB)
            && next.lemma.as_ref() == "有る"
            && next.surface.as_ref() == "あり"
            && rest
                .get(offset + 1)
                .is_some_and(|mase| mase.is_masu() && mase.surface.starts_with("ませ")))
}

enum NominalStageStep {
    Pass,
    Decide(Option<Box<NominalChainMatch>>),
}

impl NominalStageStep {
    fn decided(result: Option<NominalChainMatch>) -> Self {
        Self::Decide(result.map(Box::new))
    }
}

struct NominalHeadInput<'a> {
    origins: Origins<'a>,
    tokens: &'a [Token],
    bunsetsu: &'a Bunsetsu,
    dictionary: &'a Dictionary,
    quote_next: QuoteNextContext<'a>,
    content_tokens: &'a [Token],
    head: &'a Token,
    non_prefix_content_len: usize,
    function_licenses_predicate: bool,
    word_site: WordSite<'a>,
}

fn interpret_nominal_chain_core(
    origins: Origins,
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    quote_next: QuoteNextContext<'_>,
    register: LineRegister,
) -> Option<NominalChainMatch> {
    let pre = first_hit!(|member| member(origins, tokens, bunsetsu, dictionary, quote_next);
        "MergedSegments" => nominal_merged_segments,
        "Resemblance" => nominal_resemblance,
        "FixedIdioms" => nominal_fixed_idioms,
        "PronounDe" => nominal_pronoun_de,
    );
    if let Some(NominalStageStep::Decide(result)) = pre {
        return result.map(|chain| *chain);
    }

    let content_tokens = bunsetsu.content(tokens);
    let head = content_tokens.last()?;
    let derived_head;
    let head = if bunsetsu.own_op() == Some(ConstructionOp::Derived(DerivedKind::Ppanashi)) {
        derived_head = {
            let mut clone = head.clone();
            clone.pos = pos!("名詞-普通名詞-一般");
            clone
        };
        &derived_head
    } else {
        head
    };

    let non_prefix_content_len = content_tokens
        .iter()
        .filter(|token| {
            !token.is_go_prefix()
                && !(token.is(pos::ADJECTIVAL_NOUN) && token.surface.as_ref() == "チック")
        })
        .count();
    let function_licenses_predicate = tokens
        .get(bunsetsu.content.end)
        .is_some_and(|token| {
            (token.is_da_or_desu_aux())
                || (token.is_lemma(pos::AUX_VERB, "なり-断定")
                    && matches!(token.surface.as_ref(), "なる" | "なり"))
                || token.is(pos::FINAL_PARTICLE)
                || is_nagara_mo_function(bunsetsu.function(tokens))
        })
        || (head.is(pos::ADJECTIVAL_NOUN)
            && quote_next.next_is_naru()
            && matches!(
                bunsetsu.function(tokens),
                [to] if to.is_surface(pos::CASE_PARTICLE, "と")
            ))
        || (head.is(pos::ADJECTIVAL_NOUN) && is_bare_tte_function(bunsetsu.function(tokens)))
        || content::bare_mimetic_modifier(tokens, bunsetsu, head, quote_next);
    let input = NominalHeadInput {
        origins,
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        content_tokens,
        head,
        non_prefix_content_len,
        function_licenses_predicate,
        word_site: WordSite::of_bunsetsu(register, tokens, bunsetsu, origins),
    };
    nominal_head(&input).or_else(|| nominal_general(&input))
}

fn nominal_head(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    first_hit!(|member| member(input);
        "JaTopicTrail" => nominal_ja_topic_trail,
        "TekiFunction" => nominal_teki_function,
        "TekiQuotative" => nominal_teki_quotative,
        "HonorificCopula" => nominal_honorific_copula,
        "KamoNominal" => nominal_kamo_nominal,
        "Shaped" => nominal_shaped,
        "ShapedQuoteDegree" => nominal_shaped_quote_degree,
        "TariCompound" => nominal_tari_compound,
        "TariToSuru" => nominal_tari_to_suru,
        "BareShapedFinal" => nominal_bare_shaped_final,
        "Ppoi" => nominal_ppoi,
        "PpoiLexicalAdverb" => nominal_ppoi_lexical_adverb,
        "PpoiAdverb" => nominal_ppoi_adverb,
    )
    .flatten()
}

fn nominal_ja_topic_trail(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, head, .. } = *input;
    if let [ja] = bunsetsu.function(tokens)
        && (ja.is_da_aux() || ja.is_lemma(pos::AUX_VERB, "じゃ"))
        && ja.surface.as_ref() == "じゃ"
        && head.is(pos::NOUN)
        && !(janai_omitted_head(head)
            && !semantic_class::has_exact_lemma(head, SemClass::KotoMonoPairLemma)
            && !negation_follows(tokens, bunsetsu.function.end)
            && matches!(
                tokens.get(bunsetsu.function.end),
                Some(next) if next.surface.as_ref() == "…"
            ))
        && tokens
            .get(bunsetsu.function.end)
            .is_some_and(|next| matches!(next.surface.as_ref(), "." | "…" | "っ" | "ッ"))
    {
        return Some(NominalChainMatch {
            words: translate_content_words(dictionary, content_tokens),
            particles: vec![ParticleKind::Topic],
            rule_id: "chain.ja_topic_trail",
            ..Default::default()
        });
    }
    None
}

#[derive(Clone, Copy)]
enum TekiShape {
    NiHa,
    NiMo,
    Ni,
    Na,
    Attributive,
}

#[derive(Clone, Copy)]
enum TekiSubject {
    Person,
    Thing,
}

#[derive(Clone, Copy)]
enum TekiTail {
    AfterRo(&'static str),
    Spaced(&'static str),
}

#[derive(Clone, Copy)]
enum TekiRule {
    NihaPerson,
    NimoPerson,
    NiPerson,
    Viewpoint,
    Like,
}

impl TekiRule {
    fn ids(self) -> (&'static str, &'static str) {
        match self {
            Self::NihaPerson => ("lex.teki_niha_person", "chain.teki_niha_person"),
            Self::NimoPerson => ("lex.teki_nimo_person", "chain.teki_nimo_person"),
            Self::NiPerson => ("lex.teki_ni_person", "chain.teki_ni_person"),
            Self::Viewpoint => ("lex.teki_viewpoint", "chain.teki_viewpoint"),
            Self::Like => ("lex.teki_like", "chain.teki_like"),
        }
    }
}

impl TekiShape {
    fn teki_gate(self) -> TekiGate {
        match self {
            Self::NiHa | Self::NiMo => TekiGate::Attested,
            Self::Ni | Self::Na | Self::Attributive => TekiGate::Productive,
        }
    }
}

fn teki_shape(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<TekiShape> {
    let is_ni = |ni: &Token| ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI;
    match bunsetsu.function(tokens) {
        [] if tokens.get(bunsetsu.function.end).is_some_and(|next| next.is(pos::NOUN)) => {
            Some(TekiShape::Attributive)
        }
        [ni, ha] if is_ni(ni) && ha.is_lemma(pos::BINDING_PARTICLE, "は") => Some(TekiShape::NiHa),
        [ni, mo] if is_ni(ni) && mo.is_lemma(pos::BINDING_PARTICLE, "も") => Some(TekiShape::NiMo),
        [ni] if is_ni(ni) => Some(TekiShape::Ni),
        [na] if na.is_da_aux() && na.form.is_plain(JaForm::Adnominal) => Some(TekiShape::Na),
        _ => None,
    }
}

fn teki_form(shape: TekiShape, subject: TekiSubject) -> Option<(TekiTail, TekiRule)> {
    use TekiRule::*;
    use TekiShape::*;
    use TekiSubject::*;
    use TekiTail::*;
    match (shape, subject) {
        (NiHa, Person) => Some((AfterRo("서는"), NihaPerson)),
        (NiMo, Person) => Some((AfterRo("서도"), NimoPerson)),
        (Ni, Person) => Some((Spaced("입장에서"), NiPerson)),
        (NiHa, Thing) => Some((Spaced("면에서는"), Viewpoint)),
        (NiMo, Thing) => Some((Spaced("면에서도"), Viewpoint)),
        (Na | Attributive, Thing) => Some((Spaced("같은"), Like)),
        _ => None,
    }
}

fn nominal_teki_function(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, word_site, .. } = *input;
    let [noun_tokens @ .., teki] = content_tokens else {
        return None;
    };
    if bunsetsu.rule_id != SegRule::TekiNominal || !is_teki_token(teki) {
        return None;
    }
    let shape = teki_shape(tokens, bunsetsu)?;
    let name_like = teki_name_like(tokens, bunsetsu);
    let person_form = (name_like || teki_person_noun(tokens, bunsetsu))
        .then(|| teki_form(shape, TekiSubject::Person))
        .flatten();
    let (tail, rule) = person_form.or_else(|| teki_form(shape, TekiSubject::Thing))?;
    let name_row = name_like && person_form.is_some();
    let carried = bunsetsu.accepted.as_ref();
    let gate = shape.teki_gate();
    let content_site = word_site.content;
    if !name_row && !teki_is_unlicensed(dictionary, content_tokens, gate, carried, content_site) {
        return None;
    }
    let (noun, unknown) = joined_noun(dictionary, noun_tokens)?;
    let korean = match tail {
        TekiTail::AfterRo(rest) => format!("{noun}{}{rest}", crate::hangul::josa_ro(&noun)),
        TekiTail::Spaced(rest) => {
            let head = crate::hangul::contracted_pronoun(&noun).unwrap_or(noun.as_str());
            format!("{head} {rest}")
        }
    };
    let (lex_id, chain_id) = rule.ids();
    let word = NominalWord { unknown, ..NominalWord::plain(korean, lex_id) };
    Some(NominalChainMatch::single(word, chain_id))
}

fn nominal_teki_quotative(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, quote_next, content_tokens, .. } = *input;
    if bunsetsu.rule_id == SegRule::TekiNominal
        && quote_next.quote.licenses_tte_quote()
        && let [to] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && to.is_surface(pos::CASE_PARTICLE, "と")
        && let Some((noun, unknown)) = joined_noun(dictionary, content_tokens)
    {
        return Some(NominalChainMatch {
            words: vec![NominalWord {
                unknown,
                ..NominalWord::plain(noun, "lex.teki_nominal")
            }],
            tail: NominalTail::Copula(Inflection::plain(
                ir::quotative(QuoteMood::Declarative),
                "chain.teki_quotative",
            )),
            rule_id: "chain.teki_quotative",
            ..Default::default()
        });
    }
    None
}

fn nominal_kamo_nominal(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        content_tokens,
        head,
        non_prefix_content_len,
        ..
    } = *input;
    if bunsetsu.construction.is_some() {
        return None;
    }
    let shape = kamo_nominal_shape(
        content_tokens,
        bunsetsu.function(tokens),
        KamoShireru::from(quote_next.next_is_shireru()),
        quote_next.kind() == Some(BunsetsuKind::Predicate),
    )?;
    let (noun, unknown) = joined_noun(dictionary, content_tokens)?;
    if unknown {
        return None;
    }
    let phrase = wake_negated_text(tokens, bunsetsu, content_tokens).map_or(noun, str::to_owned);
    if non_prefix_content_len == 1
        && josa_before_kamo(shape.prefix, head).is_none()
        && let Some(liked) = shaped_adjective(dictionary, head).and_then(|adjective| {
            content::liked_state_stem(tokens, bunsetsu.span.start, &adjective)
        })
    {
        return kamo_nominal_from_base(liked, &phrase, &shape);
    }
    interpret_kamo_phrase(dictionary, head, non_prefix_content_len, &phrase, &shape)
}

fn josa_before_kamo(prefix: KamoPrefix, head: &Token) -> Option<&'static str> {
    match prefix {
        KamoPrefix::Dake => Some("만"),
        KamoPrefix::Made => Some("까지"),
        KamoPrefix::Kara if is_dative_personal(head) => Some("에게서"),
        KamoPrefix::Kara if head.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE) => Some("부터"),
        KamoPrefix::Kara => Some("에서"),
        KamoPrefix::Ni if is_dative_personal(head) => Some("에게"),
        KamoPrefix::Ni => Some("에"),
        _ => None,
    }
}

fn interpret_kamo_phrase(
    dictionary: &Dictionary,
    head: &Token,
    non_prefix_content_len: usize,
    phrase: &str,
    shape: &KamoShape<'_>,
) -> Option<NominalChainMatch> {
    if let Some(josa) = josa_before_kamo(shape.prefix, head) {
        let marked = format!("{phrase}{josa}");
        let bare = KamoShape { prefix: KamoPrefix::None, ..*shape };
        let mut chain = kamo_nominal_from_base(kamo_noun_base(&marked), &marked, &bare)?;
        chain.words.iter_mut().for_each(|word| {
            word.derived = Some(DerivedForm::KamoFused { prefix: shape.prefix });
        });
        return Some(chain);
    }
    if non_prefix_content_len == 1 {
        return interpret_kamo_nominal(dictionary, head, phrase, shape);
    }
    kamo_nominal_from_base(kamo_noun_base(phrase), phrase, shape)
}

fn nominal_honorific_copula(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, quote_next, .. } = *input;
    if let Some((stem, inflection)) =
        interpret_honorific_copula(tokens, bunsetsu, dictionary, quote_next)
    {
        return Some(NominalChainMatch::predicate(
            stem,
            inflection,
            "chain.honorific_copula",
        ));
    }
    honorific_modifier(tokens, bunsetsu)
}

fn honorific_modifier(tokens: &[Token], bunsetsu: &Bunsetsu) -> Option<NominalChainMatch> {
    let [no] = bunsetsu.function(tokens) else {
        return None;
    };
    let modified = tokens.get(bunsetsu.function.end)?;
    let modifies_noun = (modified.is(pos::NOUN) || modified.is(pos::PREFIX)) && !modified.is_lemma(pos::NOUN, "通り");
    if !(no.is_no_case_particle() && modifies_noun) {
        return None;
    }
    let host = honorific_row_host(bunsetsu.content(tokens))?;
    let rule = "chain.honorific_modifier";
    let tense = host.clause_tense();
    let inflection =
        Inflection::plain(FrameEnding::ADNOMINAL, rule).with_surface_tense(tense, tense == Tense::Past);
    Some(NominalChainMatch::predicate(host.stem, inflection, rule))
}

fn is_ni_followed_by_naru(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    let is_ni = bunsetsu
        .function(tokens)
        .first()
        .is_some_and(|ni| ni.is_da_aux() && ni.form == CForm::CONTINUATIVE_NI);
    is_ni
        && tokens
            .get(bunsetsu.function.start + 1)
            .is_some_and(|naru| naru.is_lemma(pos::VERB, "成る"))
}

fn is_adjectival_use_of_shaped_noun(tokens: &[Token], bunsetsu: &Bunsetsu, head: &Token) -> bool {
    let suru_ni_naru = head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        && is_ni_followed_by_naru(tokens, bunsetsu);
    is_sugi_shape_noun(head)
        && !suru_ni_naru
        && bunsetsu.function(tokens).first().is_some_and(|da| {
            da.is_da_aux() && matches!(da.form, CForm::ADNOMINAL_GENERAL | CForm::CONTINUATIVE_NI)
        })
}

fn is_predicate_use_of_shaped_noun(tokens: &[Token], bunsetsu: &Bunsetsu, head: &Token) -> bool {
    let [copula, rest @ ..] = bunsetsu.function(tokens) else { return false };
    let is_negated = rest.iter().any(Token::has_nai_or_exist_lemma);
    head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE)
        && copula.is_da_or_desu_aux()
        && (is_negated || !matches!(copula.form, CForm::CONTINUATIVE_GENERAL | CForm::CONTINUATIVE_NI))
        && !is_adnominally_headed(tokens, bunsetsu)
}

fn nominal_shaped(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        origins,
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        head,
        non_prefix_content_len,
        function_licenses_predicate,
        ..
    } = *input;
    let is_shaped_bunsetsu = non_prefix_content_len == 1
        && (head.is(pos::ADJECTIVAL_NOUN_LIKE)
            || is_adjectival_use_of_shaped_noun(tokens, bunsetsu, head)
            || is_predicate_use_of_shaped_noun(tokens, bunsetsu, head))
        && (function_licenses_predicate
            || content::quote_particle_licenses_predicate(
                origins, tokens, bunsetsu, head, dictionary, quote_next,
            ));

    if is_shaped_bunsetsu
        && let Some(chain) =
            interpret_shaped(origins, tokens, bunsetsu, head, dictionary, quote_next)
    {
        return Some(chain);
    }
    None
}

fn nominal_shaped_quote_degree(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        origins,
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        head,
        non_prefix_content_len,
        ..
    } = *input;
    if non_prefix_content_len != 1 || !head.is(pos::ADJECTIVAL_NOUN_LIKE) {
        return None;
    }
    interpret_shaped_quote_degree(origins, tokens, bunsetsu, head, dictionary, quote_next)
}

fn nominal_tari_compound(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        content_tokens,
        head,
        function_licenses_predicate,
        word_site,
        ..
    } = *input;
    if head.is(pos::ADJECTIVAL_NOUN_TARI)
        && content_tokens.len() >= 2
        && function_licenses_predicate
        && let Some((word, consumed)) = match_compound_noun_carried(
            dictionary,
            content_tokens,
            0,
            CarryStage::TariCompound,
            bunsetsu.accepted.as_ref(),
            word_site.content,
        )
        && consumed == content_tokens.len()
        && !word.unknown
        && !word.korean.ends_with('다')
        && !word.korean.contains(' ')
        && let Some(chain) =
            interpret_tari_compound(tokens, bunsetsu, head, &word.korean, quote_next)
    {
        return Some(chain);
    }
    None
}

fn nominal_tari_to_suru(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, head, .. } = *input;
    if head.is(pos::ADJECTIVAL_NOUN_TARI)
        && content_tokens.len() == 1
        && matches!(
            bunsetsu.function(tokens),
            [to] if to.is_surface(pos::CASE_PARTICLE, "と")
        )
        && is_tari_suru_host(&tokens[bunsetsu.span.end..])
        && tari_suru_adjective_stem(dictionary, head).is_some()
    {
        return Some(NominalChainMatch::fixed("", "lex.tari_to_suru"));
    }
    None
}

fn is_adnominally_headed(tokens: &[Token], bunsetsu: &Bunsetsu) -> bool {
    bunsetsu
        .span
        .start
        .checked_sub(1)
        .and_then(|before| tokens.get(before))
        .is_some_and(|before| {
            before.is(pos::ADNOMINAL) || before.is_lemma(pos::CASE_PARTICLE, "の")
        })
}

const BARE_ROOT_CHAR_COUNT: usize = 1;

fn is_bare_hada_root(korean: &str) -> bool {
    korean.chars().count() == BARE_ROOT_CHAR_COUNT
        && (crate::hada_verb::is_hada_verb(korean)
            || crate::hada_verb::is_hada_adjective_only(korean))
}

fn is_real_noun_gloss(entry: &EntryRef<'_>) -> bool {
    !entry.shape.has(GlossShape::PREDICATE)
        && !entry.ko.adverb
        && !is_bare_hada_root(entry.korean)
}

fn is_nominal_after_modifier(
    tokens: &[Token],
    bunsetsu: &Bunsetsu,
    dictionary: &Dictionary,
    head: &Token,
) -> bool {
    is_adnominally_headed(tokens, bunsetsu)
        && peek_content_word(dictionary, head).is_some_and(|entry| is_real_noun_gloss(&entry))
}

fn nominal_bare_shaped_final(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput {
        tokens,
        bunsetsu,
        dictionary,
        quote_next,
        head,
        non_prefix_content_len,
        ..
    } = *input;
    if non_prefix_content_len == 1
        && bunsetsu.function(tokens).is_empty()
        && head.is(pos::ADJECTIVAL_NOUN_LIKE)
        && !head.is_deictic_adnominal_lemma()
        && (quote_next.is_final()
            || (quote_next.is_comma() && head.is(pos::ADJECTIVAL_NOUN))
            || quote_next.follow.orphan_no_follows
            || content::adjective_closes_before_next(tokens, bunsetsu, head, quote_next))
        && !is_nominal_after_modifier(tokens, bunsetsu, dictionary, head)
        && let Some(chain) = interpret_bare_shaped_final(
            tokens,
            bunsetsu.span.start,
            head,
            dictionary,
            quote_next,
        )
    {
        return Some(chain);
    }
    None
}

fn nominal_ppoi(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, .. } = *input;
    if let [ppoi_only] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && ppoi_only.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい")
        && let Some(ppoi_ending) = match ppoi_only.form {
            CForm::ADNOMINAL_GENERAL => Some(FrameEnding::ADNOMINAL),
            CForm::TERMINAL_GENERAL => Some(FrameEnding::DECLARATIVE),
            _ => None,
        }
    {
        if let Some(stem) = lexical_ppoi_stem(content_tokens) {
            return Some(NominalChainMatch::predicate(
                stem,
                Inflection::plain(ppoi_ending, "chain.ppoi_lexical"),
                "chain.ppoi_lexical",
            ));
        }
        let words = translate_content_words(dictionary, content_tokens);
        let stem = Stem::lexical("같", PredKind::Descriptive);
        let inflection = Inflection::plain(ppoi_ending, "chain.ppoi");
        return Some(NominalChainMatch {
            words,
            tail: NominalTail::Predicate(stem, inflection),
            rule_id: "chain.ppoi",
            ..Default::default()
        });
    }
    None
}

fn nominal_ppoi_lexical_adverb(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, content_tokens, .. } = *input;
    if let [ppoi_adverb] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && ppoi_adverb.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい")
        && ppoi_adverb.form.is_plain(JaForm::Continuative)
        && bunsetsu.rule_id == SegRule::Nominal
        && let Some(stem) = lexical_ppoi_stem(content_tokens)
    {
        return Some(NominalChainMatch::predicate(
            stem,
            Inflection::plain(FrameEnding::ADVERBIAL, "chain.ppoi_lexical"),
            "chain.ppoi_lexical",
        ));
    }
    None
}

fn nominal_ppoi_adverb(input: &NominalHeadInput<'_>) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, dictionary, content_tokens, .. } = *input;
    if let [ppoi_adverb] = &tokens[bunsetsu.content.end..bunsetsu.function.end]
        && ppoi_adverb.is_lemma(pos::SUFFIX_ADJECTIVAL, "ぽい")
        && ppoi_adverb.form.is_plain(JaForm::Continuative)
        && matches!(bunsetsu.rule_id, SegRule::Nominal | SegRule::CompoundNoun)
        && content_tokens.last().is_some_and(|last| last.is(pos::NOUN) || last.is(pos::PRONOUN) || last.is(pos::SUFFIX_NOMINAL))
        && let words = translate_content_words(dictionary, content_tokens)
        && !words.iter().any(|word| word.unknown)
        && let Some(noun) = join_nominal_words(&words)
    {
        return Some(NominalChainMatch::fixed(format!("{noun}처럼"), "chain.ppoi_adverb"));
    }
    None
}

fn is_purpose_action_noun(token: &Token) -> bool {
    let is_non_action = semantic_class::has_base(&token.lemma, SemClass::NonActionNoun);
    (is_suru_capable_noun(token) && !is_non_action)
        || semantic_class::has_base(&token.lemma, SemClass::PurposeActionNoun)
}

fn verbalized_compound_purpose(
    token: &Token,
    gloss: &str,
    dictionary: &Dictionary,
) -> Option<String> {
    let head = compound_object_noun(token.surface.as_ref(), dictionary)?;
    let nominal = gloss.strip_suffix(PURPOSE_NOMINALIZER)?;
    let (object, verb) = match nominal.rsplit_once(' ') {
        Some(split) => split,
        None => {
            let object = dictionary.lookup(head, "名詞")?.korean;
            (object, nominal.strip_prefix(object)?)
        }
    };
    if verb.is_empty() {
        return None;
    }
    let going = Layer::phrase_owned(Join::Eu, "러".to_string(), PredKind::Action);
    let verb = Stem::layered(&Stem::new(verb, PredKind::Action), going);
    Some(format!("{object} {}", verb.text))
}

fn action_noun_purpose(
    input: &NominalHeadInput<'_>,
    words: &mut [NominalWord],
) -> Option<NominalChainMatch> {
    let NominalHeadInput { tokens, bunsetsu, content_tokens, .. } = *input;
    let [ni] = bunsetsu.function(tokens) else {
        return None;
    };
    let follows_errand_verb = tokens.get(bunsetsu.function.end).is_some_and(|verb| {
        verb.is(pos::VERB) && semantic_class::has_sym(verb.lemma.sym(), SemClass::NounPurposeVerb)
    });
    let after_adnominal = bunsetsu
        .content
        .start
        .checked_sub(1)
        .and_then(|index| tokens.get(index))
        .is_some_and(|previous| previous.is(pos::ADNOMINAL));
    let token = content_tokens.last()?;
    let last_word = words.last_mut()?;
    if !ni.is_surface(pos::CASE_PARTICLE, "に")
        || !follows_errand_verb
        || after_adnominal
        || last_word.unknown
        || last_word.korean.is_empty()
    {
        return None;
    }
    match verbalized_compound_purpose(token, &last_word.korean, input.dictionary) {
        Some(phrase) => {
            last_word.korean.clear();
            last_word.push_text(&phrase);
        }
        None if is_purpose_action_noun(token) => last_word.push_text("하러"),
        None => return None,
    }
    last_word.relabel("lex.action_noun_purpose");
    Some(NominalChainMatch {
        words: words.to_vec(),
        rule_id: "lex.action_noun_purpose",
        ..Default::default()
    })
}
