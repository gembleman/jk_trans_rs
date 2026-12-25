use std::path::Path;

use super::hit_report::{OverwrittenKind, OverwrittenRow};
use super::phrase_trie::PinnedPhraseKind;
use super::{
    ANY_POS_PREFIX, COLLOCATION_DERIVED, COLLOCATION_DESCRIPTIVE, COLLOCATION_PAST_STATE,
    COLLOCATION_RESULT_STATE, COLLOCATION_RESULTATIVE, CollocationSourceId, CollocationTable,
    CollocationValue,
    CollocationVoice, VoicePhrases, collocation_conj_bits,
    CompactEntry, Dictionary, DictionaryError, NO_WORD_ENTRY, PERSON_PHRASE_POS, PHRASE_POS,
    PLACE_PHRASE_POS, PROMOTE_MARK, PosPrefixId, SortedStrMap, SortedStrSet, TekiBaseRows,
    WordEntry, is_phrase_pos, ADVERBIAL_MARK_PREFIX, ATTESTED_MARK, RowFlags, WordIndex,
};
use crate::conjugate::{ConjOverride, PredKind, conjugation_class_is_ambiguous};
use crate::fast_hash::{HashMap, HashSet};
use crate::gloss_shape::{GlossShape, SentenceMark, is_hangul_words};
use crate::ko_gloss::KoGloss;
use jk_trans_rules_ir::lexicon_rules::CollocationRow;
use jk_trans_text::tsv_rows::{DataRow, data_rows};

#[derive(Clone, Copy)]
struct RowMarks<'a> {
    kind: Option<PredKind>,
    conj: ConjOverride,
    sentence: SentenceMark,
    promote: bool,
    attested: bool,
    adverbial: Option<&'a str>,
}

fn adverbial_form(value: &str) -> Result<&str, &'static str> {
    if value.is_empty() {
        return Err("mark `adv=` needs a value");
    }
    if !is_hangul_words(value) {
        return Err("mark `adv=` value must be Hangul words separated by single spaces");
    }
    Ok(value)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RowSource {
    Builtin,
    User,
}

const SPACED_GLOSS_PREFIX: char = '_';

fn is_spaced_gloss(korean: &str) -> bool {
    korean.starts_with(SPACED_GLOSS_PREFIX)
}

fn stored_gloss(korean: &str) -> &str {
    korean.trim_start_matches(SPACED_GLOSS_PREFIX)
}

type ParsedRow<'a> = (&'a str, &'a str, &'a str, RowMarks<'a>, usize);

struct RowColumns<'a> {
    japanese: &'a str,
    pos: &'a str,
    korean: &'a str,
    mark_column: &'a str,
}

impl<'a> RowColumns<'a> {
    fn split(line: &'a str) -> Result<Self, &'static str> {
        let mut columns = line.split('\t');
        let (Some(japanese), Some(pos), Some(korean)) =
            (columns.next(), columns.next(), columns.next())
        else {
            return Err(COLUMN_COUNT_MESSAGE);
        };
        let mark_column = columns.next();
        if columns.next().is_some() {
            return Err(COLUMN_COUNT_MESSAGE);
        }
        let (japanese, pos) = (japanese.trim(), pos.trim());
        if japanese.is_empty() || pos.is_empty() {
            return Err("japanese and pos columns must not be empty");
        }
        let mark_column = mark_column.map(str::trim).unwrap_or("");
        Ok(Self { japanese, pos, korean, mark_column })
    }
}

#[derive(Default)]
struct ColumnMarks<'a> {
    kind: Option<PredKind>,
    conj: Option<ConjOverride>,
    sentence: Option<SentenceMark>,
    promote: bool,
    attested: bool,
    adverbial: Option<&'a str>,
}

