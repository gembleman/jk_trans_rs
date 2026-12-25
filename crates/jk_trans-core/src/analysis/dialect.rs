use crate::semantic_class::{self, SemClass};
use crate::token::{Token, pos};
use crate::transfer::normalize::{NormalizedDocument, NormalizedToken};
use crate::ja_form::JaForm;
use std::borrow::Cow;

use crate::mecab::{CostedDocument, MecabAnalyzer, MecabError};
use crate::rewrite::{RewriteLog, Splice};

use super::char_view::CharView;
use jk_trans_rules_ir::char_class::is_feeling_mark;

use super::line_analyzer::LineAnalyzer;
use super::analysis_or_known;

const DIALECT_AFTER: &str = "。、!?…‥.,―─〜~」』)】 \u{3000}\n";
fn is_dialect_after(character: char) -> bool {
    DIALECT_AFTER.contains(character) || is_feeling_mark(character)
}

const NEN_PARTICLE_AFTER: &str = "なよわぞしとか";
const NEN_CLAUSE_AFTER: &[&str] = &["けど", "けれど", "けども", "から", "さかい", "って"];

const NOU_PREV: &str = "よぞねだたるいうくすんぬ";
const WAI_PREV: &str = "いたるだくすうん";
const BAI_PREV: &str = "いたるだくすうんぬ";
const NEN_PREV: &str = "るいくすうつぬぶむぐたんやだ";
const BE_PREV: &str = "るくうつぐいぇ";
const HEN: &str = "へん";
const HEN_TAIL_HEAD: &str = "わねでのやしけかよてさぞもまとみらっ";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DialectReach {
    Narrow,
    Wide,
}

#[derive(Clone, Copy)]
enum DialectHost {
    Nominal,
    Predicate,
    KaAdjective,
    Adjective,
    SmallTsuTo,
    Assimilated,
}

pub struct DialectSpan {
    start: usize,
    end: usize,
    to: String,
    host: Option<(usize, DialectHost)>,
}

impl DialectSpan {
    fn is_small_tsu_to(&self) -> bool {
        matches!(self.host, Some((_, DialectHost::SmallTsuTo)))
    }
}

struct BaiTail {
    end: usize,
    yo: &'static str,
    plain: bool,
}

struct DialectCursor {
    index: usize,
    next: Option<char>,
    prev: Option<char>,
    prev2: Option<char>,
}

impl DialectCursor {
    fn prev_in(&self, set: &str) -> bool {
        self.prev.is_some_and(|p| set.contains(p))
    }
}

struct DialectScan<'t> {
    view: CharView<'t>,
    wide: bool,
}

impl<'t> DialectScan<'t> {
    fn new(text: &'t str, reach: DialectReach) -> Self {
        Self { view: CharView::new(text), wide: reach == DialectReach::Wide }
    }

    fn cursor(&self, index: usize) -> DialectCursor {
        DialectCursor {
            index,
            next: self.view.char_at(index + 1),
            prev: index.checked_sub(1).and_then(|at| self.view.char_at(at)),
            prev2: index.checked_sub(2).and_then(|at| self.view.char_at(at)),
        }
    }

    fn span(
        &self,
        from: usize,
        to_index: usize,
        to: String,
        host: Option<(usize, DialectHost)>,
    ) -> DialectSpan {
        DialectSpan { start: self.view.byte_at(from), end: self.view.byte_at(to_index), to, host }
    }

    fn host_at(&self, index: usize, kind: DialectHost) -> Option<(usize, DialectHost)> {
        Some((self.view.byte_at(index), kind))
    }

    fn ends_sentence(&self, index: usize) -> bool {
        self.view.char_at(index).is_none_or(is_dialect_after)
    }

    fn nen_particle(&self, index: usize) -> bool {
        self.view.char_at(index).is_some_and(|c| NEN_PARTICLE_AFTER.contains(c))
    }

