use jk_trans_text::kanji_char::is_unified_kanji_or_repeat_mark;
use crate::dictionary::{Dictionary, RowLayer, TekiBase};
use crate::katakana_spellings::{called_form, reference_form};
use crate::hada_verb;
use crate::token::{
    godan_base_of_passive_renyou, is_sugi_shape_noun, joined_surface, verb_bases_of_renyou,
};
use crate::transfer::bunsetsu::AcceptedPrefix;
use crate::transfer::carry_log::CarryStage;
use crate::transfer::rule_log::SpanSite;
use crate::transfer::humble_pronoun::is_humbled_by_me;
use crate::transfer::grammar::predicate_chain::voice::passive_stem;
use crate::transfer::inflection::realize_prospective;
use crate::transfer::lexicon::{HostedAdnominal, HostedNoun, hosted_noun_after, record_site_chars};
use crate::transfer::pattern_trace::{self, Outcome, Phase, Record};
use super::*;
use crate::own_error;
use crate::symbol_map::{KINSHIP_PLAIN, KINSHIP_SAMA};
use crate::transfer::spoken_gloss::{WordSite, voice_words};
use super::super::affix_tight::{
    SingleTokenWord, is_bound_suffix_form, tighten_affixes, tighten_digit_units, tighten_headwords,
    tighten_prefix_run,
};
use super::super::stages::first_hit;

pub struct WordScan<'a> {
    pub dictionary: &'a Dictionary,
    pub tokens: &'a [Token],
    pub offset: usize,
    pub accepted: Option<AcceptedPrefix>,
    pub site: SpanSite<'a>,
}

impl WordScan<'_> {
    fn token(&self) -> &Token {
        &self.tokens[self.offset]
    }

    fn next_token(&self) -> Option<&Token> {
        self.tokens.get(self.offset + 1)
    }

    fn is_honorific_before_known_word(&self) -> bool {
        self.token().is_go_prefix()
            && self.next_token().is_some_and(|next| {
                let honored = next.is(pos::NOUN)
                    || next.is(pos::PRONOUN)
                    || next.is(pos::VERB)
                    || next.is(pos::ADJECTIVE)
                    || next.is(pos::ADJECTIVAL_NOUN);
                honored && (next.lemma_gloss().is_some() || has_content_row(self.dictionary, next))
            })
    }
}

pub fn translate_content_words(
    dictionary: &Dictionary,
    content_tokens: &[Token],
) -> Vec<NominalWord> {
    translate_content_words_at(dictionary, content_tokens, WordSite::UNPLACED)
}

pub fn translate_content_words_at(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    site: WordSite,
) -> Vec<NominalWord> {
    translate_content_read_at(dictionary, content_tokens, site).words
}

const ORDINARY_WORD_RULE: &str = "lex.word";

pub struct ContentRead {
    pub words: Vec<NominalWord>,
    pub terminal_single: Option<usize>,
}

fn is_ordinary_terminal(words: &[NominalWord], index: usize) -> bool {
    let word = &words[index];
    index + 1 == words.len()
        && word.kind == WordKind::Dictionary
        && word.rule_id == ORDINARY_WORD_RULE
        && !word.unknown
        && !word.tight_start
        && !word.tight_end
}

pub fn translate_content_read_at(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    site: WordSite,
) -> ContentRead {
    let leading = WordScan {
        dictionary,
        tokens: content_tokens,
        offset: 0,
        accepted: None,
        site: site.content,
    };
    if let Some(mut words) = leading_words(&leading) {
        note_read(&mut words, content_tokens);
        pattern_trace::record(|record| {
            let advance = content_tokens.len();
            record_word_advance(record, &leading, (0..advance, WordRoute::Leading), &words);
            record.interval("out", 0, words.len());
        });
        return ContentRead { words, terminal_single: None };
    }
    let mut words = Vec::with_capacity(content_tokens.len());
    let mut singles = Vec::new();
    let mut terminal_single = None;
    let mut offset = 0usize;
    while offset < content_tokens.len() {
        let accepted = site.accepted.filter(|_| offset == 0);
        let scan =
            WordScan { dictionary, tokens: content_tokens, offset, accepted, site: site.content };
        let words_before = words.len();
        let advance = advance_word(&scan, &mut words);
        if words.len() == words_before + 1 {
            voice_words(&mut words[words_before], content_tokens, offset..offset + advance, site);
        }
        if advance == 1 && words.len() == words_before + 1 {
            singles.push(SingleTokenWord {
                word_index: words_before,
                token: &content_tokens[offset],
                own_korean: words[words_before].korean.clone(),
                previous: offset.checked_sub(1).map(|before| &content_tokens[before]),
                next: content_tokens.get(offset + 1),
                after_next: content_tokens.get(offset + 2),
            });
            if offset + 1 == content_tokens.len() {
                terminal_single = Some(words_before);
            }
        }
        offset += advance;
    }
    reduce_predicate_glosses_to_roots(&mut words, &singles);
    tighten_affixes(&mut words, &singles);
    let terminal_single = terminal_single.filter(|&index| is_ordinary_terminal(&words, index));
    tighten_digit_units(&mut words, &singles);
    tighten_headwords(&mut words, &singles);
    ContentRead { words, terminal_single }
}

