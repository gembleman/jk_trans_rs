use crate::conjugate::{PredKind, Stem};
use crate::token::{joined_surface, pos};
use crate::ja_form::JaForm;
use crate::transfer::context::punct::{COMMA_MARKS, QUESTION_MARKS, feeling_mark_ends_at};
use jk_trans_rules_ir::char_class::is_heart_or_note;
use super::*;
use crate::transfer::grammar::predicate_chain::{
    is_nante_time_word, nante_ask_verb_content, nante_quote_verb_content, nante_thought_verb,
};
use crate::transfer::resolve::{consumed, failing, retire};
use crate::transfer::sentence_idiom::{
    attach, attachable_previous, occupied_span, previous_korean,
};

#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Comma,
    Weak,
    Stop,
}

enum After {
    End,
    Boundary,
    CommaQuote,
    Quote,
    Thought,
    Ask,
    Noun { speech: bool, adverbial: bool },
    Adjective,
    How,
    Verb,
    Joke(usize),
    Unknown,
    Other,
}

enum Reply {
    Josa(&'static str, &'static str),
    Word(&'static str),
    Blank,
}

struct Ahead {
    question: bool,
    more: bool,
    asks_after_comma: bool,
}

impl TransferPlanner<'_> {
    pub(super) fn plan_nante(&mut self, tokens: &[Token], index: usize) -> Option<usize> {
        let at = self.state.nodes.len() - 1;
        if !self.state.nodes[at].is_unknown_word() {
            return None;
        }
        self.attach_ttara(tokens, at);
        let after = self.nante_after(tokens, index);
        if matches!(after, After::Unknown) {
            return None;
        }
        let ahead = Ahead {
            question: question_ahead(tokens, index),
            more: (index + 1..tokens.len()).any(|at| {
                let token = &tokens[at];
                !is_mark_punctuation(token) && !is_small_kana_tail(token)
            }),
            asks_after_comma: asks_after_comma(tokens, index),
        };
        let elongated = self
            .line
            .source_text(index)
            .is_some_and(|source| source.contains(['ー', 'ｰ', '〜', '～', '~']));
        let before = failing(&self.state.nodes[..at]);
        let reply = if let Some(host) = host_before(tokens, &self.state.nodes, at) {
            host_reply(tokens, &self.state.nodes, host, &after, &ahead)
        } else if let Some(outcome) = particle_apply(tokens, &mut self.state.nodes, at, &after, &ahead) {
            outcome
        } else {
            mark_reply(tokens, &self.state.nodes, at, &after, elongated, &ahead)
        };
        let reply = reply?;
        let node = &mut self.state.nodes[at];
        let kind = match reply {
            Reply::Josa(with_coda, without_coda) => PlanNodeKind::QuotedJosa { with_coda, without_coda },
            Reply::Word(text) => PlanNodeKind::word(text),
            Reply::Blank => PlanNodeKind::Layout(String::new()),
        };
        node.rewrite(kind, "idiom.nante", NodeTag::Other);
        node.effect = NodeEffect::Plain;
        let gone = consumed(&before, &self.state.nodes[..at]);
        retire(&mut self.state.unknown, &gone);
        if let After::Joke(next) = after {
            let span = NormalizedSpan::new(index, next + 1);
            self.state.nodes[at].origin = PlanOrigin::Tokens(span.clone());
            self.push_interior_gaps(&span);
            return Some(next + 1 - index);
        }
        Some(1)
    }

    fn attach_ttara(&mut self, tokens: &[Token], nante: usize) {
        let Some(particle) = attachable_previous(&self.state.nodes, nante) else {
            return;
        };
        let Some((start, end)) = occupied_span(&self.state.nodes[particle]) else {
            return;
        };
        if !self.state.nodes[particle].is_unknown_word() || end - start != 1 || tokens[start].surface.as_ref() != "ったら" {
            return;
        }
        let Some(host) = attachable_previous(&self.state.nodes, particle) else {
            return;
        };
        let noun = last_token(tokens, &self.state.nodes[host]).is_some_and(|t| t.is(pos::NOUN) || t.is(pos::PRONOUN));
        let Some(korean) = previous_korean(&self.state.nodes[host]).map(str::to_owned).filter(|_| noun) else {
            return;
        };
        let before = failing(&self.state.nodes[..nante]);
        attach(&mut self.state.nodes, particle, host, format!("{korean}도 참"));
        let gone = consumed(&before, &self.state.nodes[..nante]);
        retire(&mut self.state.unknown, &gone);
    }

