use super::bunsetsu::Bunsetsu;
use super::context::facts::FactData;
use super::context::facts_native_u8::te_morau_receive_verb;
use super::grammar::nominal_chain::NominalTail;
use super::grammar::nominal_chain::nominal_predicate::mark_giver;
use super::plan::{PlanNode, PlanNodeKind, PlanOrigin};
use crate::conjugate::Stem;
use crate::layer::LayerOp;
use super::grammar::nominal_chain::nominal_predicate::{
    MorauVerb, is_first_person_content, is_person_evidence, is_second_person_content,
    marks_morau_giver,
};
use super::kakari::KakariTree;
use crate::adopt_policy::escape_tsv_cell;
use crate::case_frame::CaseParticle;
use crate::ja_form::JaForm;
use crate::semantic_class::{self, SemClass};
use crate::token::{Token, ctype, pos};
use crate::verb_transitivity;

const ABSENT_CELL: &str = "-";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GiverPerson {
    First,
    Second,
    Third,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Giver {
    Phrase { segment: usize, person: GiverPerson },
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Receiver {
    Phrase { segment: usize },
    Speaker,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MorauAct {
    Statement,
    Question,
    Directive,
    Intention,
    Wish,
    Request,
    Permission,
    Obligation,
    SelfAct,
}

impl MorauAct {
    fn implies_speaker_receives(self) -> bool {
        !matches!(self, MorauAct::Statement | MorauAct::Question)
    }

    fn addresses_giver(self) -> bool {
        matches!(self, MorauAct::Request | MorauAct::Directive)
    }

    fn yields_to_topic(self) -> bool {
        matches!(self, MorauAct::Permission | MorauAct::Obligation)
    }

    fn keeps_topic_as_receiver(self) -> bool {
        !matches!(self, MorauAct::Request | MorauAct::Directive)
            && !matches!(self, MorauAct::Permission | MorauAct::Obligation)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BenefactiveFrame {
    predicate: usize,
    morau: usize,
    giver: Giver,
    receiver: Receiver,
    act: MorauAct,
    receiving_topic: Option<usize>,
}

#[derive(Clone, Copy)]
struct Clause<'a> {
    tokens: &'a [Token],
    segments: &'a [Bunsetsu],
    kakari: &'a KakariTree,
}

impl<'a> Clause<'a> {
    fn span(self, segment: usize) -> &'a [Token] {
        let span = &self.segments[segment].span;
        &self.tokens[span.start..span.end]
    }

    fn ends_clause(self, segment: usize) -> bool {
        self.span(segment).iter().any(|token| {
            token.is_surface(pos::SUPPLEMENTARY_SYMBOL, "。")
                || in_class(token, SemClass::MorauScanBracket)
        })
    }

    fn is_earlier_predicate(self, segment: usize) -> bool {
        self.segments[segment]
            .content(self.tokens)
            .iter()
            .any(|token| token.is(pos::VERB))
    }

    fn earlier_segments(self, predicate: usize) -> impl Iterator<Item = usize> {
        (0..predicate).rev().take_while(move |&at| !self.ends_clause(at))
    }

    fn depends_on(self, argument: usize, predicate: usize) -> bool {
        let mut at = argument;
        while let Some(head) = self.kakari.head(at) {
            if head == predicate {
                return true;
            }
            if head > predicate || self.is_earlier_predicate(head) {
                return false;
            }
            at = head;
        }
        false
    }

    fn person_head(self, segment: usize) -> Option<&'a Token> {
        let content = self.segments[segment].content(self.tokens);
        content.last().filter(|head| is_person_evidence(head, content))
    }

    fn nominal_head(self, segment: usize) -> Option<&'a Token> {
        self.segments[segment].content(self.tokens).last().filter(|head| {
            head.is(pos::NOUN) || head.is(pos::PRONOUN) || head.is(pos::SUFFIX)
        })
    }

    fn fills_complement(self, segment: usize) -> bool {
        match self.segments[segment].span.clone() {
            span if span.is_empty() => false,
            span => match &self.tokens[span.start..span.end] {
                [.., last] if last.is(pos::ADJECTIVE) => last.form.is(JaForm::Continuative),
                [.., noun, ni] => noun.is(pos::ADJECTIVAL_NOUN) && ni.is_da_aux(),
                _ => false,
            },
        }
    }

    fn verb_takes_recipient(self, predicate: usize) -> bool {
        self.segments[predicate].content(self.tokens).iter().any(|token| {
            in_class(token, SemClass::ActiveRecipientVerb)
                || in_class(token, SemClass::RareruNegatedRecipientVerb)
        })
    }

    fn giver(self, predicate: usize, verb: MorauVerb) -> Giver {
        self.giver_among(predicate, verb, true)
            .or_else(|| self.giver_among(predicate, verb, false))
            .unwrap_or(Giver::Unknown)
    }

    fn giver_among(self, predicate: usize, verb: MorauVerb, persons: bool) -> Option<Giver> {
        for at in self.earlier_segments(predicate) {
            let Some(particle) = giving_particle(self.span(at)) else {
                continue;
            };
            let needs_person = persons || verb.causative || particle == CaseParticle::Kara;
            let head = if needs_person { self.person_head(at) } else { self.nominal_head(at) };
            let Some(head) = head else {
                continue;
            };
            let bunsetsu = &self.segments[at];
            if verb.causative && self.verb_takes_recipient(predicate) {
                continue;
            }
            let permitter = MorauVerb { causative: false, ..verb };
            if !self.depends_on(at, predicate)
                || !marks_morau_giver(particle, permitter, head, self.tokens, bunsetsu)
            {
                continue;
            }
            let content = bunsetsu.content(self.tokens);
            let person = if is_first_person_content(content) {
                GiverPerson::First
            } else if is_second_person_content(content) {
                GiverPerson::Second
            } else {
                GiverPerson::Third
            };
            return Some(Giver::Phrase { segment: at, person });
        }
        None
    }

    fn topic(self, predicate: usize, giver: Giver) -> Option<usize> {
        self.earlier_segments(predicate).find(|&at| {
            !matches!(giver, Giver::Phrase { segment, .. } if segment == at)
                && marks_topic_or_subject(self.span(at))
                && self.person_head(at).is_some()
                && self.depends_on(at, predicate)
        })
    }

    fn flows_into(self, from: usize, target: usize) -> bool {
        std::iter::successors(self.kakari.head(from), |&at| self.kakari.head(at))
            .take_while(|&at| at <= target)
            .any(|at| at == target)
    }

    fn states_something(self, segment: usize) -> bool {
        self.is_earlier_predicate(segment)
            || self.span(segment).iter().any(|token| token.is(pos::ADJECTIVE) || token.is_da_aux())
    }

    fn scopes_over(self, argument: usize, predicate: usize) -> bool {
        self.depends_on(argument, predicate)
            || self.kakari.head(argument).is_some_and(|head| {
                head > predicate
                    && self.flows_into(predicate, head)
                    && !(argument + 1..predicate).any(|between| self.states_something(between))
            })
    }

    fn marks_a_bare_nominal(self, segment: usize) -> bool {
        let span = self.span(segment);
        span.iter()
            .rposition(|token| token.is(pos::BINDING_PARTICLE))
            .and_then(|at| at.checked_sub(1))
            .is_some_and(|at| {
                span[at].is(pos::NOUN) || span[at].is(pos::PRONOUN) || span[at].is(pos::SUFFIX)
            })
    }

    fn does_a_noun_act(self, predicate: usize) -> bool {
        matches!(
            self.segments[predicate].content(self.tokens),
            [.., noun, verb]
                if noun.is(pos::NOUN) && verb.is_lemma(pos::VERB_NON_INDEPENDENT, "為る")
        )
    }

    fn stated_topic(self, predicate: usize, giver: Giver) -> Option<usize> {
        self.marked_topic(predicate, giver, |at| self.depends_on(at, predicate))
    }

    fn marked_topic(
        self,
        predicate: usize,
        giver: Giver,
        attaches: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        self.earlier_segments(predicate).find(|&at| {
            !matches!(giver, Giver::Phrase { segment, .. } if segment == at)
                && self.span(at).iter().any(|token| {
                    token.is_lemma(pos::BINDING_PARTICLE, "は")
                        || token.is_surface(pos::BINDING_PARTICLE, "も")
                })
                && marks_topic_or_subject(self.span(at))
                && self.person_head(at).is_some()
                && attaches(at)
        })
    }

    fn receiver_of_topic(self, segment: usize) -> Receiver {
        if is_first_person_content(self.segments[segment].content(self.tokens)) {
            Receiver::Speaker
        } else {
            Receiver::Phrase { segment }
        }
    }

    fn first_person_argument(self, predicate: usize) -> Option<usize> {
        self.earlier_segments(predicate).find(|&at| {
            giving_particle(self.span(at)).is_some()
                && is_first_person_content(self.segments[at].content(self.tokens))
                && self.depends_on(at, predicate)
        })
    }

    fn has_object_between(self, from: usize, predicate: usize) -> bool {
        (from + 1..=predicate).any(|at| {
            self.span(at).iter().any(|token| token.is_surface(pos::CASE_PARTICLE, "を"))
        })
    }

    fn first_person_receives(self, predicate: usize, verb: MorauVerb, act: MorauAct) -> bool {
        self.first_person_argument(predicate).is_some_and(|at| {
            verb.causative
                || act == MorauAct::Request
                || self.verb_takes_recipient(predicate)
                || self.has_object_between(at, predicate)
        })
    }

    fn addressed_topic(self, predicate: usize) -> Option<usize> {
        self.earlier_segments(predicate).find(|&at| {
            self.span(at).iter().any(|token| token.is_lemma(pos::BINDING_PARTICLE, "は"))
                && marks_topic_or_subject(self.span(at))
                && self.person_head(at).is_some()
                && !is_first_person_content(self.segments[at].content(self.tokens))
                && self.depends_on(at, predicate)
        })
    }

    fn verb_is_intransitive(self, predicate: usize) -> bool {
        self.segments[predicate]
            .content(self.tokens)
            .last()
            .is_some_and(|verb| verb_transitivity::is_intransitive_verb(verb.lemma_base()))
    }

    fn receiving_topic(
        self,
        predicate: usize,
        giver: Giver,
        verb: MorauVerb,
        act: MorauAct,
        tail: &FunctionTail<'_>,
    ) -> Option<usize> {
        let morau = tail.morau();
        let states = matches!(
            act,
            MorauAct::Statement | MorauAct::Question | MorauAct::Intention | MorauAct::Directive
        );
        let receives = morau.is_lemma(pos::VERB_NON_INDEPENDENT, "貰う")
            && morau.conjugation_type.is(ctype::GODAN)
            && !verb.causative
            && !verb.passive
            && states
            && !(act == MorauAct::Directive && tail.has(|t| t.is(pos::CONJUNCTIVE_PARTICLE)))
            && !tail.is_volitional()
            && !tail.negates_in_condition();
        if !receives {
            return None;
        }
        let scoping = |at| self.marks_a_bare_nominal(at) && self.scopes_over(at, predicate);
        let topic = self.marked_topic(predicate, giver, scoping)?;
        let modifies_a_noun = self.tokens[tail.end..].first().is_some_and(|next| next.is(pos::NOUN));
        if modifies_a_noun && !self.depends_on(topic, predicate) {
            return None;
        }
        let content = self.segments[topic].content(self.tokens);
        let receivable = match giver {
            Giver::Phrase { .. } => self.does_a_noun_act(predicate),
            Giver::Unknown => {
                self.has_object_between(topic, predicate) && !self.verb_is_intransitive(predicate)
            }
        };
        (!is_second_person_content(content) && receivable).then_some(topic)
    }

    fn settle_giver(self, predicate: usize, giver: Giver, verb: MorauVerb, act: MorauAct) -> Giver {
        let drops_first = matches!(giver, Giver::Phrase { person: GiverPerson::First, .. })
            && self.first_person_receives(predicate, verb, act);
        let giver = if drops_first { Giver::Unknown } else { giver };
        match self.addressed_topic(predicate) {
            Some(segment) if giver == Giver::Unknown && act.addresses_giver() => {
                Giver::Phrase { segment, person: GiverPerson::Second }
            }
            _ => giver,
        }
    }

    fn receiver(
        self,
        predicate: usize,
        giver: Giver,
        verb: MorauVerb,
        act: MorauAct,
    ) -> Receiver {
        if self.first_person_receives(predicate, verb, act) {
            return Receiver::Speaker;
        }
        if !act.keeps_topic_as_receiver() {
            return match self.stated_topic(predicate, giver).filter(|_| act.yields_to_topic()) {
                Some(segment) => self.receiver_of_topic(segment),
                None => Receiver::Speaker,
            };
        }
        match self.topic(predicate, giver) {
            Some(segment) => self.receiver_of_topic(segment),
            None if act.implies_speaker_receives() => Receiver::Speaker,
            None => Receiver::Unknown,
        }
    }
}

fn before_focus_particles(span: &[Token]) -> &[Token] {
    let end = span
        .iter()
        .rposition(|token| {
            !(token.is(pos::BINDING_PARTICLE)
                || token.is(pos::ADVERBIAL_PARTICLE)
                || token.is(pos::SUPPLEMENTARY_SYMBOL))
        })
        .map_or(0, |at| at + 1);
    &span[..end]
}

fn giving_particle(span: &[Token]) -> Option<CaseParticle> {
    let marked = before_focus_particles(span);
    let last = marked.last()?;
    let after_nominalizer =
        marked.len() > 1 && marked[marked.len() - 2].is(pos::NOMINALIZING_PARTICLE);
    if after_nominalizer {
        None
    } else if last.is_surface(pos::CASE_PARTICLE, "に") {
        Some(CaseParticle::Ni)
    } else if last.is_surface(pos::CASE_PARTICLE, "から") {
        Some(CaseParticle::Kara)
    } else {
        None
    }
}

fn marks_topic_or_subject(span: &[Token]) -> bool {
    let marked = span.iter().rposition(|token| {
        token.is_surface(pos::CASE_PARTICLE, "が")
            || token.is_lemma(pos::BINDING_PARTICLE, "は")
            || token.is_surface(pos::BINDING_PARTICLE, "も")
    });
    marked.is_some_and(|at| at > 0 && !span[at - 1].is(pos::CASE_PARTICLE))
}

fn in_class(token: &Token, class: SemClass) -> bool {
    semantic_class::has_base(&token.lemma, class)
}

fn is_tail_word(token: &Token) -> bool {
    token.has_permission_or_wide_lemma()
        || [
            SemClass::MorauPermitExtra,
            SemClass::MorauWishLemma,
            SemClass::MorauObligationHead,
            SemClass::MorauIntentNoun,
            SemClass::MorauHearsayLemma,
        ]
        .into_iter()
        .any(|class| in_class(token, class))
}

fn is_tail_member(token: &Token) -> bool {
    token.is(pos::AUX_VERB)
        || token.is(pos::VERB_NON_INDEPENDENT)
        || token.is(pos::ADJECTIVE_NON_INDEPENDENT)
        || token.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
        || token.is(pos::FINAL_PARTICLE)
        || token.is(pos::BINDING_PARTICLE)
        || token.is(pos::ADVERBIAL_PARTICLE)
        || token.is(pos::NOMINALIZING_PARTICLE)
        || token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::COMMA)
        || is_tail_word(token)
}