const PREDICATE_ROOT_SUFFIX: &str = "하다";

fn reduce_predicate_glosses_to_roots(words: &mut [NominalWord], singles: &[SingleTokenWord<'_>]) {
    for single in singles {
        let takes_suffix = single.next.is_some_and(|next| next.is(pos::SUFFIX_NOMINAL));
        let describes = single.token.is(pos::ADJECTIVAL_NOUN_LIKE) || is_sugi_shape_noun(single.token);
        if !(takes_suffix && describes) {
            continue;
        }
        let word = &mut words[single.word_index];
        if let Some(root) = word.korean.strip_suffix(PREDICATE_ROOT_SUFFIX)
            && hada_verb::is_basic_hada_adjective(root, &single.token.surface)
        {
            let root = root.to_owned();
            word.set_text(root);
        }
    }
}

fn is_free_single_gloss(word: &NominalWord) -> bool {
    word.kind == WordKind::Dictionary
        && !word.korean.is_empty()
        && !word.korean.contains(char::is_whitespace)
        && !is_bound_suffix_form(&word.korean)
}

fn follows_humbled_pronoun(scan: &WordScan<'_>) -> bool {
    scan.offset.checked_sub(1).is_some_and(|pronoun| is_humbled_by_me(scan.tokens, pronoun))
}

fn follows_person_head(scan: &WordScan<'_>) -> bool {
    scan.token().has_pejorative_person_lemma()
        && scan.tokens[..scan.offset]
            .iter()
            .rev()
            .find(|before| !before.is(pos::SUFFIX_NOMINAL))
            .is_some_and(|head| head.is(pos::PRONOUN) || head.has_pejorative_person_lemma())
}

fn restates_previous_gloss(scan: &WordScan<'_>, words: &[NominalWord], word: &NominalWord) -> bool {
    let token = scan.token();
    let Some(before) = scan.offset.checked_sub(1).map(|at| &scan.tokens[at]) else {
        return false;
    };
    token.is(pos::NOUN_COMMON)
        && (before.is(pos::NOUN) || before.is(pos::SUFFIX_NOMINAL) || before.is(pos::PRONOUN))
        && before.lemma_untagged() != token.lemma_untagged()
        && words.last().is_some_and(|previous| {
            let repeats_whole_gloss = previous.korean.len() == word.korean.len();
            previous.korean.ends_with(&word.korean)
                && (!repeats_whole_gloss || token.has_pejorative_person_lemma())
        })
}

fn restates_previous_noun(scan: &WordScan<'_>, words: &[NominalWord], word: &NominalWord) -> bool {
    is_free_single_gloss(word)
        && (follows_humbled_pronoun(scan)
            || follows_person_head(scan)
            || restates_previous_gloss(scan, words, word))
}

fn has_content_row(dictionary: &Dictionary, token: &Token) -> bool {
    realize_content_word(dictionary, token).is_some()
}

fn silent_honorific_prefix() -> NominalWord {
    NominalWord {
        rule_id: "lex.silent_honorific_prefix",
        tight_start: true,
        tight_end: true,
        ..Default::default()
    }
}

fn push_default_word(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) {
    if scan.is_honorific_before_known_word() && !has_content_row(scan.dictionary, scan.token()) {
        words.push(silent_honorific_prefix());
        return;
    }
    let word = default_word(scan.dictionary, scan.token());
    if !restates_previous_noun(scan, words, &word) {
        words.push(word);
    }
}

fn leading_words(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    first_hit!(|member| member(scan);
        "ChikkuSuffix" => chikku_suffix,
        "TekiSuffix" => teki_suffix,
        "DarakeSuffix" => darake_suffix,
        "PpanashiWords" => ppanashi_words,
        "GateraVerb" => gatera_verb,
    )
    .flatten()
}

fn held_by_previous(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    let before = &scan.tokens[scan.offset.checked_sub(1)?];
    let may_be_held = before.is(pos::NOUN) && (token.is(pos::NOUN) || token.is(pos::SUFFIX));
    if !may_be_held {
        return None;
    }
    let holder = context_gloss_holding_next(scan.dictionary, before, token)?;
    (words.last()?.korean == holder).then_some(1)
}

fn word_stage(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    first_hit!(|member| member(scan, &mut *words);
        "HeldByPrevious" => held_by_previous,
        "BodyName" => body_name,
        "Table.Opening" => word_table::opening_rows,
        "Futari" => futari,
        "GoPrefix" => go_prefix,
        "KinshipSuffix" => kinship_suffix,
        "ShopHostHonorific" => shop_host_honorific,
        "OrdinalAfterDaiWord" => ordinal_after_dai_word,
        "OrdinalNumbered" => ordinal_numbered,
        "NumeralLexeme" => numeral_lexeme,
        "Table.Attach" => word_table::attach_rows,
        "PersonHostHonorific" => person_host::person_host_honorific,
        "ChineseName" => chinese_name,
        "SuffixName" => suffix_name,
        "CalledSpelling" => called_spelling,
        "CompoundNoun" => compound_noun,
        "KoreanName" => korean_name,
        "ReferenceSpelling" => reference_spelling,
        "FormerPrefix" => former_prefix,
        "DocumentName" => document_name,
        "UnlistedSuffixName" => unlisted_suffix_name,
        "ListedSplitName" => listed_split_name,
        "PersonNameContext" => person_name_context,
        "SinoSuffix" => sino_suffix,
        "PlaceSuffix" => place_suffix,
        "SinoPrefixed" => sino_prefixed,
        "RenyouKata" => renyou_kata,
        "RenyouNoun" => renyou_noun,
        "RenyouSuffixWord" => renyou_suffix_word,
        "AdjectiveNominal" => adjective_nominal,
        "LatinRun" => latin_run,
        "Table.AfterNoun" => word_table::after_noun_rows,
        "SinoNameChunk" => sino_name_chunk,
        "SinoCompoundChunk" => sino_compound_chunk,
        "WagoName" => wago_name,
    )
    .flatten()
}

fn advance_word(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> usize {
    let words_before = words.len();
    let (advance, route) = match word_stage(scan, &mut *words) {
        Some(advance) => (advance, WordRoute::Stage),
        None => {
            push_default_word(scan, words);
            (1, WordRoute::Default)
        }
    };
    pattern_trace::record(|record| {
        let produced = words.get(words_before..).unwrap_or_default();
        let read = scan.offset..scan.offset + advance;
        record_word_advance(record, scan, (read, route), produced);
        record.interval("out", words_before, words.len());
    });
    let read = scan.tokens.get(scan.offset..scan.offset + advance).unwrap_or_default();
    let absorbed = words.len() <= words_before;
    let produced = words.get_mut(words_before..).unwrap_or_default();
    for word in produced.iter_mut() {
        word.trace_read_from(read);
    }
    if absorbed {
        extend_read(words, read);
    } else {
        note_read(produced, read);
    }
    advance
}

fn extend_read(words: &mut [NominalWord], more: &[Token]) {
    if let Some(last) = words.last_mut() {
        last.lex.extend_read(|| joined_surface(more));
    }
}

fn note_read(words: &mut [NominalWord], read: &[Token]) {
    if let Some(last) = words.last_mut() {
        last.lex.note_read(|| joined_surface(read).into());
    }
}

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum WordRoute {
    Leading,
    Stage,
    Default,
}

fn record_word_advance(
    record: &mut Record,
    scan: &WordScan<'_>,
    (read, route): (std::ops::Range<usize>, WordRoute),
    produced: &[NominalWord],
) {
    record
        .phase(Phase::Realize)
        .event("word_advance")
        .text("route", route.into())
        .number("run_len", scan.tokens.len())
        .interval("in", read.start, read.end);
    record_site_chars(record, scan.site.sub(read.start, read.len()));
    let words: Vec<String> = produced.iter().map(describe_word).collect();
    record.text("words", &words.join(",")).result(Outcome::Selected);
}

fn describe_word(word: &NominalWord) -> String {
    let via = match &word.source {
        Some(source) => format!("{:?}", source.via),
        None => "-".to_owned(),
    };
    format!("{}/{:?}/{via}", word.rule_id, word.kind)
}

fn chikku_suffix(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    let WordScan { dictionary, tokens: content_tokens, .. } = *scan;
    if let [noun_tokens @ .., last] = content_tokens
        && last.is(pos::ADJECTIVAL_NOUN)
        && last.surface.as_ref() == "チック"
        && !noun_tokens.is_empty()
    {
        return Some(translate_content_words(dictionary, noun_tokens));
    }
    None
}

#[derive(Clone, Copy)]
pub enum TekiLicence<'a> {
    Translated { front_len: usize },
    Listed { front_len: usize, hangul: &'a str },
}

impl TekiLicence<'_> {
    fn front_len(self) -> usize {
        match self {
            Self::Translated { front_len } | Self::Listed { front_len, .. } => front_len,
        }
    }
}

pub fn is_teki_token(token: &Token) -> bool {
    token.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "的")
}

