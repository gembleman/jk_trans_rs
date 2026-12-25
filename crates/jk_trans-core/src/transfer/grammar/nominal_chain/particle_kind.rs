use super::*;
use super::super::guard::{GuardSite, particle_kind};
use super::super::stages::first_hit;
use crate::transfer::context::punct::is_comma_surface;
use crate::transfer::grammar::headword_government_key_of;
use crate::verb_government;
use jk_trans_rules_ir::nominal_guard::{self, ParticleAtom, TokenField};

pub type Matched = (ParticleKind, usize);

pub enum Recognition {
    Pass,
    Found(Matched),
    Reject,
}

pub use Recognition::{Found, Pass, Reject};

impl From<Option<Matched>> for Recognition {
    fn from(matched: Option<Matched>) -> Self {
        matched.map_or(Pass, Found)
    }
}

#[derive(Clone, Copy)]
pub struct ProbeFlags {
    pub datte_ok: bool,
    pub nante_quoted: bool,
    pub predicate_follows: bool,
    pub quote_names_next_noun: bool,
}

#[derive(Clone, Copy)]
pub struct ParticleProbe<'a> {
    pub origins: Origins<'a>,
    pub tokens: &'a [Token],
    pub index: usize,
    pub head: &'a Token,
    pub function_end: usize,
    pub datte_ok: bool,
    pub nante_quoted: bool,
    pub predicate_follows: bool,
    pub quote_names_next_noun: bool,
    quote_next: &'a QuoteNextContext<'a>,
    pub token: &'a Token,
    pub is_auxiliary_de: bool,
    pub surface: &'a str,
    pub lemma: &'a str,
    pub nante_head: bool,
    pub next_verb: Option<&'a Token>,
}

impl<'a> ParticleProbe<'a> {
    pub fn next(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.index + offset)
    }

    pub fn verb(&self) -> NextVerb {
        self.quote_next.next_verb()
    }

    fn new(
        origins: Origins<'a>,
        tokens: &'a [Token],
        index: usize,
        head: &'a Token,
        function_end: usize,
        ProbeFlags { datte_ok, nante_quoted, predicate_follows, quote_names_next_noun }: ProbeFlags,
        quote_next: &'a QuoteNextContext<'a>,
    ) -> Option<Self> {
        let token = &tokens[index];
        let is_auxiliary_de = token.is_de_copula();
        let is_tari_tomo = token.is(pos::AUX_VERB)
            && token.surface.as_ref() == "たり"
            && tokens.get(index + 1).is_some_and(|t| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "とも"));
        if !token.is(pos::PARTICLE) && !is_auxiliary_de && !is_tari_tomo {
            return None;
        }
        let surface = token.surface.as_ref();
        let lemma = if is_auxiliary_de { "で" } else { token.lemma.as_ref() };

        let nante_head = head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::SUFFIX_NOMINAL);
        let next_verb = tokens[function_end..].iter().take(3).find(|t| !t.is(pos::ADVERB) && !t.is(pos::NOUN_COMMON_ADVERBIAL_CAPABLE));
        Some(Self {
            origins,
            tokens,
            index,
            head,
            function_end,
            datte_ok,
            nante_quoted,
            predicate_follows,
            quote_names_next_noun,
            quote_next,
            token,
            is_auxiliary_de,
            surface,
            lemma,
            nante_head,
            next_verb,
        })
    }
}