fn ends_utterance(rest: &[Token]) -> bool {
    rest.iter()
        .take_while(|token| !in_class(token, SemClass::MorauSentenceEnd))
        .all(|token| token.is(pos::FINAL_PARTICLE) || token.is(pos::SUPPLEMENTARY_SYMBOL))
}

struct FunctionTail<'a> {
    tokens: &'a [Token],
    end: usize,
    closed: bool,
}

impl<'a> FunctionTail<'a> {
    fn of(after: &'a [Token]) -> Self {
        let mut end = 1;
        while let Some(token) = after.get(end) {
            let next = after.get(end + 1);
            let joins = token.is(pos::CONJUNCTIVE_PARTICLE)
                && (next.is_some_and(|next| is_tail_word(next) || next.is(pos::BINDING_PARTICLE))
                    || in_class(&after[end - 1], SemClass::MorauNegationAux)
                    || ends_utterance(&after[end + 1..]))
                || token.is(pos::COMMA) && next.is_some_and(is_tail_word);
            let exclaims = in_class(token, SemClass::MorauExclaimNominal)
                && in_class(&after[end - 1], SemClass::MorauNegationAux)
                && ends_utterance(&after[end + 1..]);
            if !joins && !exclaims && !is_tail_member(token) {
                break;
            }
            end += 1;
            if in_class(token, SemClass::MorauSentenceEnd) {
                break;
            }
        }
        let tokens = &after[..end];
        let closed = tokens.last().is_some_and(|last| in_class(last, SemClass::MorauSentenceEnd))
            || after.get(end).is_none_or(|next| {
                next.is(pos::SUPPLEMENTARY_SYMBOL) && !next.is(pos::COMMA)
                    || next.is(pos::BRACKET_CLOSE)
                    || next.is(pos::WHITESPACE)
            });
        Self { tokens, end: 0, closed }
    }

