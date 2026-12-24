use crate::ja_form::{CForm, FormVariant, JaForm};
use crate::semantic_class::{self, SemClass};
use crate::token::{CopulaForm, Token, pos};
use crate::transfer::normalize::NormalizedToken;

const EXCESS_SUFFIX: &str = "過ぎ";
const FUSED_COPULA: &str = "じゃ";
const TOPIC_CONTRACTION: &str = "ちゃ";
const LONGEST_TAIL: usize = 3;

struct Reading {
    consumed: usize,
    pieces: Vec<Token>,
    harsh: bool,
}

pub fn read_verb_excess(tokens: &[NormalizedToken]) -> Option<Vec<NormalizedToken>> {
    if !tokens.iter().any(|token| is_bare_excess(&token.token)) {
        return None;
    }
    let mut result: Vec<NormalizedToken> = Vec::with_capacity(tokens.len() + 2);
    let mut at = 0;
    while at < tokens.len() {
        let reading = excess_verb_reading(tokens, at).or_else(|| excess_before_noun(tokens, at));
        let split = reading.and_then(|reading| {
            let pieces = split_run(&tokens[at..at + reading.consumed], reading.pieces)?;
            Some((reading.consumed, reading.harsh, pieces))
        });
        match split {
            Some((consumed, harsh, pieces)) => {
                if let Some(host) = result.last_mut().filter(|_| harsh) {
                    read_as_harsh(&mut host.token);
                }
                result.extend(pieces);
                at += consumed;
            }
            None => {
                result.push(tokens[at].clone());
                at += 1;
            }
        }
    }
    Some(result)
}

fn is_excess_suffix(token: &Token) -> bool {
    token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, EXCESS_SUFFIX)
}

fn is_bare_excess(token: &Token) -> bool {
    is_excess_suffix(token) || (token.is_sugi_aux_verb() && token.form.is_stem_continuative())
}

fn excess_before_noun(tokens: &[NormalizedToken], at: usize) -> Option<Reading> {
    let host = &tokens[at.checked_sub(1)?].token;
    let noun = &tokens.get(at + 1)?.token;
    let names_a_matter = noun.is(pos::NOUN_SURU_CAPABLE) || noun.is(pos::NOUN_COMMON_GENERAL);
    if !is_bare_excess(&tokens[at].token) || !names_a_matter || !(is_verb_host(host) || host.is(pos::ADJECTIVE)) {
        return None;
    }
    Some(Reading { consumed: 1, pieces: vec![excess_verb(CForm::ADNOMINAL_GENERAL), nominalizer()], harsh: false })
}

fn is_verb_host(token: &Token) -> bool {
    token.is(pos::VERB) && token.form.is_stem_continuative()
}

fn excess_verb_reading(tokens: &[NormalizedToken], at: usize) -> Option<Reading> {
    if !is_excess_suffix(&tokens[at].token) || !is_verb_host(&tokens[at.checked_sub(1)?].token) {
        return None;
    }
    if names_overreach(tokens, at - 1) {
        return None;
    }
    let excess = Excess {
        following: &tokens[at + 1..],
        finished: names_finished_deed(tokens, at - 1) && !is_habitual(tokens, at - 1),
        harsh: names_harsh_words(tokens, at - 1),
    };
    let Some(next) = excess.token(0) else {
        return Some(excess.ending(1, CForm::TERMINAL_GENERAL));
    };
    if next.surface.as_ref() == TOPIC_CONTRACTION {
        return Some(excess.condition(2));
    }
    if next.is_da_or_desu_aux() {
        return excess.before_copula(next);
    }
    let maybe = next.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        && excess.token(1).is_some_and(|after| after.is_surface(pos::BINDING_PARTICLE, "も"));
    if maybe {
        return Some(excess.nominalized(1));
    }
    let ends_clause = next.is(pos::FINAL_PARTICLE)
        || next.is(pos::SUPPLEMENTARY_SYMBOL)
        || closes_a_finite_clause(next)
        || next.is_surface(pos::ADVERBIAL_PARTICLE, "か")
        || next.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        || next.is_lemma(pos::AUX_VERB, "らしい");
    ends_clause.then(|| excess.ending(1, CForm::TERMINAL_GENERAL))
}

struct Excess<'a> {
    following: &'a [NormalizedToken],
    finished: bool,
    harsh: bool,
}