const SINO_GOSHU: &str = "漢";
const PRODUCTIVE_SINO_WORD_MIN_CHARS: usize = 2;
const ATTESTED_SINO_WORD_MIN_CHARS: usize = 3;
const TEKI_NOMINAL_RULE: &str = "lex.teki_nominal";
const TEKI_LICENSED_RULE: &str = "lex.teki_licensed";

#[derive(Clone, Copy)]
pub enum TekiGate {
    Productive,
    Attested,
}

impl TekiGate {
    fn sino_word_min_chars(self) -> usize {
        match self {
            Self::Productive => PRODUCTIVE_SINO_WORD_MIN_CHARS,
            Self::Attested => ATTESTED_SINO_WORD_MIN_CHARS,
        }
    }

    fn admits_listed(self, base: TekiBase<'_>) -> bool {
        match self {
            Self::Productive => true,
            Self::Attested => base.attested,
        }
    }
}

fn is_sino_word_translation(base_tokens: &[Token], korean: &str, gate: TekiGate) -> bool {
    let surface = joined_surface(base_tokens);
    let length =surface.chars().count();
    length >= gate.sino_word_min_chars()
        && base_tokens.iter().all(|token| token.goshu == SINO_GOSHU)
        && surface.chars().all(is_unified_kanji_or_repeat_mark)
        && is_sino_word_reading(&surface, korean)
}