    fn has(&self, predicate: impl Fn(&Token) -> bool) -> bool {
        self.tokens[1..].iter().any(predicate)
    }

    fn has_class(&self, class: SemClass) -> bool {
        self.has(|token| in_class(token, class))
    }

    fn morau(&self) -> &Token {
        &self.tokens[0]
    }

    fn asks(&self) -> bool {
        self.has(|token| {
            token.is_surface(pos::SUPPLEMENTARY_SYMBOL, "?")
                || token.is(pos::FINAL_PARTICLE) && in_class(token, SemClass::MorauQuestionParticle)
        })
    }

    fn is_potential(&self) -> bool {
        !self.morau().conjugation_type.is(ctype::GODAN)
    }

    fn permission_connector(&self) -> Option<&Token> {
        let at = self.tokens.iter().skip(1).position(|token| {
            token.has_permission_or_wide_lemma() || in_class(token, SemClass::MorauPermitExtra)
        })? + 1;
        if self.tokens[at + 1..].iter().any(Token::is_ta_aux) {
            return None;
        }
        self.tokens[..at]
            .iter()
            .rev()
            .find(|token| !(token.is(pos::BINDING_PARTICLE) || token.is(pos::COMMA)))
    }

    fn permits(&self) -> bool {
        self.permission_connector().is_some_and(Token::is_te_de)
    }