pub fn match_particle_kind(
    origins: Origins,
    tokens: &[Token],
    index: usize,
    head: &Token,
    function_end: usize,
    flags: ProbeFlags,
    quote_next: &QuoteNextContext<'_>,
) -> Option<Matched> {
    let probe = ParticleProbe::new(origins, tokens, index, head, function_end, flags, quote_next)?;
    match first_hit!(site = &probe, |member| member(&probe);
        particle_kind::PARTICLE_NANTE_AFTER_CASE => recognize_nante_after_case,
        particle_kind::PARTICLE_KA_NANTE => recognize_ka_nante,
        particle_kind::PARTICLE_DATTE_AFTER_CASE => recognize_datte_after_case,
        particle_kind::PARTICLE_NYA_DATIVE => recognize_nya_dative,
        particle_kind::PARTICLE_NI_DATIVE => recognize_ni_dative,
        particle_kind::PARTICLE_DE => super::de::recognize_de,
        particle_kind::PARTICLE_TO => recognize_to,
        particle_kind::PARTICLE_KKARA_ORIGIN => recognize_kkara,
        particle_kind::PARTICLE_KARA => recognize_kara,
        particle_kind::PARTICLE_MADE => recognize_made,
        particle_kind::PARTICLE_BASIC_CASE => super::surface::recognize_basic_case,
        particle_kind::PARTICLE_GENITIVE_NO => super::surface::recognize_no,
        particle_kind::PARTICLE_NARI => super::surface::recognize_nari,
        particle_kind::PARTICLE_LIMIT => super::surface::recognize_limit_particles,
        particle_kind::PARTICLE_N_NI => super::surface::recognize_n_ni,
        particle_kind::PARTICLE_EMPHASIS => super::surface::recognize_emphasis_particles,
        particle_kind::PARTICLE_TARA => super::surface::recognize_tara,
        particle_kind::PARTICLE_DEGREE => super::surface::recognize_degree_particles,
        particle_kind::PARTICLE_TARI => super::surface::recognize_tari,
        particle_kind::PARTICLE_TTE => super::surface::recognize_tte,
        particle_kind::PARTICLE_KA_YARA => super::surface::recognize_ka_yara,
    ) {
        Some(Recognition::Found(matched)) => Some(matched),
        _ => None,
    }
}

impl GuardSite for ParticleProbe<'_> {
    type Context = nominal_guard::Particle;

    fn holds(&self, atom: ParticleAtom<SemClass>) -> bool {
        match atom {
            ParticleAtom::Token(TokenField::Surface, class) => semantic_class::has_text(&self.token.surface, class),
            ParticleAtom::Token(TokenField::Lemma, class) if self.is_auxiliary_de => {
                semantic_class::has(self.lemma, class)
            }
            ParticleAtom::Token(TokenField::Lemma, class) => {
                semantic_class::has_text(self.token.lemma.text(), class)
            }
        }
    }
}

fn nante_de_kind(tokens: &[Token], index: usize, head: &Token) -> ParticleKind {
    match de_default_settled(tokens, index, head) {
        DeDefault::Instrumental => ParticleKind::AsGeneral,
        _ => ParticleKind::TopicAt,
    }
}

fn recognize_nante_after_case(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe {
        tokens, index, head, nante_quoted, token, is_auxiliary_de, surface, lemma, nante_head,
        next_verb, ..
    } = *probe;
    if nante_head
        && !nante_quoted
        && probe.next(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "なんて"))
        && lemma == surface
        && (token.is(pos::CASE_PARTICLE) || is_auxiliary_de)
    {
        let kind = match lemma {
            "に" if next_verb.is_some_and(|t| t.is(pos::VERB) && t.lemma.as_ref() == "成る") => {
                Some(ParticleKind::Nanka)
            }
            "に" if is_dative_personal(head) => Some(ParticleKind::TopicInPerson),
            "に" | "へ" => Some(ParticleKind::TopicIn),
            "で" => Some(nante_de_kind(tokens, index, head)),
            "から" if is_dative_personal(head) => Some(ParticleKind::LikeText("한테서는")),
            "から" => Some(ParticleKind::TopicAt),
            "と" => Some(ParticleKind::TopicWith),
            _ => None,
        };
        if let Some(kind) = kind {
            return Found((kind, 2));
        }
    }
    Pass
}

fn recognize_ka_nante(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { head, token, lemma, nante_head, .. } = *probe;
    if nante_head
        && lemma == "か"
        && head.lemma.as_ref() != "何"
        && token.is(pos::ADVERBIAL_PARTICLE)
        && probe.next(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "なんて"))
    {
        return Found((ParticleKind::LikeText("인지는"), 2));
    }
    Pass
}