fn has_digit_text(token: &Token) -> bool {
    token.surface.as_ref().chars().any(|c| c.is_ascii_digit())
}

fn listed_teki_base<'a>(
    dictionary: &'a Dictionary,
    base_tokens: &[Token],
    gate: TekiGate,
) -> Option<&'a str> {
    if base_tokens.iter().any(has_digit_text) {
        return None;
    }
    let lemma: String = base_tokens.iter().map(|token| token.lemma_untagged()).collect();
    let surface = joined_surface(base_tokens);
    let admitted = |key: &str| dictionary.teki_base(key).filter(|base| gate.admits_listed(*base));
    admitted(&lemma).or_else(|| admitted(&surface)).map(|base| base.hangul)
}

fn is_prefix_run(tokens: &[Token]) -> bool {
    !tokens.is_empty() && tokens.iter().all(|token| token.is(pos::PREFIX))
}

fn front_is_detachable(dictionary: &Dictionary, noun_tokens: &[Token], front_len: usize) -> bool {
    let (front, rear) = noun_tokens.split_at(front_len);
    is_prefix_run(front)
        || match (
            joined_noun(dictionary, noun_tokens),
            joined_noun(dictionary, front),
            joined_noun(dictionary, rear),
        ) {
            (Some((whole, _)), Some((front, _)), Some((rear, _))) => {
                whole == format!("{front} {rear}")
            }
            _ => false,
        }
}

pub fn teki_licence<'a>(
    dictionary: &'a Dictionary,
    content_tokens: &[Token],
    gate: TekiGate,
) -> Option<TekiLicence<'a>> {
    let (_, noun_tokens) = content_tokens.split_last()?;
    for front_len in 0..noun_tokens.len() {
        let base_tokens = &noun_tokens[front_len..];
        let detachable =
            || front_len == 0 || front_is_detachable(dictionary, noun_tokens, front_len);
        let translation = joined_noun(dictionary, base_tokens).map(|(korean, _)| korean);
        let translation = translation.as_deref();
        let translated = TekiLicence::Translated { front_len };
        if translation.is_some_and(|korean| dictionary.is_teki_hangul(korean)) && detachable() {
            return Some(translated);
        }
        if let Some(hangul) = listed_teki_base(dictionary, base_tokens, gate) {
            return detachable().then_some(TekiLicence::Listed { front_len, hangul });
        }
        let sino_word = translation
            .is_some_and(|korean| is_sino_word_translation(base_tokens, korean, gate));
        if sino_word && detachable() {
            return Some(translated);
        }
    }
    None
}

fn translated_teki_base(
    dictionary: &Dictionary,
    base_tokens: &[Token],
    rule_id: &'static str,
) -> Option<NominalWord> {
    let base_words = translate_content_words(dictionary, base_tokens);
    let noun = join_nominal_words(&base_words)?;
    let unknown = base_words.iter().any(|word| word.unknown);
    Some(NominalWord { unknown, ..NominalWord::plain(format!("{noun}적"), rule_id) })
}