    fn nen_follows(&self, index: usize) -> bool {
        let rest = self.view.slice(index, self.view.len());
        self.ends_sentence(index)
            || (self.nen_particle(index)
                && (self.ends_sentence(index + 1) || self.nen_particle(index + 1)))
            || NEN_CLAUSE_AFTER.iter().any(|word| rest.starts_with(word))
    }

    fn bai_tail(&self, index: usize) -> Option<BaiTail> {
        let mut at = index + 1;
        let long = matches!(self.view.char_at(at), Some('ー' | 'ぁ'));
        if long {
            at += 1;
        }
        if self.view.char_at(at) != Some('い') {
            return None;
        }
        at += 1;
        let small = self.view.char_at(at) == Some('っ');
        if small {
            at += 1;
        }
        let yo = match (long, small) {
            (false, false) => "よ",
            (true, false) => "よー",
            (false, true) => "よっ",
            (true, true) => "よーっ",
        };
        let plain = !long && !small && self.ends_sentence(at);
        let before_ne = self.view.char_at(at) == Some('ね') && self.ends_sentence(at + 1);
        (plain || self.ends_sentence(at) || before_ne).then_some(BaiTail { end: at, yo, plain })
    }

    fn candidates(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        match self.view.char_at(at.index) {
            Some('の') => self.cand_nou(at),
            Some('わ') => self.cand_wai(at),
            Some('ば') => self.cand_bai(at),
            Some('け') => self.cand_ken(at),
            Some('ね') => self.cand_nen(at),
            Some('ッ') => self.cand_tsu_to(at),
            Some('べ') => self.cand_be(at),
            Some('な') => self.cand_nan(at),
            _ => Vec::new(),
        }
    }

    fn cand_nou(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        if matches!(at.next, Some('う' | 'ぅ')) && at.prev_in(NOU_PREV) && self.ends_sentence(index + 2) {
            return vec![self.span(index, index + 2, "なあ".into(), None)];
        }
        Vec::new()
    }

    fn cand_wai(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        let after_oi = at.prev == Some('い') && matches!(at.prev2, Some('お' | 'ご' | 'い'));
        if at.next == Some('い') && at.prev_in(WAI_PREV) && self.ends_sentence(index + 2) && !after_oi {
            return vec![self.span(index, index + 2, "わ".into(), None)];
        }
        Vec::new()
    }

    fn cand_bai(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        if !matches!(at.next, Some('い' | 'ー' | 'ぁ')) {
            return Vec::new();
        }
        let Some(tail) = self.bai_tail(at.index) else {
            return Vec::new();
        };
        if at.prev_in(BAI_PREV) {
            self.bai_after_predicate(at, &tail)
        } else if self.wide {
            self.bai_wide(at, &tail)
        } else {
            Vec::new()
        }
    }

    fn bai_after_predicate(&self, at: &DialectCursor, tail: &BaiTail) -> Vec<DialectSpan> {
        let kanpai = at.prev == Some('ん') && at.prev2 == Some('か');
        let after_bai = at.prev == Some('い') && at.prev2 == Some('ば');
        if !after_bai && !kanpai && (self.wide || tail.plain) {
            return vec![self.span(at.index, tail.end, tail.yo.into(), None)];
        }
        Vec::new()
    }

    fn bai_wide(&self, at: &DialectCursor, tail: &BaiTail) -> Vec<DialectSpan> {
        let index = at.index;
        let end = tail.end;
        let yo = tail.yo;
        let nominal = self.host_at(index, DialectHost::Nominal);
        if at.prev == Some('か') {
            vec![
                self.span(index - 1, end, format!("い{yo}"), self.host_at(index, DialectHost::KaAdjective)),
                self.span(index, end, format!("だ{yo}"), nominal),
            ]
        } else if at.prev == Some('と') {
            vec![
                self.span(index - 1, end, format!("の{yo}"), self.host_at(index - 1, DialectHost::Predicate)),
                self.span(index, end, format!("だ{yo}"), nominal),
            ]
        } else if matches!(at.prev, Some('て' | 'で')) {
            vec![self.span(index, end, String::new(), self.host_at(index - 1, DialectHost::Predicate))]
        } else if index > 0 {
            vec![
                self.span(index, end, format!("だ{yo}"), nominal),
                self.span(index, end, yo.into(), self.host_at(index, DialectHost::Adjective)),
            ]
        } else {
            Vec::new()
        }
    }