fn recognize_datte_after_case(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe {
        tokens, index, head, function_end, datte_ok, token, is_auxiliary_de, surface, lemma,
        nante_head, ..
    } = *probe;
    if datte_ok
        && nante_head
        && lemma == surface
        && (token.is(pos::CASE_PARTICLE) || is_auxiliary_de || lemma == "から" || lemma == "まで")
        && index + 3 == function_end
        && probe.next(1).is_some_and(|t| t.is_copula(CopulaForm::Plain))
        && probe.next(2).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "って"))
    {
        let wh = head.is(pos::PRONOUN)
            && semantic_class::has_exact_lemma(head, SemClass::NanteWhLemma);
        let personal = is_dative_personal(head) || is_person_dono(tokens, index, head);
        let place_pronoun =
            semantic_class::has_exact_lemma(head, SemClass::DeicticPlacePronounNear);
        if wh {
            let text = match lemma {
                "に" if personal => Some("에게든"),
                "に" | "へ" => Some("에든"),
                "で" => Some("에서든"),
                "から" => Some("에서든"),
                "まで" => Some("까지든"),
                _ => None,
            };
            if let Some(text) = text {
                return Found((ParticleKind::LikeText(text), 3));
            }
        } else if !head.is(pos::PRONOUN) || is_personal(head) || personal || place_pronoun {
            let kind = match lemma {
                "に" | "へ" if personal => Some(ParticleKind::AlsoInPerson),
                "に" | "へ" => Some(ParticleKind::AlsoIn),
                "で" if place_pronoun || is_place_head(head) => Some(ParticleKind::AlsoAt),
                "で" => Some(ParticleKind::EvenCopula),
                "から" => {
                    let sense = from_sense(tokens, index, head, function_end, &probe.verb());
                    Some(ParticleKind::FromEven(sense))
                }
                "まで" if head.lemma.as_ref() == "今" => Some(ParticleKind::LikeText("까지도")),
                "まで" => Some(ParticleKind::LikeText("까지라도")),
                _ => None,
            };
            if let Some(kind) = kind {
                return Found((kind, 3));
            }
        }
    }
    Pass
}

fn recognize_nya_dative(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { tokens, index, head, token, .. } = *probe;
    if token.is(pos::CASE_PARTICLE)
        && (head.is(pos::NOUN) || head.is(pos::PRONOUN))
        && (!(head.surface.chars().count() <= 2
            && head.surface.chars().all(|c| matches!(c, 'ぁ'..='ゟ' | 'ァ'..='ヿ')))
            || (head.is(pos::PRONOUN) && head.surface.chars().count() == 2
                && semantic_class::has_exact_lemma(head, SemClass::SpeakerAddresseePronounLemma)))
        && probe.next(1).is_some_and(|t| {
            if t.is(pos::SUPPLEMENTARY_SYMBOL) {
                matches!(t.surface.as_ref(), "、" | ",")
            } else {
                !(t.is(pos::PARTICLE) || t.is(pos::AUX_VERB) || t.is(pos::SUFFIX) || t.surface.as_ref() == "い"
                    || t.is_surface(pos::INTERJECTION_FILLER, "ん"))
            }
        })
    {
        let role = base_role(BaseKey::Nya, tokens, index, head, &probe.verb());
        return Found((dative_kind(role, DativeMarker::Topic), 1));
    }
    Pass
}

const ONLY_CALLED: ParticleKind =
    ParticleKind::Enumerate { with_coda: "이라고밖에", without_coda: "라고밖에" };

const CALLED: ParticleKind = ParticleKind::Enumerate { with_coda: "이라고", without_coda: "라고" };

fn shares_thinking(verb: &Token) -> bool {
    matches!(verb.lemma_untagged(), "考える" | "考えられる")
}

fn heads_person(probe: &ParticleProbe) -> bool {
    probe
        .index
        .checked_sub(1)
        .is_some_and(|head| semantic_class::has_sym(probe.tokens[head].lemma.sym(), SemClass::Person))
}