    fn nante_after(&self, tokens: &[Token], index: usize) -> After {
        let Some(next) = next_token(tokens, index) else {
            return After::End;
        };
        let token = &tokens[next];
        if is_small_kana_tail(token) {
            return After::Boundary;
        }
        if is_mark_punctuation(token) {
            return self.after_mark(tokens, next);
        }
        if let Some(after) = after_final_ne_na(tokens, next) {
            return after;
        }
        if self.fallback_unknown(token) {
            return After::Unknown;
        }
        let lead = NanteLead::new(tokens, next);
        after_lexical(&lead, index).unwrap_or_else(|| after_head_class(&lead))
    }

    fn after_mark(&self, tokens: &[Token], next: usize) -> After {
        let text = tokens[next].surface.as_ref();
        if is_opening_punctuation(&tokens[next].surface) || is_closing_mark(&tokens[next]) {
            return After::Other;
        }
        let following = next_token(tokens, next);
        if is_long_mark(text) && following.is_some_and(|at| self.fallback_unknown(&tokens[at])) {
            return After::Unknown;
        }
        let comma = text.starts_with(COMMA_MARKS);
        let quoted = following
            .is_some_and(|at| nante_quote_verb_content(&tokens[at..]) || tokens[at].lemma.as_ref() == "言える");
        if comma && quoted { After::CommaQuote } else { After::Boundary }
    }

    pub(super) fn fallback_unknown(&self, token: &Token) -> bool {
        (token.is(pos::PARTICLE) || token.is(pos::AUX_VERB))
            && grammar::nominal_chain::default_word(self.dictionary, token).unknown
    }
}

struct NanteLead<'t> {
    tokens: &'t [Token],
    start: usize,
    skip: usize,
}

impl<'t> NanteLead<'t> {
    fn new(tokens: &'t [Token], start: usize) -> Self {
        Self { tokens, start, skip: usize::from(tokens[start].is(pos::PREFIX)) }
    }

    fn first(&self) -> &'t Token {
        &self.tokens[self.start]
    }

    fn head(&self) -> &'t Token {
        self.tokens.get(self.start + self.skip).unwrap_or(self.first())
    }

    fn after_head(&self, offset: usize) -> Option<&'t Token> {
        self.tokens.get(self.start + self.skip + offset)
    }

    fn tokens_from_head(&self, offset: usize) -> Option<&'t [Token]> {
        self.tokens.get(self.start + self.skip + offset..)
    }
}

fn after_final_ne_na(tokens: &[Token], next: usize) -> Option<After> {
    let first = &tokens[next];
    if !(first.is(pos::FINAL_PARTICLE) && semantic_class::has_sym(first.surface.sym(), SemClass::FinalNeNa)) {
        return None;
    }
    let closed = next_token(tokens, next).is_none_or(|at| {
        is_mark_punctuation(&tokens[at]) && !is_opening_punctuation(&tokens[at].surface)
    });
    Some(if closed { After::Joke(next) } else { After::Unknown })
}

fn asks_after_nante(lead: &NanteLead, index: usize) -> bool {
    let (tokens, first) = (lead.tokens, lead.first());
    let dictionary_form = first.form.is(JaForm::Terminal) || first.form.is(JaForm::Adnominal);
    let head = lead.head();
    let ask_noun = head.is(pos::NOUN)
        && semantic_class::has_exact_lemma(head, SemClass::NanteAskNounLemma)
        && lead.after_head(1).is_some_and(|t| t.is_lemma(pos::VERB, "為る"));
    ask_noun
        || (first.is_say_verb() && dictionary_form)
        || (nante_ask_verb_content(&tokens[lead.start..]) && question_ahead(tokens, index))
}