impl<'a> ColumnMarks<'a> {
    fn parse(column: &'a str) -> Result<Self, &'static str> {
        let mut marks = Self::default();
        if !column.is_empty() {
            for part in column.split(':') {
                marks.add(part)?;
            }
        }
        Ok(marks)
    }

    fn add(&mut self, part: &'a str) -> Result<(), &'static str> {
        let repeated = if let Some(value) = part.strip_prefix(ADVERBIAL_MARK_PREFIX) {
            self.adverbial.replace(adverbial_form(value)?).is_some()
        } else {
            match part {
                "v" => self.kind.replace(PredKind::Action).is_some(),
                "a" => self.kind.replace(PredKind::Descriptive).is_some(),
                "reg" => self.conj.replace(ConjOverride::Regular).is_some(),
                "reo" => self.conj.replace(ConjOverride::Reo).is_some(),
                "reu" => self.conj.replace(ConjOverride::Reu).is_some(),
                "fin" => self.conj.replace(ConjOverride::FinishedStem).is_some(),
                "fincop" => self.conj.replace(ConjOverride::FinishedNegatedCopula).is_some(),
                "n" => self.sentence.replace(SentenceMark::Not).is_some(),
                "s" => self.sentence.replace(SentenceMark::Yes).is_some(),
                PROMOTE_MARK => std::mem::replace(&mut self.promote, true),
                ATTESTED_MARK => std::mem::replace(&mut self.attested, true),
                _ => {
                    return Err(
                        "4th column must be `:`-separated marks of `v`/`a`, `reg`/`reo`/`reu`/`fin`/`fincop`, `n`/`s`, `p`, `att` and `adv=<Korean>`",
                    );
                }
            }
        };
        if repeated {
            return Err("4th column repeats a mark kind");
        }
        Ok(())
    }

    fn check_pos(&self, pos: &str) -> Result<(), &'static str> {
        if self.promote && is_phrase_pos(pos) {
            return Err("mark `p` promotes a word row; pos must not be a phrase pos");
        }
        if self.adverbial.is_some() && (self.promote || is_phrase_pos(pos)) {
            return Err("mark `adv=` belongs to a word row; pos must not be a phrase pos");
        }
        Ok(())
    }

    fn resolved(&self) -> RowMarks<'a> {
        RowMarks {
            kind: self.kind,
            conj: self.conj.unwrap_or(ConjOverride::Auto),
            sentence: self.sentence.unwrap_or_default(),
            promote: self.promote,
            attested: self.attested,
            adverbial: self.adverbial,
        }
    }
}

const ADVERBIAL_POS_PREFIXES: [&str; 3] = ["副詞", "接続詞", "連体詞"];

fn is_adverbial_pos(pos: &str) -> bool {
    ADVERBIAL_POS_PREFIXES.iter().any(|prefix| pos.starts_with(prefix))
}

fn spells_same_words(first: &str, second: &str) -> bool {
    let unspaced = |text: &str| text.chars().filter(|ch| !ch.is_whitespace()).collect::<String>();
    unspaced(first) == unspaced(second)
}

fn pos_group(pos: &str) -> &str {
    if is_phrase_pos(pos) { PHRASE_POS } else { pos }
}