fn teki_compound_word(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> Option<NominalWord> {
    let stage = CarryStage::TekiBase;
    let (word, consumed) =
        match_compound_noun_carried(dictionary, content_tokens, 0, stage, carried, site)?;
    (consumed == content_tokens.len()).then_some(word)
}

pub fn teki_is_unlicensed(
    dictionary: &Dictionary,
    content_tokens: &[Token],
    gate: TekiGate,
    carried: Option<&AcceptedPrefix>,
    site: SpanSite<'_>,
) -> bool {
    teki_compound_word(dictionary, content_tokens, carried, site).is_none()
        && teki_licence(dictionary, content_tokens, gate).is_none()
}

fn teki_suffix(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    let WordScan { dictionary, tokens: content_tokens, site, .. } = *scan;
    if let [noun_tokens @ .., last] = content_tokens
        && is_teki_token(last)
        && !noun_tokens.is_empty()
    {
        if let Some(word) = teki_compound_word(dictionary, content_tokens, None, site) {
            return Some(vec![word]);
        }
        let licence = teki_licence(dictionary, content_tokens, TekiGate::Productive);
        let (front, base_tokens) = noun_tokens.split_at(licence.map_or(0, TekiLicence::front_len));
        let translated_rule = if front.is_empty() { TEKI_NOMINAL_RULE } else { TEKI_LICENSED_RULE };
        let base = match licence {
            Some(TekiLicence::Listed { hangul, .. }) => {
                NominalWord::plain(format!("{hangul}적"), TEKI_LICENSED_RULE)
            }
            _ => translated_teki_base(dictionary, base_tokens, translated_rule)?,
        };
        let mut words = match front {
            [] => Vec::new(),
            front => translate_content_words(dictionary, front),
        };
        words.push(base);
        if is_prefix_run(front) {
            tighten_prefix_run(&mut words, front, base_tokens.first());
        }
        return Some(words);
    }
    None
}

fn darake_suffix(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    let WordScan { dictionary, tokens: content_tokens, .. } = *scan;
    if let [noun_tokens @ .., last] = content_tokens
        && last.is_lemma(pos::SUFFIX_ADJECTIVAL_NOUN, "だらけ")
        && !noun_tokens.is_empty()
    {
        let noun_words = translate_content_words(dictionary, noun_tokens);
        if let Some(noun) = join_nominal_words(&noun_words) {
            let unknown = noun_words.iter().any(|word| word.unknown);
            return Some(vec![NominalWord {
                unknown,
                ..NominalWord::plain(format!("{noun}투성이"), "lex.darake")
            }]);
        }
    }
    None
}

fn ppanashi_words(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    let WordScan { dictionary, tokens: content_tokens, site, .. } = *scan;
    let (text, form, keizoku) = ppanashi_progressive_text(dictionary, content_tokens, site)
        .map(|(text, form)| (text, form, true))
        .or_else(|| {
            ppanashi_text(dictionary, content_tokens, None, site).map(|(text, form)| {
                let keizoku = matches!(form, PpanashiForm::LexicalChae { keizoku: true, .. });
                (text, form, keizoku)
            })
        })?;
    let derived = DerivedForm::Ppanashi { form, keizoku };
    Some(vec![NominalWord::plain(text, "lex.derived_verb").with_derived(derived)])
}

fn gatera_verb(scan: &WordScan<'_>) -> Option<Vec<NominalWord>> {
    let WordScan { dictionary, tokens: content_tokens, .. } = *scan;
    if let [verb, last] = content_tokens
        && verb.is(pos::VERB)
        && last.is_lemma(pos::SUFFIX_NOMINAL_ADVERBIAL_CAPABLE, "がてら")
        && let Some(stem) = derived_verb_base_stem(dictionary, verb)
    {
        return Some(vec![NominalWord::plain(format!("{} 김에", stem.attach("는")), "lex.derived_verb")]);
    }
    None
}

fn futari(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let content_tokens = scan.tokens;
    let offset = scan.offset;
    let token = scan.token();
    let honorific_futari = token.is_go_prefix()
        && content_tokens.get(offset + 1).is_some_and(is_futari_token)
        && !content_tokens.get(offset + 2).is_some_and(|next| next.is(pos::SUFFIX));
    if honorific_futari || is_futari_token(token) {
        let futari_len = if honorific_futari { 2 } else { 1 };
        let tomo = content_tokens
            .get(offset + futari_len)
            .is_some_and(|next| next.lemma.as_ref() == "共" && !next.is(pos::VERB));
        if honorific_futari || tomo {
            let base = if honorific_futari { "두 분" } else { "둘" };
            let korean = if tomo { format!("{base} 다") } else { base.to_string() };
            words.push(NominalWord::plain(korean, "lex.futari"));
            return Some(futari_len + usize::from(tomo));
        }
    }
    None
}

fn go_prefix(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let content_tokens = scan.tokens;
    let offset = scan.offset;
    if scan.token().is_go_prefix() && offset + 1 < content_tokens.len() {
        if let Some((word, consumed)) = match_compound_noun_carried(
            scan.dictionary,
            content_tokens,
            offset,
            CarryStage::GoPrefix,
            scan.accepted.as_ref(),
            scan.site,
        ) && offset + consumed == content_tokens.len()
        {
            words.push(word);
            return Some(consumed);
        }
        words.push(NominalWord::plain(String::new(), "nom.drop_honorific_prefix"));
        return Some(1);
    }
    None
}

fn kinship_suffix(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    if let Some(suffix) = scan.next_token()
        && suffix.is(pos::SUFFIX_NOMINAL)
        && let Some(plain) = KINSHIP_PLAIN.get_sym(scan.token().lemma.text().sym())
    {
        let suffix_lemma = suffix.lemma.as_ref();
        if semantic_class::has(suffix_lemma, SemClass::SanChanSuffix) {
            let word = own_error::switched_noun(scan.token(), plain).unwrap_or(plain);
            words.push(NominalWord::plain(word, "lex.kinship"));
            return Some(2);
        }
        if suffix_lemma == "様"
            && let Some(sama_form) = KINSHIP_SAMA.get_sym(scan.token().lemma.text().sym())
        {
            words.push(NominalWord::plain(sama_form, "lex.kinship"));
            return Some(2);
        }
    }
    None
}

fn shop_host_honorific(scan: &WordScan<'_>, _words: &mut Vec<NominalWord>) -> Option<usize> {
    scan.token().is_shop_host_honorific().then_some(1)
}

fn ordinal_after_dai_word(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (korean, consumed) = ordinal_after_dai(scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.native_numeral"));
    Some(consumed)
}

fn push_matched_compound(
    words: &mut Vec<NominalWord>,
    matched: Option<(NominalWord, usize)>,
) -> Option<usize> {
    let (word, consumed) = matched?;
    words.push(word);
    Some(consumed)
}

fn push_compound_beyond_numeral(
    scan: &WordScan<'_>,
    words: &mut Vec<NominalWord>,
    numeral_len: usize,
) -> Option<usize> {
    let matched = match_compound_noun_beyond_numeral(
        scan.dictionary,
        scan.tokens,
        scan.offset,
        numeral_len,
        scan.accepted.as_ref(),
        scan.site,
    );
    push_matched_compound(words, matched)
}

fn push_compound_covering_numeral(
    scan: &WordScan<'_>,
    words: &mut Vec<NominalWord>,
    covered_len: usize,
) -> Option<usize> {
    let matched = match_compound_noun_covering_numeral(
        scan.dictionary,
        scan.tokens,
        scan.offset,
        covered_len,
        scan.accepted.as_ref(),
        scan.site,
    );
    push_matched_compound(words, matched)
}

fn push_ordinal_word(words: &mut Vec<NominalWord>, word: NominalWord, consumed: usize) -> usize {
    words.push(word);
    consumed
}

fn ordinal_numbered(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    if let Some((word, consumed)) =
        ordinal_numbered_word(scan.tokens, scan.offset, OrdinalUnits::Listed)
    {
        let compound_len = push_compound_beyond_numeral(scan, words, consumed);
        return Some(compound_len.unwrap_or_else(|| push_ordinal_word(words, word, consumed)));
    }
    if let Some((word, consumed)) =
        ordinal_numbered_word(scan.tokens, scan.offset, OrdinalUnits::Counter)
    {
        let compound_len = push_compound_covering_numeral(scan, words, consumed);
        return Some(compound_len.unwrap_or_else(|| push_ordinal_word(words, word, consumed)));
    }
    ordinal_head_compound(scan, words)
}

fn ordinal_head_compound(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let head_len = numeral_head_len(scan.tokens, scan.offset);
    if head_len == 0 || !is_ordinal_prefix(scan.token()) {
        return None;
    }
    push_compound_beyond_numeral(scan, words, head_len)
}

fn numeral_lexeme(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let content_tokens = scan.tokens;
    let offset = scan.offset;
    let token = scan.token();
    let starts_numeral_word = token.is(pos::NOUN_NUMERAL)
        || starts_approximate_numeral(content_tokens, offset)
        || starts_person_count_word(content_tokens, offset);
    if starts_numeral_word
        && !is_katakana_numeral_name(content_tokens, offset)
        && let Some(lexeme) = match_numeral_lexeme_carried(
            scan.dictionary,
            content_tokens,
            offset,
            scan.accepted.as_ref(),
        )
    {
        if let Some(compound_len) = push_compound_beyond_numeral(scan, words, lexeme.len) {
            return Some(compound_len);
        }
        let lexeme = with_ordinal_me(content_tokens, offset, lexeme);
        let last_token = &content_tokens[offset + lexeme.len - 1];
        let tight_start = is_arabic_digit_token(token) || unit_attaches_to_digits(content_tokens, offset);
        let tight_end = is_arabic_digit_token(last_token)
            || (lexeme.len == 1
                && tight_start
                && content_tokens.get(offset + 1).is_some_and(is_magnitude_unit));
        words.push(NominalWord {
            korean: lexeme.korean,
            rule_id: lexeme.rule_id,
            kind: lexeme.kind,
            unknown: lexeme.unknown,
            tight_start,
            tight_end,
            ..Default::default()
        });
        return Some(lexeme.len);
    }
    None
}

fn chinese_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (korean, consumed) = chinese_split_name(scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.person_name_reading"));
    Some(consumed)
}

fn korean_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (korean, consumed) = korean_split_name(scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.person_name_reading"));
    Some(consumed)
}

fn body_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    if !token.mark.body_name {
        return None;
    }
    words.push(match user_spelling(scan.dictionary, &token.surface, token) {
        Some(korean) => NominalWord::plain(korean, "lex.user_spelling"),
        None => NominalWord::plain(sino_name_reading(&token.surface)?, "lex.body_name"),
    });
    Some(1)
}

fn suffix_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let name = suffix_name_at(scan.dictionary, scan.tokens, scan.offset)?;
    let user = user_spelling(scan.dictionary, &name.spelling, scan.token());
    let (korean, rule) = user
        .map_or((name.korean, "lex.suffix_name"), |korean| (korean.into(), "lex.user_spelling"));
    let word = if name.has_fused_title { format!("{korean} 님") } else { korean.into_owned() };
    words.push(NominalWord::plain(word, rule));
    Some(name.consumed)
}