fn after_lexical(lead: &NanteLead, index: usize) -> Option<After> {
    let (tokens, first) = (lead.tokens, lead.first());
    let second = tokens.get(lead.start + 1);
    if first.is_say_verb() && second.is_some_and(|t| t.surface.as_ref() == "方") {
        return Some(After::Noun { speech: true, adverbial: false });
    }
    if asks_after_nante(lead, index) {
        return Some(After::Ask);
    }
    if nante_thought_verb(first) {
        return Some(After::Thought);
    }
    if nante_quote_verb_content(&tokens[lead.start..]) {
        return Some(After::Quote);
    }
    if first.is(pos::ADVERB) && semantic_class::has_exact_lemma(first, SemClass::NanteHowLemma) {
        return Some(After::How);
    }
    None
}

fn after_head_class(lead: &NanteLead) -> After {
    let first = lead.head();
    let second = lead.after_head(1);
    if first.is_lemma_untagged(pos::ADJECTIVE, "無い") || first.is_lemma(pos::ADJECTIVE, "ない") {
        return After::Verb;
    }
    let rashii = first.is(pos::ADVERB)
        && second.is_some_and(|t| t.lemma.as_ref() == "らしい" && t.is_modern_dictionary_form());
    if first.is(pos::ADJECTIVE) || first.is(pos::ADJECTIVAL_NOUN) || rashii {
        return After::Adjective;
    }
    if first.is(pos::NOUN_COMMON) || first.is(pos::NOUN_PROPER) {
        return after_noun(lead, first, second);
    }
    if first.is(pos::VERB) {
        return After::Verb;
    }
    After::Other
}

fn after_noun(lead: &NanteLead, noun: &Token, second: Option<&Token>) -> After {
    if semantic_class::has_exact_lemma(noun, SemClass::NanteFeelingNounLemma)
        && second.is_some_and(|t| t.is(pos::ADJECTIVE))
    {
        return After::Adjective;
    }
    if noun.lemma.as_ref() == "事" {
        return after_koto(lead.tokens, lead.start);
    }
    if semantic_class::has_exact_lemma(noun, SemClass::NanteOtherNounLemma) {
        return After::Other;
    }
    let speech = semantic_class::has_exact_lemma(noun, SemClass::NanteSpeechNounLemma);
    if second.is_some_and(|t| t.is_surface(pos::CASE_PARTICLE, "を"))
        && lead.tokens_from_head(2).is_some_and(nante_quote_verb_content)
    {
        return After::Ask;
    }
    let adverbial = second.is_some_and(|t| {
        (t.is(pos::PARTICLE) || t.is(pos::AUX_VERB))
            && semantic_class::has_sym(t.surface.sym(), SemClass::NiDeSurface)
    });
    After::Noun { speech, adverbial: adverbial && !speech }
}

fn after_koto(tokens: &[Token], start: usize) -> After {
    let tail = tokens.get(start + 1..).unwrap_or_default();
    let tail = match tail {
        [wa, rest @ ..]
            if wa.is(pos::BINDING_PARTICLE)
                && semantic_class::has_sym(wa.surface.sym(), SemClass::MoWaSurface) =>
        {
            rest
        }
        rest => rest,
    };
    let absent = tail.first().is_some_and(|t| {
        let aru = t.is_lemma(pos::VERB, "有る") && t.surface.starts_with("あり");
        t.is_lemma_untagged(pos::ADJECTIVE, "無い") || aru
    });
    if absent { After::Noun { speech: true, adverbial: false } } else { After::Other }
}

fn next_token(tokens: &[Token], index: usize) -> Option<usize> {
    (index + 1 < tokens.len()).then_some(index + 1)
}

fn adjacent(nodes: &[PlanNode], first: usize, second: usize) -> bool {
    let spans = (occupied_span(&nodes[first]), occupied_span(&nodes[second]));
    let (Some((_, end)), Some((start, _))) = spans else {
        return false;
    };
    end == start
}

fn last_token<'a>(tokens: &'a [Token], node: &PlanNode) -> Option<&'a Token> {
    occupied_span(node).map(|(_, end)| &tokens[end - 1])
}

fn exclamatory(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::NanteExclamatorySurface)
}