fn rows_beaten_by_native_spelling(rows: &[ParsedRow<'_>]) -> Vec<bool> {
    let folded: Vec<bool> = rows
        .iter()
        .map(|(japanese, ..)| crate::nfkc::is_kyujitai_folded(japanese))
        .collect();
    let mut folded_by_headword: HashMap<Box<str>, Vec<(&str, usize)>> = HashMap::default();
    for (index, (japanese, pos, ..)) in rows.iter().enumerate() {
        if folded[index] {
            folded_by_headword
                .entry(crate::nfkc::normalize_key(japanese).into())
                .or_default()
                .push((pos_group(pos), index));
        }
    }
    let mut beaten = vec![false; rows.len()];
    if folded_by_headword.is_empty() {
        return beaten;
    }
    for (index, (japanese, pos, ..)) in rows.iter().enumerate() {
        if folded[index] {
            continue;
        }
        let Some(rivals) = folded_by_headword.get(&*crate::nfkc::normalize_key(japanese)) else {
            continue;
        };
        for &(rival_pos, rival_index) in rivals {
            if rival_pos == pos_group(pos) {
                beaten[rival_index] = true;
            }
        }
    }
    beaten
}

#[derive(Clone, Copy)]
enum RowFilter<'a> {
    AllRows,
    AllRowsStandalone,
    MissingWordsOnly,
    MissingFrom(&'a Dictionary),
}

impl RowFilter<'_> {
    fn verifies_promotion(self) -> bool {
        matches!(self, Self::AllRows)
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LoadCounts {
    pub added: usize,
    pub skipped: usize,
}

const COLUMN_COUNT_MESSAGE: &str = "expected 3 or 4 tab-separated columns";
const AMBIGUOUS_CONJUGATION_MESSAGE: &str = concat!(
    "Korean predicate ends in a stem that is both 르-irregular and 러-irregular; ",
    "mark it `reu`, `reo` or `reg` ",
    "(a `fin` or `fincop` stem cannot carry the mark: write the 다 form)"
);
const AMBIGUOUS_VOICE_MESSAGE: &str =
    "voice phrase ends in a stem that is both 르-irregular and 러-irregular; voice phrases cannot carry a conjugation mark yet";

pub fn check_collocation_conjugations(
    derived_collocations: &[CollocationRow<'_>],
    collocations: &[CollocationRow<'_>],
) -> Result<(), String> {
    let mut violations = collocation_violations(derived_collocations, CollocationTable::Derived);
    violations.extend(collocation_violations(collocations, CollocationTable::Hand));
    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations.join("\n"))
    }
}

fn collocation_violations(rows: &[CollocationRow<'_>], table: CollocationTable) -> Vec<String> {
    let mut violations = Vec::new();
    for row in rows {
        let entry = &row.entry;
        if conjugation_class_is_ambiguous(entry.phrase, ConjOverride::from(entry.conj)) {
            violations.push(format!(
                "{table:?} collocation {:?}/{:?}/{:?} \"{}\": {AMBIGUOUS_CONJUGATION_MESSAGE}",
                row.nouns, row.particles, row.verbs, entry.phrase
            ));
        }
        for voice in [entry.passive, entry.causative, entry.causative_passive] {
            if conjugation_class_is_ambiguous(voice, ConjOverride::Auto) {
                violations.push(format!(
                    "{table:?} collocation {:?}/{:?}/{:?} voice \"{voice}\": {AMBIGUOUS_VOICE_MESSAGE}",
                    row.nouns, row.particles, row.verbs
                ));
            }
        }
    }
    violations
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArenaCompaction {
    Now,
    Later,
}

fn insert_collocation(
    rows: &mut Vec<CollocationValue>,
    table: CollocationTable,
    value: CollocationValue,
) {
    if table == CollocationTable::Hand {
        rows.retain(|row| row.flags & COLLOCATION_DERIVED == 0);
    }
    match rows.iter().position(|row| row.cond == value.cond) {
        Some(index) => rows[index] = value,
        None => rows.push(value),
    }
}

impl Dictionary {
    #[allow(dead_code)]
    pub fn finish_bulk_load(
        &mut self,
        derived_collocations: &[CollocationRow<'_>],
        collocations: &[CollocationRow<'_>],
        sino_verbal_nouns: HashSet<Box<str>>,
        teki_bases: TekiBaseRows,
        teki_hangul: HashSet<Box<str>>,
    ) -> Result<(), String> {
        self.korean_arena
            .compact(&mut self.word_entries, &mut self.phrases);
        self.settle_adverbial_phrases();
        self.words.shrink_to_fit();
        self.korean_arena.shrink_to_fit();
        self.replace_collocations(derived_collocations, collocations)?;
        self.sino_verbal_nouns = SortedStrSet::from_set(sino_verbal_nouns);
        self.teki_bases = SortedStrMap::from_map(teki_bases.hangul_by_hanja);
        self.teki_open_hanja = SortedStrSet::from_set(teki_bases.open_hanja);
        self.teki_hangul = SortedStrSet::from_set(teki_hangul);
        Ok(())
    }

    pub fn replace_collocations(
        &mut self,
        derived_collocations: &[CollocationRow<'_>],
        collocations: &[CollocationRow<'_>],
    ) -> Result<(), String> {
        check_collocation_conjugations(derived_collocations, collocations)?;
        self.collocations.clear();
        self.load_collocations(derived_collocations, CollocationTable::Derived, 0);
        let hand_start = derived_collocations.len();
        self.load_collocations(collocations, CollocationTable::Hand, hand_start);
        Ok(())
    }

    fn load_collocations(
        &mut self,
        rows: &[CollocationRow<'_>],
        table: CollocationTable,
        first_source: usize,
    ) {
        for (index, row) in rows.iter().enumerate() {
            let source = CollocationSourceId::try_from(first_source + index)
                .expect("collocation rows exceed the id range");
            let entry = &row.entry;
            let conj = ConjOverride::from(entry.conj);
            let mut voice_phrases = VoicePhrases::default();
            for (voice, phrase) in [
                (CollocationVoice::Passive, entry.passive),
                (CollocationVoice::Causative, entry.causative),
                (CollocationVoice::CausativePassive, entry.causative_passive),
            ] {
                if !phrase.is_empty() {
                    voice_phrases.set(voice, phrase);
                }
            }
            let mut bits = table.flag_bits();
            if entry.mark.descriptive() {
                bits |= COLLOCATION_DESCRIPTIVE;
            }
            if entry.mark.resultative() {
                bits |= COLLOCATION_RESULTATIVE;
            }
            if entry.mark.past_state() {
                bits |= COLLOCATION_PAST_STATE;
            }
            if entry.mark.result_state() {
                bits |= COLLOCATION_RESULT_STATE;
            }
            bits |= collocation_conj_bits(conj);
            let value = CollocationValue::new(entry.phrase, row.cond, bits, voice_phrases, source);
            for &noun in row.nouns {
                for &particle in row.particles {
                    for &verb in row.verbs {
                        let rows = self
                            .collocations
                            .entry(noun.into())
                            .or_default()
                            .entry(particle.into())
                            .or_default()
                            .entry(verb.into())
                            .or_default();
                        insert_collocation(rows, table, value.clone());
                    }
                }
            }
        }
    }

    #[allow(dead_code)]
    pub fn load_tsv_no_compact(&mut self, text: &str) -> Result<usize, DictionaryError> {
        self.load_tsv_all_rows(text, RowSource::Builtin, ArenaCompaction::Later)
    }

    pub fn load_user_file(&mut self, path: impl AsRef<Path>) -> Result<usize, DictionaryError> {
        let text = std::fs::read_to_string(path).map_err(DictionaryError::Io)?;
        self.load_user_tsv(&text)
    }

    pub fn load_user_tsv(&mut self, text: &str) -> Result<usize, DictionaryError> {
        self.load_tsv_all_rows(text, RowSource::User, ArenaCompaction::Now)
    }

    pub fn load_user_tsv_fill(&mut self, text: &str) -> Result<LoadCounts, DictionaryError> {
        self.load_tsv_inner(
            text,
            RowSource::User,
            ArenaCompaction::Now,
            RowFilter::MissingWordsOnly,
        )
    }

    fn load_tsv_all_rows(
        &mut self,
        text: &str,
        source: RowSource,
        compaction: ArenaCompaction,
    ) -> Result<usize, DictionaryError> {
        self.load_tsv_inner(text, source, compaction, RowFilter::AllRows)
            .map(|counts| counts.added)
    }

    pub fn load_standalone_layer_tsv(&mut self, text: &str) -> Result<usize, DictionaryError> {
        self.load_tsv_inner(
            text,
            RowSource::Builtin,
            ArenaCompaction::Now,
            RowFilter::AllRowsStandalone,
        )
        .map(|counts| counts.added)
    }

    pub fn load_user_tsv_gap(&mut self, text: &str) -> Result<LoadCounts, DictionaryError> {
        let mut gap = self.gap.take().unwrap_or_default();
        let counts = gap.load_tsv_inner(
            text,
            RowSource::User,
            ArenaCompaction::Now,
            RowFilter::MissingFrom(self),
        );
        self.gap = Some(gap);
        counts
    }

    fn row_passes(&self, filter: RowFilter<'_>, japanese: &str, is_phrase: bool) -> bool {
        match filter {
            RowFilter::AllRows | RowFilter::AllRowsStandalone => true,
            RowFilter::MissingWordsOnly => {
                !is_phrase && !self.has_word(&crate::nfkc::normalize_key(japanese))
            }
            RowFilter::MissingFrom(reference) => {
                !is_phrase && !reference.has_word(&crate::nfkc::normalize_key(japanese))
            }
        }
    }

    fn load_tsv_inner(
        &mut self,
        text: &str,
        source: RowSource,
        compaction: ArenaCompaction,
        filter: RowFilter<'_>,
    ) -> Result<LoadCounts, DictionaryError> {
        let estimated_entries = text.lines().count();
        let mut rows: Vec<ParsedRow<'_>> = Vec::with_capacity(estimated_entries);
        for row in data_rows(text) {
            rows.push(self.parse_row(row, source, filter)?);
        }
        self.words.reserve(estimated_entries);
        self.word_entries.reserve(estimated_entries);
        let counts = self.insert_rows(rows, source, filter);
        if compaction == ArenaCompaction::Now {
            self.korean_arena
                .compact(&mut self.word_entries, &mut self.phrases);
            self.settle_adverbial_phrases();
        }
        self.rebuild_kana_names();
        Ok(counts)
    }

    fn parse_row<'a>(
        &self,
        row: DataRow<'a>,
        source: RowSource,
        filter: RowFilter<'_>,
    ) -> Result<ParsedRow<'a>, DictionaryError> {
        let format_error = |message: &str| DictionaryError::Format {
            line: row.number,
            message: message.to_owned(),
        };
        let RowColumns { japanese, pos, korean, mark_column } =
            RowColumns::split(row.text).map_err(format_error)?;
        let column_marks = ColumnMarks::parse(mark_column).map_err(format_error)?;
        column_marks.check_pos(pos).map_err(format_error)?;
        if column_marks.promote && filter.verifies_promotion() {
            self.check_promotion(japanese, pos, korean)
                .map_err(|message| format_error(&message))?;
        }
        let marks = column_marks.resolved();
        if source == RowSource::Builtin
            && conjugation_class_is_ambiguous(stored_gloss(korean), marks.conj)
        {
            return Err(format_error(AMBIGUOUS_CONJUGATION_MESSAGE));
        }
        Ok((japanese, pos, korean, marks, row.number))
    }

    fn insert_rows(
        &mut self,
        rows: Vec<ParsedRow<'_>>,
        source: RowSource,
        filter: RowFilter<'_>,
    ) -> LoadCounts {
        let mut counts = LoadCounts::default();
        let beaten_by_native = rows_beaten_by_native_spelling(&rows);
        for (index, (japanese, pos, korean, marks, line)) in rows.into_iter().enumerate() {
            if !beaten_by_native[index]
                && self.row_passes(filter, japanese, marks.promote || is_phrase_pos(pos))
            {
                let pos = if marks.promote { PHRASE_POS } else { pos };
                self.insert_inner(japanese, pos, korean, marks, source, line);
                counts.added += 1;
            } else {
                counts.skipped += 1;
            }
        }
        counts
    }

    fn check_promotion(
        &self,
        japanese: &str,
        pos_prefix: &str,
        korean: &str,
    ) -> Result<(), String> {
        let japanese = crate::nfkc::normalize_key(japanese);
        let (word_korean, word_spaced) = self
            .known_prefix(pos_prefix)
            .and_then(|prefix| self.load_time_exact_pos_gloss(&japanese, prefix))
            .ok_or_else(|| {
                format!("`{japanese}` promotes `{korean}` but has no effective `{pos_prefix}` word")
            })?;
        if word_korean != stored_gloss(korean) || word_spaced != is_spaced_gloss(korean) {
            let spacing = if word_spaced { "_" } else { "" };
            return Err(format!(
                "`{japanese}` promotes `{korean}`; effective `{pos_prefix}` word is `{spacing}{}`",
                word_korean
            ));
        }
        Ok(())
    }

    fn insert_inner(
        &mut self,
        japanese: &str,
        pos_prefix: &str,
        korean: &str,
        marks: RowMarks<'_>,
        source: RowSource,
        line: usize,
    ) {
        let japanese = crate::nfkc::normalize_key(japanese);
        let japanese: &str = &japanese;
        self.longest_key_chars = self.longest_key_chars.max(japanese.chars().count());
        let order = self.next_order;
        self.next_order = self
            .next_order
            .checked_add(1)
            .expect("dictionary contains too many entries");
        if let Some(origins) = self.row_origins.as_deref_mut() {
            origins.record(order, line);
        }
        let spaced = is_spaced_gloss(korean);
        if is_phrase_pos(pos_prefix) {
            if source == RowSource::User || pos_prefix == PERSON_PHRASE_POS {
                let kind = PinnedPhraseKind::of_pos_prefix(pos_prefix);
                self.pinned_phrases.insert(japanese, kind);
            }
            if source == RowSource::Builtin
                && pos_prefix == PERSON_PHRASE_POS
                && !self.person_phrases.iter().any(|value| &**value == japanese)
            {
                self.person_phrases.push(japanese.into());
            }
            if pos_prefix != PLACE_PHRASE_POS {
                self.place_phrases.retain(|value| &**value != japanese);
            } else {
                if !self.place_phrases.iter().any(|value| &**value == japanese) {
                    self.place_phrases.push(japanese.into());
                }
            }
            let replaced = self.phrases.get(japanese).copied();
            if replaced.is_none() && self.base.phrase(japanese).is_some() {
                self.shadowed_phrases += 1;
            }
            let marks = RowMarks { sentence: marks.sentence.by_key(japanese), ..marks };
            let entry = self.compact_entry(stored_gloss(korean), marks, spaced, order);
            self.phrases.insert(japanese, entry);
            if let Some(old) = replaced {
                self.retire_overwritten(source, japanese, OverwrittenKind::Phrase, &old);
            }
            return;
        }
        self.word_span_filter.insert(japanese);
        let prefix = self.intern_prefix(pos_prefix);
        let word_index = self.words.get_or_insert(japanese);
        let head = self.words.head(word_index);
        let mut cursor = head;
        let mut existing = None;
        while cursor != NO_WORD_ENTRY {
            let index = cursor;
            let word_entry = &mut self.word_entries[index as usize];
            if word_entry.prefix == prefix {
                existing = Some(index);
                break;
            }
            cursor = word_entry.next;
        }

        let marks = if marks.sentence == SentenceMark::Auto && is_adverbial_pos(pos_prefix) {
            RowMarks { sentence: SentenceMark::Adverbial, ..marks }
        } else {
            RowMarks { sentence: marks.sentence.by_key(japanese), ..marks }
        };
        let entry = self.compact_entry(stored_gloss(korean), marks, spaced, order);
        if let Some(index) = existing {
            let old = self.word_entries[index as usize].entry;
            self.forget_adverbial(&old);
            self.word_entries[index as usize].entry = entry;
            self.retire_overwritten(source, japanese, OverwrittenKind::Word(prefix), &old);
            return;
        }
        if self.base_has_prefix(japanese, prefix) {
            self.shadowed_words += 1;
        }

        let index = u32::try_from(self.word_entries.len())
            .expect("dictionary contains more than u32::MAX entries");
        self.word_entries.push(WordEntry {
            entry,
            next: head,
            prefix,
        });
        self.words.set_head(word_index, index);
    }

    fn settle_adverbial_phrases(&mut self) {
        let mut adverbial = Vec::new();
        self.phrases.for_each_phrase(&mut |japanese, entry| {
            let korean = self.korean_arena.get(&entry);
            if !entry.flags.is_sentence_marked() && self.has_adverbial_word(japanese, korean) {
                adverbial.push(japanese.to_owned());
            }
        });
        for japanese in adverbial {
            if let Some(entry) = self.phrases.get_mut(&japanese) {
                let korean = self.korean_arena.get(entry);
                entry.shape = GlossShape::of_marked(korean, SentenceMark::Adverbial);
            }
        }
    }

    fn has_adverbial_word(&self, japanese: &str, gloss: &str) -> bool {
        let hash = WordIndex::hash(japanese);
        let overlay = self
            .overlay_chain(japanese, hash)
            .map(|found| (found.prefix, self.korean_arena.get(&found.entry)));
        let base = self
            .base
            .chain(japanese, hash)
            .map(|found| (found.prefix, self.base.korean(&found.entry)));
        overlay.chain(base).any(|(prefix, korean)| {
            is_adverbial_pos(self.prefix(prefix)) && spells_same_words(korean, gloss)
        })
    }

    fn retire_overwritten(
        &mut self,
        source: RowSource,
        japanese: &str,
        kind: OverwrittenKind,
        old: &CompactEntry,
    ) {
        if source == RowSource::User {
            let row = OverwrittenRow::of(old.order, japanese, kind, self.korean_arena.get(old));
            self.overwritten_rows.push(row);
        }
        self.korean_arena.mark_stale(old.korean_length as usize);
    }

    fn compact_entry(
        &mut self,
        korean: &str,
        marks: RowMarks<'_>,
        spaced: bool,
        order: u32,
    ) -> CompactEntry {
        let (korean_offset, korean_length) = self.korean_arena.push(korean);
        if let Some(form) = marks.adverbial {
            self.adverbial_forms.insert(order, form.into());
        }
        CompactEntry {
            korean_offset,
            korean_length,
            kind: marks.kind,
            conj: marks.conj,
            flags: RowFlags::of(
                spaced,
                marks.adverbial.is_some(),
                marks.attested,
                matches!(marks.sentence, SentenceMark::Not | SentenceMark::Yes),
            ),
            shape: GlossShape::of_marked(korean, marks.sentence),
            ko: KoGloss::of_spelling(korean, marks.kind),
            order,
        }
    }

    fn forget_adverbial(&mut self, replaced: &CompactEntry) {
        if replaced.flags.has_adverbial() {
            self.adverbial_forms.remove(&replaced.order);
        }
    }

    fn known_prefix(&self, prefix: &str) -> Option<PosPrefixId> {
        if prefix == "*" {
            return Some(ANY_POS_PREFIX);
        }
        let index = self.prefixes.iter().position(|value| &**value == prefix)?;
        Some(u32::try_from(index + 1).expect("dictionary contains too many POS prefixes"))
    }

    fn intern_prefix(&mut self, prefix: &str) -> PosPrefixId {
        if let Some(known) = self.known_prefix(prefix) {
            return known;
        }
        self.prefixes.push(prefix.into());
        u32::try_from(self.prefixes.len()).expect("dictionary contains too many POS prefixes")
    }
}