fn called_to_an_extent(probe: &ParticleProbe) -> bool {
    let focused = probe.next(1).is_some_and(|t| {
        t.is(pos::ADVERBIAL_PARTICLE) && semantic_class::has_sym(t.lemma.sym(), SemClass::CalledExtentParticle)
    });
    let only_topics_follow = probe
        .tokens
        .get(probe.index + 2..probe.function_end)
        .is_some_and(|rest| rest.iter().all(|t| t.is(pos::BINDING_PARTICLE)));
    let names_or_judges = |verb: &Token| {
        semantic_class::has_sym(verb.lemma.sym(), SemClass::OnlyCalledVerb)
            && !(shares_thinking(verb) && heads_person(probe))
    };
    focused && only_topics_follow && probe.tokens.get(probe.function_end).is_some_and(names_or_judges)
}

fn quotes_a_limit(probe: &ParticleProbe) -> bool {
    let after_limit = probe
        .index
        .checked_sub(1)
        .is_some_and(|before| probe.tokens[before].is(pos::ADVERBIAL_PARTICLE));
    after_limit
        && probe.index + 1 == probe.function_end
        && probe.next(1).is_some_and(|verb| {
            semantic_class::has_sym(verb.lemma.sym(), SemClass::QuoteVerbAcrossSubject)
                || sets_an_amount(probe, verb)
        })
}

fn sets_an_amount(probe: &ParticleProbe, verb: &Token) -> bool {
    let counts = is_amount_head(probe.head)
        || probe.tokens[probe.index - 1].is_lemma(pos::ADVERBIAL_PARTICLE, "まで");
    let fixes = verb.lemma.as_ref() != "為る";
    counts && fixes && semantic_class::has_sym(verb.lemma.sym(), SemClass::PcIntentionQuote)
}

fn only_before(probe: &ParticleProbe, verbs: SemClass) -> bool {
    probe.next(1).is_some_and(|t| t.is_lemma(pos::ADVERBIAL_PARTICLE, "しか"))
        && probe.index + 2 == probe.function_end
        && probe.next(2).is_some_and(|verb| semantic_class::has_sym(verb.lemma.sym(), verbs))
}

fn appears_only_as(probe: &ParticleProbe) -> bool {
    let head = probe.head;
    let is_heard = probe.next(2).is_some_and(|verb| verb.lemma.as_ref() == "聞こえる");
    let names_perceiver = head.is(pos::PRONOUN)
        || head.lemma.as_ref() == "自分"
        || is_heard && is_dative_personal(head);
    !names_perceiver && only_before(probe, SemClass::OnlyAppearanceVerb)
}

const PERSON_GOAL_NI: &str = "に_사람";

fn person_goal(marker: DativeMarker) -> &'static str {
    match marker {
        DativeMarker::Topic => "한테는",
        DativeMarker::Also => "한테도",
        _ => "한테",
    }
}

fn recognize_ni_dative(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { tokens, index, head, token, .. } = *probe;
    if token.is(pos::CASE_PARTICLE) && appears_only_as(probe) {
        return Found((ParticleKind::Instrumental, 1));
    }
    if token.is(pos::CASE_PARTICLE) {
        let (key, marker, consumed) = if probe.next(1).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は")) {
            (BaseKey::NiWa, DativeMarker::Topic, 2)
        } else if probe.next(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も")) {
            (BaseKey::NiMo, DativeMarker::Also, 2)
        } else {
            (BaseKey::Ni, DativeMarker::None, 1)
        };
        if token.lemma.as_ref() == PERSON_GOAL_NI {
            return Found((ParticleKind::LikeText(person_goal(marker)), consumed));
        }
        let role = base_role(key, tokens, index, head, &probe.verb());
        return Found((dative_kind(role, marker), consumed));
    }
    Pass
}

const CHOICE_RANGE_AMONG: ParticleKind =
    ParticleKind::Enumerate { with_coda: " 중", without_coda: " 중" };