fn host_before(tokens: &[Token], nodes: &[PlanNode], index: usize) -> Option<usize> {
    let host = attachable_previous(nodes, index)?;
    host_ok(tokens, nodes, host).then_some(host)
}

fn host_ok(tokens: &[Token], nodes: &[PlanNode], host: usize) -> bool {
    if nodes[host].is_unknown_word() {
        return false;
    }
    let Some(last) = last_token(tokens, &nodes[host]) else {
        return false;
    };
    let nouns = [
        pos::NOUN,
        pos::PRONOUN,
        pos::ADVERB,
        pos::ADJECTIVAL_NOUN,
        pos::SUFFIX,
        pos::ADNOMINAL,
        pos::INTERJECTION,
    ];
    let nominal = nouns.iter().any(|&class| last.is(class));
    nominal && !exclamatory(last)
}

enum Particle {
    Possessive,
    Suffix(&'static str),
    Question,
    Copula,
}

fn particle_apply(
    tokens: &[Token],
    nodes: &mut [PlanNode],
    index: usize,
    after: &After,
    ahead: &Ahead,
) -> Option<Option<Reply>> {
    let particle = attachable_previous(nodes, index)?;
    if !nodes[particle].is_unknown_word() {
        return None;
    }
    let (start, end) = occupied_span(&nodes[particle])?;
    if end - start != 1 {
        return None;
    }
    let kind = match tokens[start].surface.as_ref() {
        "まで" => Particle::Suffix("까지"),
        "だけ" => Particle::Suffix("만"),
        "か" => Particle::Question,
        "だ" => Particle::Copula,
        "の" => Particle::Possessive,
        "て" => return te_request(tokens, nodes, particle, after),
        _ => return None,
    };
    let host = host_before(tokens, nodes, particle);
    let reply = match (&kind, host) {
        (Particle::Possessive, Some(host)) => {
            let noun = last_token(tokens, &nodes[host]).is_some_and(|t| t.is(pos::NOUN) || t.is(pos::PRONOUN));
            let verbal = previous_korean(&nodes[host]).is_none_or(|korean| korean.ends_with('다'));
            (noun && !verbal).then(|| host_reply(tokens, nodes, host, after, ahead)).flatten()
        }
        (Particle::Suffix(_), Some(host)) => {
            let verbal = previous_korean(&nodes[host]).is_none_or(|korean| korean.ends_with('다'));
            (!verbal).then(|| host_reply(tokens, nodes, host, after, ahead)).flatten()
        }
        (Particle::Question, Some(host)) => {
            let quote = matches!(after, After::Quote | After::CommaQuote | After::Ask);
            quote.then(|| host_reply(tokens, nodes, host, &After::Quote, ahead)).flatten()
        }
        (Particle::Copula, Some(host)) => host_reply(tokens, nodes, host, after, ahead),
        (Particle::Copula, None) => clause_reply(tokens, nodes, particle, after),
        _ => return None,
    };
    let Some(reply) = reply else {
        return Some(None);
    };
    match (kind, host) {
        (Particle::Suffix(suffix), Some(host)) => {
            let korean = previous_korean(&nodes[host]).unwrap_or_default().to_owned();
            attach(nodes, particle, host, format!("{korean}{suffix}"));
        }
        (Particle::Possessive, Some(host)) => {
            let korean = previous_korean(&nodes[host]).unwrap_or_default().to_owned();
            attach(nodes, particle, host, format!("{korean} 거"));
        }
        _ => {
            let vacated = PlanNodeKind::Layout(String::new());
            nodes[particle].rewrite(vacated, "idiom.nante", NodeTag::ParticleAttach);
            nodes[particle].effect = NodeEffect::Plain;
        }
    }
    Some(Some(reply))
}

fn te_request(
    tokens: &[Token],
    nodes: &mut [PlanNode],
    te: usize,
    after: &After,
) -> Option<Option<Reply>> {
    let verb = attachable_previous(nodes, te).filter(|&at| !nodes[at].is_unknown_word())?;
    if !last_token(tokens, &nodes[verb]).is_some_and(|token| token.is(pos::VERB)) {
        return None;
    }
    if !matches!(after, After::Quote | After::Ask | After::CommaQuote) {
        return Some(None);
    }
    let korean = previous_korean(&nodes[verb])?.trim_end().to_owned();
    let request = Stem::from_dictionary_form(&korean, PredKind::Action)?.attach_eu("라고");
    attach(nodes, te, verb, request);
    Some(Some(Reply::Blank))
}

fn clause_reply(tokens: &[Token], nodes: &[PlanNode], particle: usize, after: &After) -> Option<Reply> {
    let previous = previous_nonblank_node(nodes, particle)
        .filter(|&at| adjacent(nodes, at, particle))?;
    let clause = match nodes[previous].kind() {
        PlanNodeKind::Predicate(_) => true,
        PlanNodeKind::Nominal(chain) => chain.tail != NominalTail::None,
        PlanNodeKind::Word { .. } => {
            last_token(tokens, &nodes[previous]).is_some_and(|t| t.is(pos::VERB) || t.is(pos::ADJECTIVE))
        }
        _ => false,
    };
    if !clause {
        return None;
    }
    match after {
        After::End | After::Boundary | After::CommaQuote => Some(Reply::Word("라니")),
        After::Quote | After::Thought | After::Ask => Some(Reply::Word("라고")),
        _ => None,
    }
}

fn is_closing_mark(token: &Token) -> bool {
    token.surface.chars().next().is_some_and(|c| ")]}」』】〕〉》”’".contains(c))
}

fn is_long_mark(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| matches!(c, 'ー' | '〜' | '~'))
}