impl Excess<'_> {
    fn token(&self, at: usize) -> Option<&Token> {
        self.following.get(at).map(|token| &token.token)
    }

    fn closes_at(&self, at: usize) -> bool {
        self.token(at).is_none_or(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
    }

    fn before_copula(&self, copula: &Token) -> Option<Reading> {
        let polite = copula.is_copula(CopulaForm::Polite);
        match copula.form.function {
            JaForm::Terminal if polite && self.closes_at(1) && !self.finished => Some(self.nominalized(1)),
            JaForm::Terminal if polite => Some(self.ending(1, CForm::TERMINAL_GENERAL)),
            JaForm::Terminal if self.is_a_thought() => Some(self.nominalized(1)),
            JaForm::Terminal if self.token(1).is_some_and(is_musing_particle) => {
                let mut reading = self.ending(2, CForm::TERMINAL_GENERAL);
                reading.consumed += 1;
                reading.pieces.push(musing_particle());
                Some(reading)
            }
            JaForm::Terminal => Some(self.ending(2, CForm::TERMINAL_GENERAL)),
            JaForm::Adnominal => Some(self.ending(2, CForm::ADNOMINAL_GENERAL)),
            JaForm::Volitional if copula.surface.ends_with('う') => Some(self.nominalized(1)),
            JaForm::Volitional | JaForm::Conditional => Some(self.ending(1, CForm::TERMINAL_GENERAL)),
            JaForm::Continuative if copula.form == CForm::CONTINUATIVE_SOKUONBIN => {
                Some(self.reading(2, vec![excess_verb(CForm::CONTINUATIVE_GENERAL)]))
            }
            JaForm::Continuative if polite => Some(self.reading(
                2,
                vec![excess_verb(CForm::CONTINUATIVE_GENERAL), polite_auxiliary(CForm::CONTINUATIVE_GENERAL)],
            )),
            JaForm::Continuative if copula.surface.as_ref() == FUSED_COPULA => self.before_denial(),
            JaForm::Continuative if copula.surface.as_ref() == "で" && self.topic_denies() => {
                (!self.harsh || self.asks()).then(|| self.nominalized(1))
            }
            JaForm::Continuative
                if copula.surface.as_ref() == "で"
                    && self.token(1).is_some_and(|topic| topic.is_surface(pos::BINDING_PARTICLE, "は")) =>
            {
                Some(self.condition(3))
            }
            _ => None,
        }
    }

    fn before_denial(&self) -> Option<Reading> {
        if !self.token(1).is_some_and(Token::has_nai_or_aru_lemma) {
            if self.token(1).is_none_or(|next| next.is(pos::FINAL_PARTICLE) || is_full_stop(next)) {
                return Some(self.ending(2, CForm::TERMINAL_GENERAL));
            }
            let goes_on = self.token(1).is_some_and(|next| next.is(pos::COMMA) || !next.is(pos::SUPPLEMENTARY_SYMBOL));
            return goes_on.then(|| self.condition(2));
        }
        let states_denial = self.token(1).is_some_and(|nai| nai.is_nai_adjective() && nai.form.is(JaForm::Terminal))
            && self.closes_at(2)
            && !self.token(2).is_some_and(Token::is_question_mark);
        let tells_the_listener = self.token(2).is_some_and(|after| after.is(pos::FINAL_PARTICLE));
        if tells_the_listener && !self.asks() {
            return Some(self.denied_state());
        }
        if self.harsh && !self.asks() {
            return None;
        }
        if states_denial {
            return Some(self.ending(1, CForm::TERMINAL_GENERAL));
        }
        if !self.finished {
            return Some(self.nominalized(1));
        }
        let mut reading = self.nominalized(2);
        reading.pieces.push(fused_copula());
        Some(reading)
    }

    fn denied_state(&self) -> Reading {
        let pieces = vec![
            excess_verb(CForm::CONTINUATIVE_GENERAL),
            past_auxiliary(CForm::ADNOMINAL_GENERAL),
            nominalizer(),
            fused_copula(),
        ];
        Reading { consumed: 2, pieces, harsh: false }
    }

    fn topic_denies(&self) -> bool {
        self.token(1).is_some_and(|topic| topic.is_surface(pos::BINDING_PARTICLE, "は"))
            && (self.closes_at(2) || self.token(2).is_some_and(|nai| nai.has_nai_or_aru_lemma()))
    }

    fn asks(&self) -> bool {
        self.following
            .iter()
            .map(|token| &token.token)
            .find(|token| token.is(pos::SUPPLEMENTARY_SYMBOL))
            .is_some_and(Token::is_question_mark)
    }

    fn is_a_thought(&self) -> bool {
        self.token(1).is_some_and(|to| to.is_surface(pos::CASE_PARTICLE, "と"))
            && self.token(2).is_some_and(|thinks| thinks.is(pos::VERB) && thinks.lemma_base() == "思う")
    }

    fn condition(&self, consumed: usize) -> Reading {
        self.reading(consumed, vec![excess_verb(CForm::CONDITIONAL_GENERAL), condition_particle()])
    }

    fn ending(&self, consumed: usize, form: CForm) -> Reading {
        let pieces = if self.finished {
            vec![excess_verb(CForm::CONTINUATIVE_GENERAL), past_auxiliary(form)]
        } else {
            vec![excess_verb(form)]
        };
        self.reading(consumed, pieces)
    }

    fn nominalized(&self, consumed: usize) -> Reading {
        let mut reading = self.ending(consumed, CForm::ADNOMINAL_GENERAL);
        reading.pieces.push(nominalizer());
        reading
    }

    fn reading(&self, consumed: usize, pieces: Vec<Token>) -> Reading {
        Reading { consumed, pieces, harsh: self.harsh }
    }
}