pub fn precedes_choice_range(probe: &ParticleProbe, particle_len: usize) -> bool {
    let ParticleProbe { tokens, index, function_end, .. } = *probe;
    let wh_at = index + particle_len;
    wh_at == function_end
        && tokens
            .get(wh_at)
            .is_some_and(|t| semantic_class::has_sym(t.lemma.sym(), SemClass::ChoiceWhLemma))
        && tokens.get(wh_at + 1).is_some_and(|t| {
            t.is(pos::PARTICLE)
                && semantic_class::has_sym(t.surface.sym(), SemClass::ChoiceFollowParticle)
        })
        && tokens[..index]
            .iter()
            .rev()
            .find(|t| is_punctuation(t) || t.is(pos::PARTICLE) || t.is(pos::VERB))
            .is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "と"))
}

const DEFINITION_TOPIC: ParticleKind =
    ParticleKind::Enumerate { with_coda: "이란", without_coda: "란" };
const THOUGHT_TOPIC: ParticleKind =
    ParticleKind::Enumerate { with_coda: "이라고는", without_coda: "라고는" };

fn topic_after_to(probe: &ParticleProbe) -> ParticleKind {
    let after = probe.tokens.get(probe.index + 2..).unwrap_or_default();
    let after_comma = after.first().is_some_and(|t| is_comma_surface(&t.surface));
    let head = probe.head;
    let singles_out_person = head.is(pos::NOUN_PROPER_PERSON)
        || is_dative_personal(head) && !head.is(pos::NOUN_COMMON)
        || is_person_dono(probe.tokens, probe.index, head);
    if let Some(asked) = asks_who(after) {
        return asked;
    }
    let nominal = !head.is(pos::ADJECTIVAL_NOUN);
    let says = !singles_out_person && nominal && after.first().is_some_and(Token::is_say_verb);
    if after_comma && denies_a_thought(after) || says || denies_a_quote(after) {
        THOUGHT_TOPIC
    } else if !singles_out_person && names_definition(probe, after, after_comma) {
        DEFINITION_TOPIC
    } else {
        ParticleKind::TopicWith
    }
}

fn asks_who(after_topic: &[Token]) -> Option<ParticleKind> {
    let asked = after_topic
        .iter()
        .position(|t| !(t.is(pos::ADVERB) || is_comma_surface(&t.surface)))?;
    if !semantic_class::has_sym(after_topic[asked].lemma.sym(), SemClass::IdentityWhoLemma) {
        return None;
    }
    let tail = &after_topic[asked + 1..];
    let end = tail
        .iter()
        .position(|t| t.is(pos::PERIOD) || is_comma_surface(&t.surface))
        .unwrap_or(tail.len());
    let tail = &tail[..end];
    if matches!(tail, [no, koto, ..] if no.surface.as_ref() == "の" && koto.lemma_base() == "事") {
        return Some(DEFINITION_TOPIC);
    }
    let quoted = tail
        .windows(2)
        .position(|pair| pair[0].is_da_or_desu_aux() && pair[1].is_surface(pos::CASE_PARTICLE, "と"));
    let predicate = quoted.map_or(tail, |at| &tail[..=at]);
    let closes = predicate.iter().all(|t| {
        t.is_da_or_desu_aux()
            || t.is(pos::FINAL_PARTICLE)
            || t.is(pos::NOMINALIZING_PARTICLE)
            || t.is_surface(pos::ADVERBIAL_PARTICLE, "か")
    });
    let paused = after_topic.first().is_some_and(|t| is_comma_surface(&t.surface));
    closes.then_some(if paused { DEFINITION_TOPIC } else { ParticleKind::Subject })
}

fn denies_a_thought(after_topic: &[Token]) -> bool {
    after_topic
        .windows(2)
        .take_while(|pair| !pair[0].is(pos::PERIOD))
        .find(|pair| pair[0].is(pos::VERB))
        .is_some_and(|pair| pair[0].is_lemma(pos::VERB, "思う") && pair[1].is_nai_negation())
}