fn question_ahead(tokens: &[Token], index: usize) -> bool {
    for token in &tokens[index + 1..] {
        if is_mark_punctuation(token) {
            let text = token.surface.as_ref();
            if text.contains(QUESTION_MARKS) {
                return true;
            }
            if text.contains(['、', ',', '。', '!', '…']) {
                return false;
            }
        }
    }
    false
}

fn asks_after_comma(tokens: &[Token], index: usize) -> bool {
    let Some(comma) = next_token(tokens, index) else {
        return false;
    };
    if !(is_mark_punctuation(&tokens[comma]) && tokens[comma].surface.starts_with(COMMA_MARKS)) {
        return false;
    }
    let Some(verb) = next_token(tokens, comma) else {
        return false;
    };
    nante_ask_verb_content(&tokens[verb..]) && question_ahead(tokens, comma)
}

fn host_reply(tokens: &[Token], nodes: &[PlanNode], host: usize, after: &After, _ahead: &Ahead) -> Option<Reply> {
    let verbal = previous_korean(&nodes[host]).is_some_and(|korean| korean.ends_with('다'));
    let adverb = last_token(tokens, &nodes[host]).is_some_and(|token| token.is(pos::ADVERB));
    match after {
        After::End | After::Boundary | After::CommaQuote => {
            Some(if verbal { Reply::Josa("니", "니") } else { Reply::Josa("이라니", "라니") })
        }
        After::Ask if adverb => Some(Reply::Word("뭐라고")),
        After::Quote | After::Thought | After::Ask => {
            Some(if verbal { Reply::Josa("고", "고") } else { Reply::Josa("이라고", "라고") })
        }
        After::Noun { speech: true, .. } => {
            Some(if verbal { Reply::Josa("는", "는") } else { Reply::Josa("이라는", "라는") })
        }
        After::Joke(_) | After::Unknown => None,
        After::Noun { .. } | After::Adjective if verbal => Some(Reply::Josa("니", "니")),
        _ => Some(Reply::Word("따위")),
    }
}

const LINE_BREAK_MARKS: [&str; 3] = ["#N", "n", "N"];

fn mark_of(text: &str, placement: PunctPlacement) -> Option<Mark> {
    if placement == PunctPlacement::Plain && LINE_BREAK_MARKS.contains(&text) {
        return Some(Mark::Stop);
    }
    match text.chars().next_back()? {
        '、' | ',' => Some(Mark::Comma),
        '…' | '‥' | '⋯' | '.' | '・' | 'ー' | '―' | '─' | '—' | '~' | '〜' => {
            Some(Mark::Weak)
        }
        '。' | '!' | '?' | '☆' | '♀' | '♂' => Some(Mark::Stop),
        c if is_heart_or_note(c) => Some(Mark::Stop),
        _ => None,
    }
}