    fn hopes(&self) -> bool {
        self.permission_connector()
            .is_some_and(|token| in_class(token, SemClass::MorauQuotingParticle))
    }

    fn obliges(&self) -> bool {
        let negated_at = self
            .tokens
            .iter()
            .position(|token| in_class(token, SemClass::MorauNegationAux));
        negated_at.is_some_and(|at| {
            let after = &self.tokens[at + 1..];
            self.tokens[at].form.is(JaForm::Conditional)
                || self.tokens[at].form.fuses_ba()
                || after.iter().any(|token| {
                    token.is(pos::CONJUNCTIVE_PARTICLE)
                        && in_class(token, SemClass::MorauConditionalParticle)
                        || in_class(token, SemClass::MorauObligationHead)
                })
        })
    }

    fn negates_in_condition(&self) -> bool {
        self.tokens
            .iter()
            .position(|token| in_class(token, SemClass::MorauNegationAux))
            .is_some_and(|at| {
                self.tokens[at + 1..].iter().any(|token| token.is(pos::CONJUNCTIVE_PARTICLE))
            })
    }

    fn is_volitional(&self) -> bool {
        self.morau().form.is(JaForm::Volitional)
            || self.has(|token| token.is_masu() && token.form.is(JaForm::Volitional))
    }

    fn rest_after_polite(&self) -> &[Token] {
        match &self.tokens[1..] {
            [masu, rest @ ..] if masu.is_masu() && masu.form.is_plain(JaForm::Terminal) => rest,
            rest => rest,
        }
    }