fn denies_a_quote(after_topic: &[Token]) -> bool {
    let [verb, negation, ..] = after_topic else { return false };
    (verb.is_say_verb() || verb.is_lemma(pos::VERB, "思う") || verb.is_lemma(pos::VERB, "限る"))
        && negation.is_nai_negation()
}

fn names_definition(probe: &ParticleProbe, after: &[Token], after_comma: bool) -> bool {
    if probe.head.is(pos::PRONOUN) {
        return false;
    }
    if equates_to_meaning(after) {
        return true;
    }
    let asks_what = after
        .iter()
        .find(|t| t.lemma.as_ref() != "一体")
        .is_some_and(|t| t.is_lemma(pos::PRONOUN, "何"));
    let clause = || after.iter().take_while(|t| !t.is(pos::PERIOD));
    let relates = closing_content(after).is_some_and(takes_companion) && !names_own_companion(after);
    if after_comma {
        return !relates
            && (asks_what || identifies_a_person(after) || !is_dative_personal(probe.head));
    }
    let asks_itself = after.first().is_some_and(Token::is_question_mark);
    let quoted = probe.head.is(pos::BRACKET_CLOSE);
    let explains = !is_dative_personal(probe.head) && ends_in_explanation(after);
    let defines = !relates && (quoted || explains || identifies_a_person(after));
    asks_itself || (asks_what || defines) && !clause().any(is_comparison_word)
}

fn names_own_companion(after_topic: &[Token]) -> bool {
    after_topic
        .windows(2)
        .take_while(|pair| !pair[1].is(pos::PERIOD))
        .any(|pair| {
            pair[1].is_surface(pos::CASE_PARTICLE, "と")
                && (pair[0].is(pos::NOUN) || pair[0].is(pos::PRONOUN) || pair[0].is(pos::SUFFIX_NOMINAL))
        })
}

fn equates_to_meaning(after_topic: &[Token]) -> bool {
    let ends_clause = |at: usize| {
        after_topic[at..]
            .iter()
            .find(|t| !t.is(pos::AUX_VERB))
            .is_none_or(|t| t.is(pos::PERIOD) || is_comma_surface(&t.surface))
    };
    after_topic
        .windows(2)
        .enumerate()
        .take_while(|(_, pair)| !pair[0].is(pos::PERIOD))
        .any(|(at, pair)| {
            let names = pair[0].is_surface(pos::CASE_PARTICLE, "を")
                && (pair[1].is_lemma(pos::VERB, "言う") || pair[1].is_lemma(pos::VERB, "指す"));
            let means = pair[0].is_lemma(pos::NOUN, "意味");
            names && ends_clause(at + 2)
                || means && (pair[1].is_lemma(pos::VERB, "為る") || ends_clause(at + 1))
        })
}

fn ends_in_explanation(after_topic: &[Token]) -> bool {
    let end = after_topic.iter().position(|t| t.is(pos::PERIOD)).unwrap_or(after_topic.len());
    let clause = &after_topic[..end];
    let mut from_end = clause
        .iter()
        .rev()
        .skip_while(|t| t.is(pos::FINAL_PARTICLE) || t.is(pos::AUX_VERB));
    let Some(last) = from_end.next() else { return false };
    let explains = last.is_lemma(pos::NOUN, "事") || last.is_lemma(pos::NOUN, "物");
    let modified = from_end.next().is_some_and(|t| t.is(pos::VERB) || t.is(pos::ADJECTIVE) || t.is(pos::AUX_VERB));
    explains && modified
}

fn identifies_a_person(after_topic: &[Token]) -> bool {
    let end = after_topic.iter().position(|t| t.is(pos::PERIOD)).unwrap_or(after_topic.len());
    let mut from_end = after_topic[..end].iter().rev().skip_while(|t| {
        t.is(pos::FINAL_PARTICLE) || t.is(pos::AUX_VERB) || t.is(pos::NOMINALIZING_PARTICLE)
    });
    from_end.next().is_some_and(Token::is_koto_noun)
        && from_end.next().is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "の"))
        && from_end.next().is_some_and(|t| t.is(pos::PRONOUN) || is_dative_personal(t))
}