fn closes_a_finite_clause(token: &Token) -> bool {
    token.is(pos::CONJUNCTIVE_PARTICLE) && !matches!(token.lemma_base(), "て" | "ば" | TOPIC_CONTRACTION)
}

fn is_full_stop(token: &Token) -> bool {
    matches!(token.surface.as_ref(), "。" | "！" | "!")
}

fn is_musing_particle(token: &Token) -> bool {
    token.is(pos::FINAL_PARTICLE) && token.lemma_base() == "な"
}

fn clause_before(tokens: &[NormalizedToken], host: usize) -> impl Iterator<Item = &Token> {
    tokens[..host]
        .iter()
        .rev()
        .map(|token| &token.token)
        .take_while(|token| !token.is(pos::SUPPLEMENTARY_SYMBOL) && !token.is(pos::CONJUNCTIVE_PARTICLE))
}

fn names_harsh_words(tokens: &[NormalizedToken], host: usize) -> bool {
    semantic_class::has_untagged(&tokens[host].token.lemma, SemClass::HarshExcessDeed)
        && !clause_before(tokens, host)
            .take_while(|token| !token.is_surface(pos::BINDING_PARTICLE, "は"))
            .any(|token| token.is_surface(pos::CASE_PARTICLE, "を"))
        && clause_before(tokens, host)
            .next()
            .is_none_or(|before| !before.is(pos::NOUN) && !before.is_surface(pos::CASE_PARTICLE, "の"))
}

fn is_habitual(tokens: &[NormalizedToken], host: usize) -> bool {
    clause_before(tokens, host).any(|token| {
        semantic_class::has_untagged(&token.lemma, SemClass::HabitualSetting)
            || semantic_class::has_untagged(&token.lemma, SemClass::HabitAdverb)
    })
}

fn names_overreach(tokens: &[NormalizedToken], host: usize) -> bool {
    let verb = &tokens[host].token;
    verb.lemma.as_ref() == "行く"
        && verb.surface.as_ref() == "行き"
        && !clause_before(tokens, host).any(|token| {
            token.is(pos::ADJECTIVE)
                || token.is(pos::CASE_PARTICLE)
                    && matches!(token.surface.as_ref(), "に" | "へ" | "まで" | "で")
        })
}

fn names_finished_deed(tokens: &[NormalizedToken], host: usize) -> bool {
    let verb = &tokens[host].token;
    let deed = match host.checked_sub(1).map(|before| &tokens[before].token) {
        Some(noun) if verb.lemma.as_ref() == "為る" && noun.is(pos::NOUN) => noun,
        _ => verb,
    };
    semantic_class::has_untagged(&deed.lemma, SemClass::FinishedExcessDeed)
}

fn split_run(run: &[NormalizedToken], pieces: Vec<Token>) -> Option<Vec<NormalizedToken>> {
    let touching = run.windows(2).all(|pair| pair[0].source_range.end == pair[1].source_range.start);
    let surface: String = run.iter().map(|token| token.token.surface.as_ref()).collect();
    let whole = run.first()?.source_range.start..run.last()?.source_range.end;
    let first_len = (surface.chars().count() + 1).checked_sub(pieces.len()).filter(|&len| len > 0)?;
    if !touching || surface.len() != whole.len() {
        return None;
    }
    let cuts: Vec<usize> = std::iter::once(0)
        .chain(surface.char_indices().map(|(offset, _)| offset).skip(first_len))
        .chain(std::iter::once(surface.len()))
        .collect();
    let split = pieces.into_iter().zip(cuts.windows(2)).map(|(mut piece, cut)| {
        piece.surface = surface[cut[0]..cut[1]].into();
        NormalizedToken { token: piece, source_range: whole.start + cut[0]..whole.start + cut[1] }
    });
    Some(split.collect())
}

