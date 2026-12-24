use crate::data_table::DataTable;
use crate::feature_dump::{
    FeatureSink, KeySet, collect_ids, offset_column, original_char_spans, push_report_row,
};
use crate::ja_form::{CForm, JaForm};
use crate::linear_model::{BinaryModel, LinearModels, binary_model};
use crate::rewrite::Rewrite;
use crate::semantic_class::{self, SemClass};
use crate::table_schema::TATTE_READING_WEIGHTS;
use crate::teiru_aspect::lexical_key;
use crate::token::{Token, pos};
use crate::transfer::normalize::NormalizedToken;

const MODEL_NAME: &str = "tatte_reading";
const REPORT_TAG: &str = "#tatte";
const TATTE_LEMMA: &str = "たって";
const TSUU_LEMMA: &str = "つう";
const TTE_SURFACE: &str = "って";
const VOICED_HEAD: char = 'だ';
const WAGO: &str = "和";
const GEMINATED_ADVERBIAL_TAIL: &str = "くっ";
const ADVERBIAL_TAIL: char = 'く';
const TOPIC_PARTICLE: &str = "は";
const NO_WORD: &str = "$";
const CLAUSE_WINDOW: usize = 64;
const FOLLOWING_PLACES: [&str; 3] = ["1", "2", "3"];

fn load_weights() -> Result<LinearModels, String> {
    LinearModels::load(&TATTE_READING_WEIGHTS)
}

pub static WEIGHTS: DataTable<LinearModels> = DataTable::new(load_weights);

fn load_model() -> Result<&'static BinaryModel, String> {
    binary_model(&WEIGHTS, MODEL_NAME)
}

pub static MODEL: DataTable<&'static BinaryModel> = DataTable::new(load_model);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Writing {
    Joined,
    PastThenQuoteParticle,
}