fn called_spelling(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let word = whole_katakana_word(scan.tokens, scan.offset)?;
    if !scan.tokens.get(scan.offset + word.len()).is_some_and(is_name_honorific) {
        return None;
    }
    let spelling = joined_surface(word);
    let user = user_spelling(scan.dictionary, &spelling, &word[0]);
    let (korean, rule) = match user {
        Some(korean) => (korean, "lex.user_spelling"),
        None => (called_form(&spelling)?, "lex.called_spelling"),
    };
    words.push(NominalWord::plain(korean, rule));
    Some(word.len())
}

fn compound_noun(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (word, consumed) = match_compound_noun_carried(
        scan.dictionary,
        scan.tokens,
        scan.offset,
        CarryStage::CompoundSlot,
        scan.accepted.as_ref(),
        scan.site,
    )?;
    words.push(word);
    Some(consumed)
}

fn user_spelling<'d>(dictionary: &'d Dictionary, spelling: &str, head: &Token) -> Option<&'d str> {
    let entry = dictionary.lookup(spelling, &head.pos)?;
    let is_user_row = entry.row.is_some_and(|row| row.layer() == RowLayer::Overlay);
    is_user_row.then_some(entry.korean)
}

fn reference_spelling(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let word = whole_katakana_word(scan.tokens, scan.offset)?;
    let spelling = joined_surface(word);
    if let Some(korean) = user_spelling(scan.dictionary, &spelling, &word[0]) {
        words.push(NominalWord::plain(korean, "lex.user_spelling"));
        return Some(word.len());
    }
    let called = scan.dictionary.document_names().and_then(|names| names.called_spelling(&spelling));
    if let Some(name) = called.filter(|_| ends_like_name(scan.tokens, scan.offset + word.len())) {
        words.push(NominalWord::plain(name, "lex.called_spelling"));
        return Some(word.len());
    }
    if matches!(word, [lone] if has_context_gloss(lone)) {
        return None;
    }
    words.push(NominalWord::plain(reference_form(&spelling)?, "lex.reference_spelling"));
    Some(word.len())
}