fn is_clause_node(node: &PlanNode) -> bool {
    match node.kind() {
        PlanNodeKind::Predicate(_) => true,
        PlanNodeKind::Nominal(chain) => chain.tail != NominalTail::None,
        _ => false,
    }
}

fn tail_bridge(tokens: &[Token], nodes: &[PlanNode], first: usize, second: usize) -> bool {
    let spans = (occupied_span(&nodes[first]), occupied_span(&nodes[second]));
    let (Some((_, end)), Some((start, _))) = spans else {
        return false;
    };
    let between = joined_surface(&tokens[end..start]);
    semantic_class::has(&between, SemClass::NanteTailBridgeText)
}

struct MarkSite {
    mark: Option<Mark>,
    question_mark: bool,
    long_host: bool,
    exclam_host: bool,
    prev_char: Option<char>,
}

enum MarkRead {
    Reply(Option<Reply>),
    Site(MarkSite),
}

struct ReplyFacts {
    text_before: bool,
    site: MarkSite,
    laugh: bool,
    interjection: bool,
    time_word: bool,
    clause_before: bool,
}

fn adjacent_clause_reply(after: &After, ahead: &Ahead) -> Option<Reply> {
    match after {
        After::End | After::Boundary | After::CommaQuote => Some(Reply::Word("라니")),
        After::Ask => Some(Reply::Word("뭐라고")),
        After::Quote | After::Thought => Some(Reply::Word("라고")),
        After::Verb if !ahead.question => Some(Reply::Word("라고")),
        _ => None,
    }
}

fn read_previous_mark(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
    after: &After,
    ahead: &Ahead,
) -> MarkRead {
    let mut site = MarkSite {
        mark: None,
        question_mark: false,
        long_host: false,
        exclam_host: false,
        prev_char: None,
    };
    let Some(at) = previous_nonblank_node(nodes, index) else {
        return MarkRead::Site(site);
    };
    match nodes[at].kind() {
        PlanNodeKind::Punctuation { text, opening: false, placement } => {
            site.question_mark = text.contains(QUESTION_MARKS);
            site.prev_char = text.chars().next_back();
            site.long_host = *placement == PunctPlacement::Plain
                && is_long_mark(text)
                && previous_nonblank_node(nodes, at).is_some_and(|host| {
                    adjacent(nodes, host, at) && host_ok(tokens, nodes, host)
                });
            let pictograph_stop = || {
                occupied_span(&nodes[at])
                    .is_some_and(|(_, end)| feeling_mark_ends_at(tokens, end))
                    .then_some(Mark::Stop)
            };
            let Some(mark) = mark_of(text, *placement).or_else(pictograph_stop) else {
                return MarkRead::Reply(None);
            };
            site.mark = Some(mark);
        }
        PlanNodeKind::Punctuation { opening: true, .. } => {}
        _ if is_clause_node(&nodes[at]) && at + 1 == index && adjacent(nodes, at, index) => {
            return MarkRead::Reply(adjacent_clause_reply(after, ahead));
        }
        PlanNodeKind::Word { .. } | PlanNodeKind::Nominal(_)
            if (adjacent(nodes, at, index)
                && last_token(tokens, &nodes[at]).is_some_and(exclamatory))
                || tail_bridge(tokens, nodes, at, index) =>
        {
            site.exclam_host = true;
            site.mark = Some(Mark::Stop);
        }
        _ => return MarkRead::Reply(None),
    }
    MarkRead::Site(site)
}

fn long_host_reply(after: &After) -> Option<Reply> {
    match after {
        After::Quote | After::Thought | After::Ask | After::CommaQuote => {
            Some(Reply::Josa("라고", "라고"))
        }
        After::Joke(_) => None,
        _ => Some(Reply::Josa("라니", "라니")),
    }
}