    fn cand_ken(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        let guarded = matches!(self.view.char_at(index + 3), Some('う' | 'ー' | 'ぉ'));
        if at.next == Some('ん') && self.view.char_at(index + 2) == Some('ど') && !guarded {
            return vec![self.span(index, index + 3, "けど".into(), None)];
        }
        Vec::new()
    }

    fn nen_allowed(&self, at: &DialectCursor) -> bool {
        let index = at.index;
        at.prev_in(NEN_PREV)
            && self.nen_follows(index + 2)
            && !(at.prev == Some('ん') && matches!(at.prev2, Some('ざ' | 'ー' | 'ね')))
            && !(at.prev == Some('く') && at.prev2 == Some('ゃ'))
            && !semantic_class::ends_with_class(
                self.view.slice(0, index),
                SemClass::NumeralReadingBeforeNen,
            )
    }

    fn cand_nen(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        if at.next != Some('ん') || !self.nen_allowed(at) {
            return Vec::new();
        }
        if at.prev == Some('ん') && !self.ends_sentence(index + 2) {
            let host = self.host_at(index, DialectHost::Assimilated);
            vec![self.span(index - 1, index + 2, "るのだ".into(), host)]
        } else {
            vec![self.span(index, index + 2, "のだ".into(), None)]
        }
    }

    fn cand_tsu_to(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        let wide_host = self.wide
            && at.prev.is_some_and(|p| matches!(p, 'ァ'..='ヺ' | 'ー' | '〜' | '~'))
            && at.prev2.is_some_and(|p| matches!(p, 'ァ'..='ヺ' | 'ー'));
        if at.next == Some('て') && wide_host {
            let host = self.host_at(index, DialectHost::SmallTsuTo);
            return vec![self.span(index, index + 2, "ッと".into(), host)];
        }
        Vec::new()
    }

    fn cand_be(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        let after_shiru = at.prev == Some('る') && at.prev2 == Some('し');
        if !at.prev_in(BE_PREV) || after_shiru {
            return Vec::new();
        }
        if self.ends_sentence(index + 1) {
            vec![self.span(index, index + 1, "だろう".into(), None)]
        } else if at.next == Some('さ') && self.ends_sentence(index + 2) {
            vec![self.span(index, index + 2, "だろう".into(), None)]
        } else {
            Vec::new()
        }
    }

    fn cand_nan(&self, at: &DialectCursor) -> Vec<DialectSpan> {
        let index = at.index;
        if at.next == Some('ん')
            && index > 0
            && matches!(self.view.char_at(index + 2), Some('?' | '!'))
        {
            let host = self.host_at(index, DialectHost::Nominal);
            return vec![self.span(index + 1, index + 2, "の".into(), host)];
        }
        Vec::new()
    }
}

pub fn dialect_spans(text: &str, reach: DialectReach) -> Vec<DialectSpan> {
    let scan = DialectScan::new(text, reach);
    let mut spans: Vec<DialectSpan> = Vec::new();
    for index in 0..scan.view.len() {
        let last_end = spans.last().map_or(0, |span| span.end);
        if scan.view.byte_at(index) < last_end {
            continue;
        }
        spans.extend(scan.candidates(&scan.cursor(index)));
    }
    spans
}

fn token_ending_at(document: &NormalizedDocument, end: usize) -> Option<&NormalizedToken> {
    document.tokens.iter().rev().find(|normalized| normalized.source_range.end == end)
}

fn trial_small_tsu_to(
    analyzer: &MecabAnalyzer,
    text: &str,
    spans: &[DialectSpan],
) -> Result<Option<NormalizedDocument>, MecabError> {
    if !spans.iter().any(DialectSpan::is_small_tsu_to) {
        return Ok(None);
    }
    let splices: Vec<Splice<'_>> = spans
        .iter()
        .filter(|span| span.is_small_tsu_to())
        .map(|span| Splice { start: span.start, end: span.end, with: &span.to })
        .collect();
    LineAnalyzer::new(analyzer)
        .candidate_document(text, &splices, &[])
        .map(|(_, document)| Some(document))
}