    fn is_nonpast_bare(&self) -> bool {
        let rest = self.rest_after_polite();
        let bare = rest.iter().all(|token| {
            token.is(pos::FINAL_PARTICLE)
                || token.is(pos::SUPPLEMENTARY_SYMBOL)
                || token.is(pos::CONJUNCTIVE_PARTICLE)
        });
        bare && self.closes_as_nonpast() && !rest.is_empty()
    }

    fn is_nonpast_unmarked(&self) -> bool {
        self.rest_after_polite().iter().all(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
            && self.closes_as_nonpast()
    }

    fn closes_as_nonpast(&self) -> bool {
        self.morau().form.is_plain(JaForm::Terminal)
            || self.rest_after_polite().len() + 2 == self.tokens.len()
    }
}

fn act_of(tail: &FunctionTail<'_>, causative: bool, giver: Giver) -> MorauAct {
    let past = tail.has(Token::is_ta_aux);
    let asks = tail.asks();
    let addressed = matches!(giver, Giver::Phrase { person: GiverPerson::Second, .. });
    let wish = tail.has_class(SemClass::MorauWishLemma);
    let confirms = tail.has(|token| {
        token.is(pos::FINAL_PARTICLE) && in_class(token, SemClass::MorauConfirmingParticle)
    });
    if tail.permits() {
        if asks { MorauAct::Request } else { MorauAct::Permission }
    } else if tail.obliges() {
        MorauAct::Obligation
    } else if tail.hopes() || wish && !asks && !tail.has_class(SemClass::MorauHearsayLemma) {
        MorauAct::Wish
    } else if tail.is_volitional() {
        let pressed = addressed || asks;
        if causative {
            MorauAct::SelfAct
        } else if pressed {
            MorauAct::Directive
        } else {
            MorauAct::Intention
        }
    } else if asks {
        if tail.is_potential() && !past && !confirms {
            MorauAct::Request
        } else {
            MorauAct::Question
        }
    } else if tail.has_class(SemClass::MorauIntentNoun) {
        MorauAct::Intention
    } else if causative && tail.closed && !past && !tail.is_potential() && !wish {
        MorauAct::SelfAct
    } else if tail.closed
        && !tail.is_potential()
        && (tail.is_nonpast_bare()
            && !matches!(giver, Giver::Phrase { person: GiverPerson::Third, .. })
            || addressed && tail.is_nonpast_unmarked())
    {
        MorauAct::Directive
    } else {
        MorauAct::Statement
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MorauVoice {
    Gives,
    Receives,
    TopicReceives,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MorauBinding {
    pub giver: Option<usize>,
    pub topic: Option<usize>,
    pub voice: MorauVoice,
    pub morau: usize,
}

pub fn morau_bindings(env: &FactData) -> Box<[MorauBinding]> {
    BenefactiveFrame::frames(env.tokens, env.segments, env.kakari)
        .filter_map(|frame| {
            let giver = match frame.giver {
                Giver::Phrase { segment, person } if person != GiverPerson::First => Some(segment),
                _ => None,
            };
            let topic = frame.receiving_topic;
            let voice = if topic.is_some() {
                MorauVoice::TopicReceives
            } else if te_morau_receive_verb(env, frame.predicate) {
                MorauVoice::Receives
            } else {
                MorauVoice::Gives
            };
            let marks = giver.is_some() || topic.is_some();
            marks.then_some(MorauBinding { giver, topic, voice, morau: frame.morau })
        })
        .collect()
}

fn node_covers(node: &PlanNode, at: usize) -> bool {
    matches!(&node.origin, PlanOrigin::Tokens(span) if span.start <= at && at < span.end)
}

fn predicate_stem(node: &PlanNode) -> Option<&Stem> {
    match node.kind() {
        PlanNodeKind::Predicate(chain) => Some(&chain.stem),
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::Predicate(stem, _) => Some(stem),
            _ => None,
        },
        _ => None,
    }
}

fn says_giving(stem: &Stem) -> bool {
    stem.layer_data().is_some_and(|data| {
        let has = |wanted: LayerOp| data.layers.iter().any(|layer| layer.op == wanted);
        let gives = has(LayerOp::Benefactive)
            || has(LayerOp::BenefactiveHonorific)
            || has(LayerOp::DemandedGiving);
        gives && !has(LayerOp::Receive)
    })
}

pub fn mark_givers(nodes: &mut [PlanNode], env: &FactData, bindings: &[MorauBinding]) {
    for binding in bindings.iter().filter(|binding| binding.voice == MorauVoice::Gives) {
        let Some(giver) = binding.giver else {
            continue;
        };
        let gives = nodes
            .iter()
            .filter(|node| node_covers(node, binding.morau))
            .filter_map(predicate_stem)
            .any(says_giving);
        let Some(head_at) = env.segments[giver].content.end.checked_sub(1) else {
            continue;
        };
        if !gives {
            continue;
        }
        for node in nodes.iter_mut().filter(|node| node_covers(node, head_at)) {
            if let PlanNodeKind::Nominal(chain) = node.kind_mut()
                && chain.tail == NominalTail::None
            {
                mark_giver(&mut chain.particles);
            }
        }
    }
}

impl BenefactiveFrame {
    pub const HEADER: &'static str =
        "line\tpredicate_segment\tpredicate\tgiver\tgiver_person\treceiver\tact\tja\tko_line";

    fn frames<'a>(
        tokens: &'a [Token],
        segments: &'a [Bunsetsu],
        kakari: &'a KakariTree,
    ) -> impl Iterator<Item = BenefactiveFrame> + 'a {
        let clause = Clause { tokens, segments, kakari };
        tokens
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0].is_te_de() && pair[1].is_receive_benefactive_aux())
            .filter_map(move |(at, _)| {
                let morau = at + 1;
                let predicate = segments
                    .iter()
                    .position(|segment| segment.span.start <= morau && morau < segment.span.end)?;
                let start = segments[predicate].span.start;
                let before = &tokens[start.min(at)..at];
                let verb = MorauVerb {
                    predicate_start: start,
                    causative: before.iter().any(Token::is_causative_aux),
                    passive: before.iter().any(Token::is_passive_aux),
                    complement_filled: predicate
                        .checked_sub(1)
                        .is_some_and(|at| clause.fills_complement(at)),
                };
                let giver = clause.giver(predicate, verb);
                let mut tail = FunctionTail::of(&tokens[morau..]);
                tail.end = morau + tail.tokens.len();
                let act = act_of(&tail, verb.causative, giver);
                let receiving_topic = clause.receiving_topic(predicate, giver, verb, act, &tail);
                let (giver, receiver, act) = match receiving_topic {
                    Some(topic) => {
                        let act = if act == MorauAct::Directive { MorauAct::Statement } else { act };
                        (giver, clause.receiver_of_topic(topic), act)
                    }
                    None => (
                        clause.settle_giver(predicate, giver, verb, act),
                        clause.receiver(predicate, giver, verb, act),
                        act,
                    ),
                };
                let frame =
                    BenefactiveFrame { predicate, morau, giver, receiver, act, receiving_topic };
                Some(frame)
            })
    }

    pub fn collect(tokens: &[Token], segments: &[Bunsetsu], kakari: &KakariTree) -> Vec<FrameSite> {
        let clause = Clause { tokens, segments, kakari };
        let ja: String = tokens.iter().map(|token| token.surface.as_ref()).collect();
        Self::frames(tokens, segments, kakari)
            .map(|frame| FrameSite::read(clause, frame, &ja))
            .collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameSite {
    frame: BenefactiveFrame,
    predicate_text: String,
    giver_text: String,
    receiver_text: String,
    ja: String,
}

impl FrameSite {
    fn read(clause: Clause<'_>, frame: BenefactiveFrame, ja: &str) -> Self {
        let text = |segment: usize| -> String {
            clause.span(segment).iter().map(|token| token.surface.as_ref()).collect()
        };
        let giver_text = match frame.giver {
            Giver::Phrase { segment, .. } => text(segment),
            Giver::Unknown => ABSENT_CELL.to_owned(),
        };
        let receiver_text = match frame.receiver {
            Receiver::Phrase { segment } => text(segment),
            Receiver::Speaker => "Speaker".to_owned(),
            Receiver::Unknown => "Unknown".to_owned(),
        };
        Self {
            predicate_text: text(frame.predicate),
            giver_text,
            receiver_text,
            ja: ja.to_owned(),
            frame,
        }
    }

    pub fn tsv_row(&self, line_number: usize, ko_line: &str) -> String {
        let person = match self.frame.giver {
            Giver::Phrase { person, .. } => format!("{person:?}"),
            Giver::Unknown => "Unknown".to_owned(),
        };
        let cells = [
            line_number.to_string(),
            self.frame.predicate.to_string(),
            escape_tsv_cell(&self.predicate_text),
            escape_tsv_cell(&self.giver_text),
            person,
            escape_tsv_cell(&self.receiver_text),
            format!("{:?}", self.frame.act),
            escape_tsv_cell(&self.ja),
            escape_tsv_cell(ko_line),
        ];
        cells.join("\t")
    }
}