impl Writing {
    fn token_count(self) -> usize {
        match self {
            Writing::Joined => 1,
            Writing::PastThenQuoteParticle => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TatteReading {
    Quote,
    Concession,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TatteSite {
    start: usize,
    writing: Writing,
}

fn takes_past(host: &Token) -> bool {
    let conjugates =
        host.is(pos::VERB) || host.is(pos::ADJECTIVE) || host.is(pos::AUX_VERB);
    conjugates
        && !host.form.is(JaForm::Volitional)
        && !host.is_lemma(pos::AUX_VERB, TSUU_LEMMA)
}

fn is_adverbial_host(host: &Token) -> bool {
    !host.is(pos::VERB) && host.surface.ends_with(GEMINATED_ADVERBIAL_TAIL)
        || (host.form.is_stem_continuative() && host.surface.ends_with(ADVERBIAL_TAIL))
}

fn is_quote_tte(token: &Token) -> bool {
    token.surface.as_ref() == TTE_SURFACE
        && (token.is(pos::ADVERBIAL_PARTICLE) || token.is_lemma(pos::AUX_VERB, TSUU_LEMMA))
}

fn is_past_surface(surface: &str) -> bool {
    matches!(surface, "た" | "だ")
}

fn site_at<'a>(token_at: impl Fn(usize) -> Option<&'a Token>, start: usize) -> Option<TatteSite> {
    let token = token_at(start)?;
    let host = start.checked_sub(1).and_then(&token_at).filter(|host| takes_past(host))?;
    let surface: &str = token.surface.as_ref();
    if token.is_lemma(pos::CONJUNCTIVE_PARTICLE, TATTE_LEMMA)
        && surface.strip_suffix(TTE_SURFACE).is_some_and(is_past_surface)
        && !is_adverbial_host(host)
    {
        return Some(TatteSite { start, writing: Writing::Joined });
    }
    let past = token.is_ta_aux()
        && is_past_surface(surface)
        && token.form == CForm::TERMINAL_GENERAL;
    (past && token_at(start + 1).is_some_and(is_quote_tte))
        .then_some(TatteSite { start, writing: Writing::PastThenQuoteParticle })
}

fn sites(tokens: &[NormalizedToken]) -> Vec<TatteSite> {
    (0..tokens.len())
        .filter_map(|start| site_at(|at| tokens.get(at).map(|item| &item.token), start))
        .filter(|site| {
            let pieces = &tokens[site.start..site.start + site.writing.token_count()];
            pieces.windows(2).all(|pair| pair[0].source_range.end == pair[1].source_range.start)
        })
        .collect()
}

fn is_sentence_stop(token: &Token) -> bool {
    token.is(pos::PERIOD) || token.is(pos::BRACKET_CLOSE) || token.is_sentence_break_mark()
}

fn is_predicate(token: &Token) -> bool {
    token.is(pos::VERB) || token.is(pos::ADJECTIVE) || token.is(pos::ADJECTIVAL_NOUN)
}

fn is_content_word(token: &Token) -> bool {
    is_predicate(token)
        || token.is(pos::NOUN)
        || token.is(pos::PRONOUN)
        || token.is(pos::ADVERB)
}

fn is_helper(token: &Token) -> bool {
    token.is(pos::AUX_VERB) || token.is(pos::VERB_NON_INDEPENDENT)
}

fn host_head(view: &[&Token], start: usize) -> usize {
    let mut head = start - 1;
    while head > 0 && is_helper(view[head]) {
        head -= 1;
    }
    head
}

fn clause_start_before(view: &[&Token], head: usize) -> usize {
    let first = head.saturating_sub(CLAUSE_WINDOW);
    view[first..head]
        .iter()
        .rposition(|token| is_sentence_stop(token))
        .map_or(first, |at| first + at + 1)
}

fn clause_window_after<'a, 'b>(view: &'a [&'b Token], after: usize) -> &'a [&'b Token] {
    let end = view.len().min(after + CLAUSE_WINDOW);
    view.get(after..end).unwrap_or_default()
}

fn quoted_noun(view: &[&Token], after: usize) -> bool {
    let opens_next_clause = view
        .get(after + 1)
        .is_some_and(|token| token.is_surface(pos::BINDING_PARTICLE, TOPIC_PARTICLE));
    !opens_next_clause
        && view.get(after).is_some_and(|token| {
            token.is(pos::NOUN)
                && semantic_class::has_sym(token.lemma_sym(), SemClass::TatteQuoteNoun)
        })
}

fn is_indefinite_cue(token: &Token) -> bool {
    semantic_class::has_sym(token.surface.sym(), SemClass::TatteIndefiniteCue)
        || semantic_class::has_sym(token.lemma_sym(), SemClass::TatteIndefiniteCue)
}

fn reports_speech(token: &Token) -> bool {
    [SemClass::QuoteVerbCore, SemClass::QuoteReportAcross, SemClass::QuoteExpectAcross]
        .into_iter()
        .any(|class| semantic_class::has_sym(token.lemma_sym(), class))
}

fn concedes_any_choice(view: &[&Token], start: usize, after: usize) -> bool {
    let head = host_head(view, start);
    let clause_start = clause_start_before(view, head);
    let rest = clause_window_after(view, after);
    let goes_on = rest.first().is_some_and(|token| !is_sentence_stop(token));
    goes_on
        && view[clause_start..head].iter().any(|token| is_indefinite_cue(token))
        && !rest.iter().take_while(|token| !is_sentence_stop(token)).any(|token| {
            reports_speech(token)
        })
}

fn is_nominalized(view: &[&Token], after: usize) -> bool {
    view.get(after).is_some_and(|token| token.is_nominalizing_no())
}

fn is_polite_past(host: &Token) -> bool {
    host.is_lemma(pos::AUX_VERB, "ます") || host.is_lemma(pos::AUX_VERB, "です")
}

fn is_thought(view: &[&Token], after: usize) -> bool {
    view.get(after)
        .is_some_and(|token| semantic_class::has_sym(token.lemma_sym(), SemClass::TatteThoughtVerb))
}

fn is_echo_before_a_question(view: &[&Token], after: usize) -> bool {
    let [comma, asked, case, end, ..] = clause_window_after(view, after) else { return false };
    comma.is(pos::COMMA)
        && asked.is_lemma(pos::PRONOUN, "何")
        && case.is(pos::CASE_PARTICLE)
        && (is_sentence_stop(end) || end.is_da_or_desu_aux())
}

fn permits(view: &[&Token], after: usize) -> bool {
    let rest = clause_window_after(view, after);
    let rest = match rest {
        [comma, rest @ ..] if comma.is(pos::COMMA) => rest,
        _ => rest,
    };
    let modifies_noun = rest.get(1).is_some_and(|token| token.is(pos::NOUN) || token.is(pos::PREFIX));
    !modifies_noun
        && rest.first().is_some_and(|token| {
            semantic_class::has_sym(token.lemma_sym(), SemClass::TattePermissionWord)
        })
}

fn grammatical_reading(view: &[&Token], site: TatteSite) -> Option<TatteReading> {
    let after = site.start + site.writing.token_count();
    if is_adverbial_host(view[site.start - 1]) || permits(view, after) {
        Some(TatteReading::Concession)
    } else if is_polite_past(view[site.start - 1])
        || is_nominalized(view, after)
        || quoted_noun(view, after)
        || is_echo_before_a_question(view, after)
    {
        Some(TatteReading::Quote)
    } else if concedes_any_choice(view, site.start, after) {
        Some(TatteReading::Concession)
    } else if is_thought(view, after) {
        Some(TatteReading::Quote)
    } else {
        None
    }
}

fn word_at<'a>(view: &[&'a Token], index: usize) -> (&'a str, &'a str) {
    view.get(index).map_or((NO_WORD, NO_WORD), |token| (lexical_key(token), &*token.pos))
}