fn follows_verb_te(document: &NormalizedDocument, at: usize) -> bool {
    token_ending_at(document, at).is_some_and(|te| {
        matches!(te.token.surface.as_ref(), "て" | "で")
            && (te.token.is(pos::AUX_VERB) || te.token.is(pos::PARTICLE))
    }) && token_ending_at(document, at - 'て'.len_utf8())
        .is_some_and(|verb| verb.token.is(pos::VERB))
}

fn te_negation_at(document: &NormalizedDocument, at: usize, negation_head: char) -> bool {
    follows_verb_te(document, at)
        && document.tokens.iter().any(|t| {
            t.source_range.start == at
                && t.token.is(pos::AUX_VERB)
                && t.token.surface.starts_with(negation_head)
        })
}

fn is_hen_word_at(document: &NormalizedDocument, at: usize) -> bool {
    document.tokens.iter().any(|t| {
        t.source_range.start == at
            && t.token.surface.as_ref() == HEN
            && (t.token.is(pos::NOUN) || t.token.is(pos::ADJECTIVAL_NOUN))
    })
}

fn fall_back_negated_assimilation(document: &NormalizedDocument, spans: &mut [DialectSpan]) {
    for span in spans.iter_mut() {
        if let Some((host_end, DialectHost::Assimilated)) = span.host {
            let negation = token_ending_at(document, host_end).is_some_and(|host| {
                host.token.is(pos::AUX_VERB) && host.token.surface.ends_with('ん')
            });
            if negation {
                span.start += 'ん'.len_utf8();
                span.to = "のだ".into();
                span.host = None;
            }
        }
    }
}

fn small_tsu_to_confirmed(trial: Option<&NormalizedDocument>, host_end: usize) -> bool {
    let tsu_end = host_end + 'ッ'.len_utf8();
    trial.is_some_and(|doc| {
        doc.tokens.iter().any(|t| {
            t.source_range.end == tsu_end && t.token.is(pos::ADVERB) && t.token.surface.ends_with('ッ')
        }) && doc.tokens.iter().any(|t| {
            t.source_range.start == tsu_end
                && t.token.is(pos::CASE_PARTICLE)
                && t.token.surface.as_ref() == "と"
        })
    })
}

fn is_nominal_host(token: &Token) -> bool {
    token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::ADJECTIVAL_NOUN)
        || token.is(pos::SUFFIX)
        || (token.is(pos::ADVERBIAL_PARTICLE)
            && semantic_class::has_sym(token.surface.sym(), SemClass::PoliteLimitSurface))
}

fn is_ka_adjective_stem(stem: &Token) -> bool {
    (stem.is(pos::ADJECTIVE) && stem.form.is(JaForm::Stem))
        || (stem.is(pos::VERB) && stem.form.is(JaForm::Continuative) && stem.surface.ends_with('し'))
}

fn is_ka_adjective_host(document: &NormalizedDocument, token: &Token, host_end: usize) -> bool {
    (token.is(pos::ADJECTIVE) && token.surface.ends_with('か'))
        || (token.is(pos::PARTICLE)
            && token.surface.as_ref() == "か"
            && token_ending_at(document, host_end - 'か'.len_utf8())
                .is_some_and(|stem| is_ka_adjective_stem(&stem.token)))
}