pub fn spell_excess_tail(tokens: &mut [Token]) {
    for at in 1..tokens.len() {
        let hosted = is_verb_host(&tokens[at - 1]) || tokens[at - 1].is(pos::ADJECTIVE);
        if !hosted || !tokens[at].is_sugi_aux_verb() {
            continue;
        }
        let verb = &mut tokens[at];
        if verb.form.is_stem_continuative() && !verb.surface.ends_with(['ぎ', 'ギ']) {
            verb.surface = "すぎ".into();
        } else if verb.form.is_dictionary_form() && !verb.surface.ends_with(['る', 'ル']) {
            verb.surface = "すぎる".into();
        } else if verb.form == CForm::CONDITIONAL_GENERAL && !verb.surface.ends_with(['れ', 'レ']) {
            verb.surface = "すぎれ".into();
        }
        for tail in tokens.iter_mut().skip(at + 1).take(LONGEST_TAIL) {
            match tail.orth_base.as_ref() {
                "た" if tail.is_ta_aux() => tail.surface = "た".into(),
                "ん" => tail.surface = "ん".into(),
                "じゃ" => tail.surface = FUSED_COPULA.into(),
                "ば" => tail.surface = "ば".into(),
                "なあ" => tail.surface = "なあ".into(),
                "ます" if tail.is_masu() && tail.form.is_stem_continuative() => tail.surface = "まし".into(),
                _ => break,
            }
        }
    }
}

fn read_as_harsh(host: &mut Token) {
    host.lemma = "酷い".into();
    host.pos = pos!("形容詞-一般");
    host.conjugation_type = ctype!("形容詞");
    host.form = CForm::new(JaForm::Stem, FormVariant::General);
    host.kana = "ヒド".into();
    host.lemma_kana = "ヒドイ".into();
    host.pron = "ヒド".into();
    host.orth_base = "ひどい".into();
}

fn excess_verb(form: CForm) -> Token {
    let kana = if form == CForm::CONTINUATIVE_GENERAL { "スギ" } else { "スギル" };
    Token {
        lemma: "過ぎる".into(),
        pos: pos!("動詞-非自立可能"),
        conjugation_type: ctype!("上一段-ガ行"),
        form,
        kana: kana.into(),
        lemma_kana: "スギル".into(),
        pron: kana.into(),
        goshu: "和",
        orth_base: "すぎる".into(),
        ..Token::default()
    }
}

fn polite_auxiliary(form: CForm) -> Token {
    let kana = if form == CForm::CONTINUATIVE_GENERAL { "マシ" } else { "マス" };
    Token {
        lemma: "ます".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-マス"),
        form,
        kana: kana.into(),
        lemma_kana: "マス".into(),
        pron: kana.into(),
        goshu: "和",
        orth_base: "ます".into(),
        ..Token::default()
    }
}

fn past_auxiliary(form: CForm) -> Token {
    Token {
        lemma: "た".into(),
        pos: pos!("助動詞"),
        conjugation_type: ctype!("助動詞-タ"),
        form,
        kana: "タ".into(),
        lemma_kana: "タ".into(),
        pron: "タ".into(),
        goshu: "和",
        orth_base: "た".into(),
        ..Token::default()
    }
}

fn nominalizer() -> Token {
    particle("の", "ん", "ン", pos!("助詞-準体助詞"))
}

fn condition_particle() -> Token {
    particle("ば", "ば", "バ", pos!("助詞-接続助詞"))
}

fn musing_particle() -> Token {
    particle("な", "なあ", "ナー", pos!("助詞-終助詞"))
}

fn fused_copula() -> Token {
    Token {
        conjugation_type: ctype!("助動詞-ダ"),
        form: CForm::CONTINUATIVE_FUSION,
        ..particle("だ", FUSED_COPULA, "ジャ", pos!("助動詞"))
    }
}

fn particle(lemma: &str, spelling: &str, kana: &str, pos: crate::token::Pos) -> Token {
    Token {
        lemma: lemma.into(),
        pos,
        kana: kana.into(),
        lemma_kana: kana.into(),
        pron: kana.into(),
        goshu: "和",
        orth_base: spelling.into(),
        ..Token::default()
    }
}