fn is_comparison_word(token: &Token) -> bool {
    semantic_class::has_sym(token.lemma.sym(), SemClass::SymmetricRelation)
        || token.is_lemma(pos::VERB, "変わる")
}

fn takes_companion(token: &Token) -> bool {
    let sahen_noun = token.is(pos::NOUN_COMMON_SURU_CAPABLE);
    is_comparison_word(token)
        || (sahen_noun || token.is(pos::VERB))
            && verb_government::governs_comitative(headword_government_key_of(token, sahen_noun))
}

fn closing_content(after_topic: &[Token]) -> Option<&Token> {
    let clause = after_topic
        .iter()
        .skip_while(|t| is_comma_surface(&t.surface))
        .take_while(|t| !t.is(pos::PERIOD) && !is_comma_surface(&t.surface));
    let after_adverb = std::iter::once(false).chain(clause.clone().map(|t| t.is(pos::ADVERB)));
    clause
        .zip(after_adverb)
        .filter(|(t, _)| {
            t.is(pos::VERB) || t.is(pos::NOUN) || t.is(pos::ADJECTIVE) || t.is(pos::ADJECTIVAL_NOUN)
        })
        .filter(|(t, after_adverb)| {
            (*after_adverb || !t.is(pos::VERB_NON_INDEPENDENT))
                && !semantic_class::has_sym(t.lemma.sym(), SemClass::FormalNounLemma)
        })
        .map(|(t, _)| t)
        .last()
}

fn recognize_to(probe: &ParticleProbe) -> Recognition {
    if !probe.token.is(pos::CASE_PARTICLE) {
        return Pass;
    }
    Found(case_to_reading(probe))
}

fn judges_what_happened(probe: &ParticleProbe) -> bool {
    probe.head.is_lemma(pos::NOUN, "物")
        && probe.head.surface.as_ref() == "もの"
        && probe.index + 1 == probe.function_end
        && probe.next(1).is_some_and(|verb| {
            [SemClass::QuoteSuru, SemClass::QuoteVerbThink, SemClass::QuoteVerbPerceive]
                .into_iter()
                .any(|class| semantic_class::has_sym(verb.lemma.sym(), class))
        })
}

const HEARSAY_NAMED: ParticleKind =
    ParticleKind::Enumerate { with_coda: "이라는", without_coda: "라는" };

fn has_counted_head(probe: &ParticleProbe) -> bool {
    probe
        .index
        .checked_sub(2)
        .is_some_and(|before| probe.tokens[before].is(pos::NOUN_NUMERAL))
}

fn introduces_hearsay(probe: &ParticleProbe) -> bool {
    probe.index + 2 <= probe.function_end
        && (!is_dative_personal(probe.head) || has_counted_head(probe))
        && probe.next(1).is_some_and(|t| t.is_lemma(pos::CASE_PARTICLE, "の"))
        && probe.next(2).is_some_and(|t| t.lemma_base() == "事")
        && probe.next(3).is_none_or(|t| t.is_da_or_desu_aux() || t.is(pos::PERIOD))
}

fn negates_amount_cost(probe: &ParticleProbe) -> bool {
    let after = probe.tokens.get(probe.function_end..).unwrap_or_default();
    let mut rest = after.iter().skip_while(|t| t.is(pos::ADVERB));
    let costs = rest.next().is_some_and(|verb| {
        verb.is(pos::VERB)
            && semantic_class::has(verb.lemma_base(), SemClass::ToAmountCostVerb)
    });
    costs && rest.take(2).any(|t| t.is_nai() || matches!(t.lemma_base(), "ず" | "まい"))
}