fn reply_facts(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
    site: MarkSite,
) -> Option<ReplyFacts> {
    let text_before = nodes[..index]
        .iter()
        .any(|node| !node.kind().is_blank_or_punct());
    let word_before = (0..index).rev().find(|&at| {
        !nodes[at].kind().is_blank()
            && !matches!(
                nodes[at].kind(),
                PlanNodeKind::Punctuation { .. } | PlanNodeKind::KanaTail(_)
            )
    });
    if site.mark.is_some() && word_before.is_some_and(|at| nodes[at].tag().is_stutter()) {
        return None;
    }
    let before_token = word_before.and_then(|at| last_token(tokens, &nodes[at]));
    let before_surface = word_before
        .and_then(|at| occupied_span(&nodes[at]))
        .map(|(start, end)| joined_surface(&tokens[start..end]))
        .unwrap_or_default();
    let laugh = before_surface.chars().all(|c| "あふへはひほっッぁー".contains(c))
        && before_surface.chars().filter(|c| "ふへはひほ".contains(*c)).count() >= 2;
    let interjection = (2..=4).contains(&before_surface.chars().count())
        && before_surface.chars().all(|c| "あぁぃいうぅえぇおぉんっッはふくひ".contains(c));
    Some(ReplyFacts {
        text_before,
        site,
        laugh,
        interjection,
        time_word: before_token.is_some_and(is_nante_time_word),
        clause_before: word_before.is_some_and(|at| is_clause_node(&nodes[at])),
    })
}

fn boundary_reply(facts: &ReplyFacts, after: &After, ahead: &Ahead) -> Option<Reply> {
    let Some(mark) = facts.site.mark else {
        return (matches!(after, After::Boundary) && ahead.more).then_some(Reply::Word("이런"));
    };
    if facts.site.question_mark || facts.time_word || ahead.asks_after_comma {
        return Some(Reply::Word("뭐라고"));
    }
    if facts.interjection && ahead.more {
        return Some(Reply::Word("이 얼마나"));
    }
    Some(if mark == Mark::Weak { Reply::Josa("라니", "라니") } else { Reply::Word("라니") })
}

fn mark_reply(
    tokens: &[Token],
    nodes: &[PlanNode],
    index: usize,
    after: &After,
    elongated: bool,
    ahead: &Ahead,
) -> Option<Reply> {
    let site = match read_previous_mark(tokens, nodes, index, after, ahead) {
        MarkRead::Reply(reply) => return reply,
        MarkRead::Site(site) => site,
    };
    if site.long_host {
        return long_host_reply(after);
    }
    let facts = reply_facts(tokens, nodes, index, site)?;
    let (mark, text_before) = (facts.site.mark, facts.text_before);
    let weak = mark == Some(Mark::Weak);
    let joke = || Some(Reply::Word(if text_before { "라는 건 농담이야" } else { "농담이야" }));
    match after {
        After::Joke(_) => joke(),
        After::End | After::Boundary | After::CommaQuote if elongated || (facts.laugh && text_before) => {
            joke()
        }
        _ if elongated => None,
        After::Ask if mark != Some(Mark::Comma) => Some(Reply::Word("뭐라고")),
        After::End | After::Boundary | After::CommaQuote => boundary_reply(&facts, after, ahead),
        After::Quote | After::Thought if text_before => Some(if weak {
            Reply::Josa("라고", "라고")
        } else {
            Reply::Word("라고")
        }),
        After::Noun { speech: true, .. } => Some(if weak {
            Reply::Josa("라는", "라는")
        } else {
            Reply::Word("라는")
        }),
        After::Noun { adverbial: true, .. } if !facts.site.exclam_host => None,
        After::Noun { .. } if mark != Some(Mark::Comma) => {
            Some(Reply::Word(if ahead.question { "무슨" } else { "이 무슨" }))
        }
        After::Adjective
            if mark.is_none() || mark == Some(Mark::Stop) || facts.interjection || !facts.clause_before =>
        {
            Some(Reply::Word("어쩜 이렇게"))
        }
        After::How if text_before && mark.is_some() => Some(Reply::Word("같은 건")),
        After::Verb
            if text_before
                && !facts.site.exclam_host
                && !facts.site.question_mark
                && facts.site.prev_char.is_some_and(|c| "。!…‥.―─—".contains(c)) =>
        {
            Some(if weak { Reply::Josa("라고", "라고") } else { Reply::Word("라고") })
        }
        _ => None,
    }
}