fn insert_following(keys: &mut impl FeatureSink, view: &[&Token], after: usize, host: &str) {
    let mut words = [NO_WORD; FOLLOWING_PLACES.len()];
    for (distance, (slot, place)) in words.iter_mut().zip(FOLLOWING_PLACES).enumerate() {
        let (word, class) = word_at(view, after + distance);
        *slot = word;
        keys.insert("next", &[place, word]);
        keys.insert("next_pos", &[place, class]);
    }
    let [first, second, third] = words;
    keys.insert("host_next", &[host, first]);
    keys.insert("next_pair", &[first, second]);
    keys.insert("next_second", &[second, third]);
}

fn insert_before(keys: &mut impl FeatureSink, view: &[&Token], head: usize, host: &str) {
    let clause_start = clause_start_before(view, head);
    for token in &view[clause_start..head] {
        if token.is(pos::PARTICLE) {
            keys.insert("particle", &[lexical_key(token)]);
            keys.insert("host_particle", &[host, lexical_key(token)]);
        } else if is_content_word(token) {
            keys.insert("before", &[lexical_key(token)]);
        }
        if token.is(pos::PRONOUN) || token.is(pos::ADVERB) {
            keys.insert("pointer", &[lexical_key(token)]);
        }
    }
    if let Some(at) = head.checked_sub(1) {
        let (last, last_class) = word_at(view, at);
        keys.insert("host_before", &[last, host]);
        keys.insert("host_before_class", &[last_class, host]);
    }
}

fn insert_after(keys: &mut impl FeatureSink, view: &[&Token], after: usize) {
    let rest = clause_window_after(view, after);
    let end = rest.iter().position(|token| is_sentence_stop(token));
    let clause = &rest[..end.unwrap_or(rest.len())];
    for token in clause {
        if token.is(pos::PARTICLE) || token.is(pos::AUX_VERB) {
            keys.insert("later_function", &[lexical_key(token)]);
        } else if is_content_word(token) {
            keys.insert("later", &[lexical_key(token)]);
        }
    }
    let end_mark = end.map_or(NO_WORD, |at| rest[at].surface.as_ref());
    keys.insert("end", &[end_mark]);
}

fn insert_features(
    keys: &mut impl FeatureSink,
    view: &[&Token],
    site: TatteSite,
) {
    let TatteSite { start, writing } = site;
    let head = host_head(view, start);
    let after = start + writing.token_count();
    let host = lexical_key(view[head]);
    let previous = view[start - 1];
    keys.insert("voiced", &[if view[start].surface.starts_with(VOICED_HEAD) { "1" } else { "0" }]);
    keys.insert("host", &[host]);
    keys.insert("host_class", &[&view[head].pos]);
    keys.insert("previous", &[previous.surface.as_ref()]);
    keys.insert("previous_form", &[previous.form.as_str()]);
    for token in &view[head + 1..start] {
        keys.insert("auxiliary", &[lexical_key(token)]);
    }
    insert_following(keys, view, after, host);
    insert_before(keys, view, head, host);
    insert_after(keys, view, after);
}

fn past_token(joined: &Token, surface: &str) -> Token {
    let kana = if surface.starts_with(VOICED_HEAD) { "ダ" } else { "タ" };
    Token {
        surface: surface.into(),
        lemma: "た".into(),
        pos: crate::pos!("助動詞"),
        conjugation_type: crate::ctype!("助動詞-タ"),
        form: CForm::TERMINAL_GENERAL,
        kana: kana.into(),
        lemma_kana: "タ".into(),
        pron: kana.into(),
        goshu: WAGO,
        mark: joined.mark.clone(),
        ..Token::default()
    }
}