fn case_to_reading(probe: &ParticleProbe) -> Matched {
    if introduces_hearsay(probe) {
        return (HEARSAY_NAMED, 2);
    }
    if is_amount_head(probe.head) && negates_amount_cost(probe) {
        return (ParticleKind::Additive, 1);
    }
    if judges_what_happened(probe) {
        return (ParticleKind::Instrumental, 1);
    }
    if only_before(probe, SemClass::OnlyCalledVerb) {
        return (ONLY_CALLED, 2);
    }
    if called_to_an_extent(probe) || quotes_a_limit(probe) {
        return (CALLED, 1);
    }
    if precedes_choice_range(probe, 1) {
        return (CHOICE_RANGE_AMONG, 1);
    }
    if probe.next(1).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は")) {
        return (topic_after_to(probe), 2);
    }
    if closes_with_ka_de(probe) {
        let text = if is_physical_place_head(probe.head) {
            " 같은 데서는"
        } else {
            " 같은 걸로는"
        };
        return (ParticleKind::LikeText(text), 3);
    }
    if probe.next(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "か")) {
        return (ParticleKind::OrSomething, 2);
    }
    if probe.next(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "やら")) {
        return quote_yara_reading(probe);
    }
    (ParticleKind::Comitative, 1)
}

fn closes_with_ka_de(probe: &ParticleProbe) -> bool {
    probe.index + 3 == probe.function_end
        && probe.next(1).is_some_and(|t| t.is_surface(pos::ADVERBIAL_PARTICLE, "か"))
        && probe.next(2).is_some_and(|t| {
            (t.is_da_aux() || t.is_lemma(pos::CASE_PARTICLE, "で")) && t.has_ja_surface()
        })
}

fn quote_yara_reading(probe: &ParticleProbe) -> Matched {
    let marker: Option<&str> =
        probe.next(2).filter(|t| t.is(pos::PARTICLE)).map(|t| t.surface.as_ref());
    let (text, consumed) = match marker {
        Some("は") => (" 건", 3),
        Some("が") => (" 게", 3),
        Some("を") => (" 걸", 3),
        Some("も") => (" 것도", 3),
        _ => (" 것", 2),
    };
    (ParticleKind::QuoteYara(text), consumed)
}

fn recognize_kkara(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { head, token, .. } = *probe;
    if token.is(pos::CASE_PARTICLE) && (head.is(pos::NOUN) || head.is(pos::PRONOUN)) {
        return Found((ParticleKind::LikeText("부터"), 1));
    }
    Pass
}

fn recognize_kara(probe: &ParticleProbe) -> Recognition {
    let ParticleProbe { tokens, index, head, function_end, .. } = *probe;
    if is_event_since_head(tokens, index, head, function_end) {
        return Found((ParticleKind::LikeText(" 이후"), 1));
    }
    let sense = from_sense(tokens, index, head, function_end, &probe.verb());
    if sense == FromSense::Agent {
        return Found(first_person_agent_kind(probe.next(1)));
    }
    if probe.next(1).is_some_and(|t| t.is_lemma(pos::BINDING_PARTICLE, "は")) {
        return Found((ParticleKind::TopicFrom(sense), 2));
    }
    if index + 2 == function_end
        && probe.next(1).is_some_and(|t| {
            (t.is_da_aux() || t.is_lemma(pos::CASE_PARTICLE, "で"))
                && t.has_ja_surface()
        })
    {
        return Found((ParticleKind::TopicFrom(sense), 2));
    }
    if probe.next(1).is_some_and(|t| t.is_surface(pos::BINDING_PARTICLE, "も")) {
        return Found((ParticleKind::AlsoFrom(sense), 2));
    }
    if let Some(kind) = from_particle_before_no(sense, tokens, index) {
        return Found((kind, 2));
    }
    Found((ParticleKind::From(sense), 1))
}

fn first_person_agent_kind(marker: Option<&Token>) -> (ParticleKind, usize) {
    match marker {
        Some(t) if t.is_lemma(pos::BINDING_PARTICLE, "は") => (ParticleKind::Topic, 2),
        Some(t) if t.is_surface(pos::BINDING_PARTICLE, "も") => (ParticleKind::Additive, 2),
        _ => (ParticleKind::Subject, 1),
    }
}

fn recognize_made(probe: &ParticleProbe) -> Recognition {
    if probe.next(1).is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "に")) {
        return Found((ParticleKind::UntilBy, 2));
    }
    Found((ParticleKind::Until, 1))
}