fn host_ok(
    span: &DialectSpan,
    document: &NormalizedDocument,
    trial: Option<&NormalizedDocument>,
) -> bool {
    let Some((host_end, kind)) = span.host else {
        return true;
    };
    if matches!(kind, DialectHost::SmallTsuTo) {
        return small_tsu_to_confirmed(trial, host_end);
    }
    let Some(host) = token_ending_at(document, host_end) else {
        return false;
    };
    let token = &host.token;
    match kind {
        DialectHost::Nominal => is_nominal_host(token),
        DialectHost::Adjective => token.is(pos::ADJECTIVE),
        DialectHost::Predicate => token.is(pos::VERB) || token.is(pos::AUX_VERB) || token.is(pos::ADJECTIVE),
        DialectHost::SmallTsuTo => false,
        DialectHost::Assimilated => {
            token.is(pos::VERB) && token.surface.ends_with('ん') && token.lemma_kana.ends_with('ル')
        }
        DialectHost::KaAdjective => is_ka_adjective_host(document, token, host_end),
    }
}

fn apply_spans(text: &str, spans: Vec<DialectSpan>, log: &mut RewriteLog) -> String {
    let mut result = String::with_capacity(text.len());
    let mut last = 0usize;
    for span in spans {
        result.push_str(&text[last..span.start]);
        let from = result.len();
        log.record("dialect", from, from + (span.end - span.start), span.to.len());
        result.push_str(&span.to);
        last = span.end;
    }
    result.push_str(&text[last..]);
    result
}

pub fn rewrite_dialect<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    reach: DialectReach,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let mut spans = dialect_spans(&text, reach);
    if spans.is_empty() {
        return Ok((text, known));
    }
    let mut known = known;
    if spans.iter().any(|span| span.host.is_some()) {
        let costed = analysis_or_known(analyzer, &text, known.take())?;
        let trial = trial_small_tsu_to(analyzer, &text, &spans)?;
        fall_back_negated_assimilation(&costed.document, &mut spans);
        spans.retain(|span| host_ok(span, &costed.document, trial.as_ref()));
        known = Some(costed);
        if spans.is_empty() {
            return Ok((text, known));
        }
    }
    Ok((Cow::Owned(apply_spans(&text, spans, log)), None))
}

fn follows_hen(next: char) -> bool {
    is_dialect_after(next) || HEN_TAIL_HEAD.contains(next)
}

fn te_hen_candidates(text: &str) -> Vec<DialectSpan> {
    text.match_indices(HEN)
        .filter(|&(start, _)| text[..start].ends_with(['て', 'で']))
        .filter_map(|(start, hen)| {
            let rest = &text[start + hen.len()..];
            let past = rest.starts_with("かっ");
            if !past && !rest.chars().next().is_none_or(follows_hen) {
                return None;
            }
            let tail = if past { "かっ" } else { "" };
            let to = if past { "なかっ" } else { "ない" };
            let end = start + hen.len() + tail.len();
            Some(DialectSpan { start, end, to: to.into(), host: None })
        })
        .collect()
}

fn is_unsplit_te_hen(
    analyzer: &MecabAnalyzer,
    text: &str,
    document: &NormalizedDocument,
    span: &DialectSpan,
) -> Result<bool, MecabError> {
    if te_negation_at(document, span.start, 'へ') || is_hen_word_at(document, span.start) {
        return Ok(false);
    }
    let splice = Splice { start: span.start, end: span.end, with: &span.to };
    let (_, trial) = LineAnalyzer::new(analyzer).candidate_document(text, &[splice], &[])?;
    Ok(te_negation_at(&trial, span.start, 'な'))
}

pub fn restore_te_hen<'a>(
    analyzer: &MecabAnalyzer,
    text: Cow<'a, str>,
    known: Option<CostedDocument>,
    log: &mut RewriteLog,
) -> Result<(Cow<'a, str>, Option<CostedDocument>), MecabError> {
    let candidates = te_hen_candidates(&text);
    if candidates.is_empty() {
        return Ok((text, known));
    }
    let costed = analysis_or_known(analyzer, &text, known)?;
    let mut spans = Vec::with_capacity(candidates.len());
    for span in candidates {
        if is_unsplit_te_hen(analyzer, &text, &costed.document, &span)? {
            spans.push(span);
        }
    }
    if spans.is_empty() {
        return Ok((text, Some(costed)));
    }
    Ok((Cow::Owned(apply_spans(&text, spans, log)), None))
}