fn quote_particle() -> Token {
    Token {
        surface: TTE_SURFACE.into(),
        lemma: TTE_SURFACE.into(),
        pos: crate::pos!("助詞-副助詞"),
        kana: "ッテ".into(),
        lemma_kana: "ッテ".into(),
        pron: "ッテ".into(),
        goshu: WAGO,
        ..Token::default()
    }
}

fn split_joined(item: &NormalizedToken, source: &str) -> [NormalizedToken; 2] {
    let surface: &str = item.token.surface.as_ref();
    let past = &surface[..surface.len() - TTE_SURFACE.len()];
    let written = source.get(item.source_range.clone()).unwrap_or_default();
    let first_length = written.chars().next().map_or(0, char::len_utf8);
    let middle = item.source_range.start + first_length;
    [
        NormalizedToken {
            token: past_token(&item.token, past),
            source_range: item.source_range.start..middle,
        },
        NormalizedToken { token: quote_particle(), source_range: middle..item.source_range.end },
    ]
}

fn joined_concession(past: &NormalizedToken, particle: &NormalizedToken) -> NormalizedToken {
    let surface = format!("{}{}", past.token.surface.as_ref(), particle.token.surface.as_ref());
    let kana = if surface.starts_with(VOICED_HEAD) { "ダッテ" } else { "タッテ" };
    let token = Token {
        surface: surface.as_str().into(),
        lemma: TATTE_LEMMA.into(),
        pos: crate::pos!("助詞-接続助詞"),
        kana: kana.into(),
        lemma_kana: "タッテ".into(),
        pron: kana.into(),
        goshu: WAGO,
        mark: past.token.mark.clone(),
        ..Token::default()
    };
    NormalizedToken { token, source_range: past.source_range.start..particle.source_range.end }
}

fn apply_reading(
    tokens: &mut Vec<NormalizedToken>,
    source: &str,
    site: TatteSite,
    reading: TatteReading,
) {
    let TatteSite { start, writing } = site;
    match (writing, reading) {
        (Writing::Joined, TatteReading::Quote) => {
            let pieces = split_joined(&tokens[start], source);
            tokens.splice(start..=start, pieces);
        }
        (Writing::PastThenQuoteParticle, TatteReading::Concession) => {
            let joined = joined_concession(&tokens[start], &tokens[start + 1]);
            tokens.splice(start..=start + 1, [joined]);
        }
        (Writing::Joined, TatteReading::Concession)
        | (Writing::PastThenQuoteParticle, TatteReading::Quote) => {}
    }
}

fn read_sites(tokens: &[NormalizedToken], found: &[TatteSite]) -> Vec<TatteReading> {
    let view: Vec<&Token> = tokens.iter().map(|item| &item.token).collect();
    let model = MODEL.get();
    found
        .iter()
        .map(|&site| {
            if let Some(reading) = grammatical_reading(&view, site) {
                return reading;
            }
            let ids = collect_ids(model.feature_index(), |ids| {
                insert_features(ids, &view, site);
            });
            if model.score_ids(ids).positive {
                TatteReading::Quote
            } else {
                TatteReading::Concession
            }
        })
        .collect()
}

pub(crate) fn settle(tokens: &mut Vec<NormalizedToken>, source: &str) {
    let found = sites(tokens);
    if found.is_empty() {
        return;
    }
    let readings = read_sites(tokens, &found);
    for (site, reading) in found.into_iter().zip(readings).rev() {
        apply_reading(tokens, source, site, reading);
    }
}

pub fn report_lines(
    line_number: usize,
    line: &str,
    normalized: &[NormalizedToken],
    rewrites: &[Rewrite],
) -> String {
    let found = sites(normalized);
    if found.is_empty() {
        return String::new();
    }
    let view: Vec<&Token> = normalized.iter().map(|item| &item.token).collect();
    let spans = original_char_spans(line, rewrites, normalized);
    let mut report = String::new();
    for site in found {
        let mut keys = KeySet::default();
        insert_features(&mut keys, &view, site);
        push_report_row(
            &mut report,
            REPORT_TAG,
            line_number,
            site.start,
            [offset_column(spans[site.start].start), keys.into_keys().join(" ")],
        );
    }
    report
}