fn document_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (name, consumed) = document_name_at(scan.dictionary, scan.tokens, scan.offset)?;
    let span = &scan.tokens[scan.offset..scan.offset + consumed];
    words.push(match user_spelling(scan.dictionary, &joined_surface(span), &span[0]) {
        Some(korean) => NominalWord::plain(korean, "lex.user_spelling"),
        None => NominalWord::plain(name, "lex.document_name"),
    });
    Some(consumed)
}

fn unlisted_suffix_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (name, consumed) = unlisted_suffix_name_at(scan.dictionary, scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(name, "lex.unlisted_suffix_name"));
    Some(consumed)
}

fn listed_split_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (name, consumed) = listed_split_name_at(scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(name, "lex.listed_split_name"));
    Some(consumed)
}

fn person_name_context(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let korean = contextual_person_name_reading(scan.dictionary, scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.person_name_context"));
    Some(1)
}

fn sino_suffix(scan: &WordScan<'_>, words: &mut [NominalWord]) -> Option<usize> {
    if scan.offset >= 1
        && let Some(previous) = words.last_mut()
        && (merge_prefixed_head(previous, &scan.tokens[..=scan.offset])
            || merge_sino_suffix(previous, &scan.tokens[scan.offset - 1], scan.token()))
    {
        return Some(1);
    }
    None
}

fn place_suffix(scan: &WordScan<'_>, words: &mut [NominalWord]) -> Option<usize> {
    if scan.offset >= 1
        && let Some(previous) = words.last_mut()
        && merge_place_suffix(previous, &scan.tokens[scan.offset - 1], scan.token())
    {
        return Some(1);
    }
    None
}

fn former_prefix(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let reading = former_prefix_reading(scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(reading, "lex.former_prefix"));
    Some(1)
}

fn sino_prefixed(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (word, consumed) =
        sino_prefixed_word(scan.dictionary, scan.tokens, scan.offset, scan.site)?;
    words.push(word);
    Some(consumed)
}

fn renyou_kata(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    let suffix = scan.next_token()?;
    let HostedNoun { noun, adnominal } = hosted_noun_after(token, suffix)?;
    let stem = if is_renyou_host_of_noun(token, Some(suffix)) {
        kata_host_stem(scan.dictionary, token)
    } else {
        nominal_host_kata_stem(scan.dictionary, token)
    }?;
    let adnominal = match adnominal {
        HostedAdnominal::Present => realize_adnominal(&stem, Tense::NonPast),
        HostedAdnominal::Prospective => realize_prospective(&stem, Tense::NonPast),
    };
    words.push(NominalWord::plain(format!("{adnominal} {noun}"), "lex.renyou_kata"));
    Some(2)
}

fn verb_reading_of(noun: &Token, base: &str) -> Token {
    let mut verb = noun.clone();
    verb.pos = pos!("動詞-一般");
    verb.surface = base.into();
    verb.lemma = base.into();
    verb.orth_base = base.into();
    verb
}

fn kata_host_stem(dictionary: &Dictionary, verb: &Token) -> Option<Stem> {
    let entry = realize_content_word(dictionary, verb)?;
    if !entry.shape.has(GlossShape::PREDICATE) || entry.shape.has(GlossShape::PUNCT) {
        return None;
    }
    Stem::from_entry(entry, entry.kind.unwrap_or(PredKind::Action))
}

fn nominal_host_kata_stem(dictionary: &Dictionary, noun: &Token) -> Option<Stem> {
    if !noun.is(pos::NOUN_COMMON) {
        return None;
    }
    let surface = noun.surface.as_ref();
    let derived = |base: String| kata_host_stem(dictionary, &verb_reading_of(noun, &base));
    verb_bases_of_renyou(surface).into_iter().find_map(derived).or_else(|| {
        let active = derived(godan_base_of_passive_renyou(surface)?)?;
        Some(passive_stem(&active, false, None, None))
    })
}

fn renyou_noun(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    if !matches!(
        renyou_suffix(token, scan.next_token()),
        Some(suffix) if !matches!(suffix, RenyouSuffix::Chuu | RenyouSuffix::Shidai)
    ) && let Some(entry) = renyou_noun_entry(scan.dictionary, token)
    {
        words.push(NominalWord {
            korean: entry.korean.to_owned(),
            spaced: entry.spaced,
            rule_id: "lex.renyou_noun",
            ..Default::default()
        });
        let san_follows = scan
            .tokens
            .get(scan.offset + 1)
            .is_some_and(|next| next.is_lemma(pos::SUFFIX_NOMINAL, "さん"));
        return Some(1 + usize::from(san_follows));
    }
    None
}

fn manner_of_noun_renyou(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let manner = scan.next_token()?;
    if !manner.is(pos::SUFFIX_NOMINAL)
        || !matches!(manner.surface.as_ref(), "ぶり" | "っぷり")
        || !scan.token().surface.chars().any(is_unified_kanji_or_repeat_mark)
    {
        return None;
    }
    let stem = nominal_host_kata_stem(scan.dictionary, scan.token())?;
    let text = format!("{} 모습", realize_adnominal(&stem, Tense::NonPast));
    words.push(NominalWord::plain(text, "lex.renyou_suffix"));
    Some(2)
}

fn renyou_suffix_word(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    if let Some(consumed) = manner_of_noun_renyou(scan, words) {
        return Some(consumed);
    }
    if let Some(suffix) = renyou_suffix(token, scan.next_token())
        && let Some(entry) = realize_content_word(scan.dictionary, token)
        && entry.shape.has(GlossShape::PREDICATE)
        && !entry.shape.has(GlossShape::PUNCT)
        && let Some(stem) = Stem::from_entry(entry, entry.kind.unwrap_or(PredKind::Action))
    {
        let present = realize_adnominal(&stem, Tense::NonPast);
        let past = realize_adnominal(&stem, Tense::Past);
        let text = match suffix {
            RenyouSuffix::Shidai => format!("{present} 대로"),
            RenyouSuffix::Hodai => format!("마음껏 {}", stem.attach("기")),
            RenyouSuffix::Chuu => format!("{present} 중"),
            RenyouSuffix::Machigai => format!("잘못 {past} 것"),
            RenyouSuffix::Sama => format!("{present} 모습"),
            RenyouSuffix::Jouzu => format!("{present} 솜씨"),
            RenyouSuffix::Heta => format!("{present} 데 서툼"),
            RenyouSuffix::Son => format!("{past} 게 손해"),
            RenyouSuffix::Ai | RenyouSuffix::Mutual => format!("서로 {}", stem.attach("기")),
            RenyouSuffix::FreshState => format!("갓 {past}"),
            RenyouSuffix::FreshThing => format!("갓 {past} 거"),
            RenyouSuffix::Excessive => format!("마구 {present} 거"),
            RenyouSuffix::Role => {
                words.push(NominalWord::plain(present, "lex.renyou_role"));
                return Some(1);
            }
        };
        words.push(NominalWord::plain(text, "lex.renyou_suffix"));
        return Some(2);
    }
    None
}

fn adjective_nominal(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    if token.is(pos::ADJECTIVE)
        && token.form.is_plain(JaForm::Stem)
        && let Some(suffix) = scan.next_token()
        && suffix.is(pos::SUFFIX_NOMINAL)
        && let Some(entry) = realize_content_word(scan.dictionary, token)
        && entry.shape.has(GlossShape::PREDICATE)
        && !entry.shape.has(GlossShape::PUNCT)
    {
        let kind = entry.kind.unwrap_or(PredKind::Descriptive);
        if let Some(stem) = Stem::from_entry(entry, kind) {
            words.push(NominalWord::plain(stem.attach_eu("ㅁ"), "lex.adj_nominal"));
            return Some(2);
        }
    }
    None
}

fn latin_run(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let content_tokens = scan.tokens;
    let offset = scan.offset;
    if is_latin_letter_token(scan.token()) {
        let mut run_end = offset + 1;
        while run_end < content_tokens.len()
            && is_latin_letter_token(&content_tokens[run_end])
        {
            run_end += 1;
        }
        let surface = joined_surface(&content_tokens[offset..run_end]).into_owned();
        let synthetic = Token::new(&surface, "名詞-固有名詞-一般", &surface);
        let korean = match realize_content_word(scan.dictionary, &synthetic) {
            Some(entry) => entry.korean.to_owned(),
            None => surface,
        };
        words.push(NominalWord {
            korean,
            rule_id: "lex.latin_run",
            tight_start: true,
            tight_end: true,
            ..Default::default()
        });
        return Some(run_end - offset);
    }
    None
}

fn sino_name_chunk(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (korean, consumed) = sino_name_chunk_at(scan.dictionary, scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.sino_name_chunk").with_kind(WordKind::SinoNameChunk));
    Some(consumed)
}

fn sino_compound_chunk(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let (korean, consumed) = sino_compound_chunk_at(scan.dictionary, scan.tokens, scan.offset)?;
    words.push(NominalWord::plain(korean, "lex.sino_compound_chunk").with_kind(WordKind::SinoNameChunk));
    Some(consumed)
}

fn wago_name(scan: &WordScan<'_>, words: &mut Vec<NominalWord>) -> Option<usize> {
    let token = scan.token();
    if scan.next_token().is_some_and(is_name_honorific)
        && peek_content_word(scan.dictionary, token).is_none()
        && let Some(korean) = wago_name_reading(token)
    {
        words.push(NominalWord::plain(korean, "lex.wago_name"));
        return Some(1);
    }
    None
}
