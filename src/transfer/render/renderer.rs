use super::*;
use crate::transfer::plan::PolitePlacement;
use crate::data_table::{self, DataTable, Row};
use crate::table_schema::GENITIVE_REFUSING_NOUN;
use crate::token::joined_surface;
use crate::transfer::surface_marks::{LONG_MARK_OUTPUT, is_closing_bracket_punct, is_opening_quotation};

const SOKUON_ONLY_INTERJECTION: &str = "읏";
pub(super) const GENITIVE_JOSA: &str = "의";
const ANY_NEXT: &str = "*";
const WORD_END_NEXT: &str = "$";
const ASCII_ELLIPSIS_TAIL: &str = "..";
const DOT_MARKS: &[char] = &['.', '。'];

fn ends_with_spacing_mark(text: &str) -> bool {
    text.ends_with(',') || (text.ends_with('.') && !text.ends_with(ASCII_ELLIPSIS_TAIL))
}

fn ends_with_abbreviation(text: &str) -> bool {
    text.strip_suffix('.').is_some_and(|name| name.ends_with(|last: char| last.is_ascii_alphabetic()))
}

const JOSA_HOST_MARKS: &[char] = &['%', '`', '"', '\'', '”', '’', '/', '_', '+', '*'];

fn takes_josa_flush(text: &str) -> bool {
    text.chars().next_back().is_some_and(|last| {
        last.is_alphanumeric() || JOSA_HOST_MARKS.contains(&last) || is_closing_bracket_punct(last.encode_utf8(&mut [0; 4]))
    })
}

enum RefusingNext {
    Any,
    WordEnd,
    Josa(&'static str),
}

impl RefusingNext {
    fn follows(&self, rest: &str) -> bool {
        match self {
            Self::Any => true,
            Self::WordEnd => !rest.chars().next().is_some_and(is_hangul_syllable),
            Self::Josa(josa) => rest.starts_with(*josa),
        }
    }
}

struct RefusingNoun {
    noun: &'static str,
    next: RefusingNext,
}

pub(super) fn is_hangul_syllable(character: char) -> bool {
    hangul::Syllable::from_char(character).is_some()
}

pub(super) fn is_hangul_text(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_hangul_syllable)
}

const NEGATION_ADVERB: char = '안';

fn is_dropped_in_stutter(syllable: hangul::Syllable, stands_alone: bool) -> bool {
    use hangul::jong::{B, L, M, N, NH, T};
    match syllable.jong {
        N | NH | L | T => !(stands_alone && syllable.to_char() == NEGATION_ADVERB),
        M | B => !stands_alone,
        _ => false,
    }
}

fn stuttered_syllable(word: &str) -> Option<String> {
    let mut characters = word.chars();
    let first = hangul::Syllable::from_char(characters.next()?)?;
    let stands_alone = !characters.next().is_some_and(is_hangul_syllable);
    let spoken = if is_dropped_in_stutter(first, stands_alone) {
        first.with_jong(hangul::jong::NONE)
    } else {
        first
    };
    Some(spoken.to_char().to_string())
}

fn refusing_noun(row: Row<'static>) -> Result<RefusingNoun, String> {
    let noun = row.cell(0);
    if !is_hangul_text(noun) {
        return Err(row.cell_error(0, "must be a Korean word"));
    }
    let next = match row.cell(1) {
        ANY_NEXT => RefusingNext::Any,
        WORD_END_NEXT => RefusingNext::WordEnd,
        josa if is_hangul_text(josa) => RefusingNext::Josa(josa),
        _ => return Err(row.cell_error(1, "must be *, $ or a Korean word")),
    };
    Ok(RefusingNoun { noun, next })
}

fn load_refusing_nouns() -> Result<Vec<RefusingNoun>, String> {
    data_table::load_rows(&GENITIVE_REFUSING_NOUN)?.into_iter().map(refusing_noun).collect()
}

static REFUSING_NOUNS: DataTable<Vec<RefusingNoun>> = DataTable::new(load_refusing_nouns);

pub(in crate::transfer) fn check_refusing_nouns() -> Result<(), String> {
    REFUSING_NOUNS.check()
}

fn starts_with_genitive_refusing_noun(text: &str) -> bool {
    REFUSING_NOUNS.get().iter().any(|refusing| {
        text.strip_prefix(refusing.noun).is_some_and(|rest| refusing.next.follows(rest))
    })
}

pub(in crate::transfer) use jk_trans_core::transfer::surface_marks::korean_punctuation;

impl<'a> PlanRenderer<'a> {
    pub(super) fn new(options: &'a Options, line: Line<'a>) -> Self {
        const OUTPUT_BYTES_PER_TOKEN: usize = 10;
        Self {
            text: TrackedText::collecting(
                line.tokens().len() * OUTPUT_BYTES_PER_TOKEN,
                options.check_edits,
            ),
            previous: Previous::None,
            options,
            origins: line.origins(),
            sentence_suffix_facts: OnceCell::new(),
            dialogue: false,
            polite_sentence: false,
            spoken_line: line.register().is_spoken(),
            particle_after_ellipsis: false,
            sokuon_stands_alone: false,
            suppress_next_space: false,
            start_shift: 0,
            late_drops: punct::LateDrops::default(),
            retro_mark: None,
            transliterated_node: false,
            kana_tail_active: false,
            node_number: 0,
            part_reads: Vec::new(),
            pending_stutters: Vec::new(),
            tokens: line.tokens(),
            node_span: (0, 0),
            sentence_seal: Default::default(),
            genmiss: Vec::new(),
            generator_misses: 0,
            mark_join: MarkJoin::Spaced,
            genitive_end: None,
            genitive_is_noun_end: false,
            long_marks: 0,
            loanword_dots: 0,
            gap_start: None,
            deferred_insert_end: 0,
        }
    }
}

impl PlanRenderer<'_> {
    pub(super) fn generator_miss(&mut self, inflection: &inflection::Inflection) -> String {
        let frames = super::ir::frames_notation(&inflection.frames());
        eprintln!("jk_trans: sentence ending unknown to the generator {frames}");
        self.generator_misses += 1;
        if self.options.trace {
            self.genmiss.push(format!("#genmiss {frames} | {}", inflection.ending.typed.notation()));
        }
        let (start, end) = self.node_span;
        joined_surface(self.tokens.get(start..end).unwrap_or(&[])).into_owned()
    }

    fn soften_da_before_comma(&mut self) {
        if !self.text.ends_with(',') {
            return;
        }
        let body_len = self.text.len() - 1;
        let start = self.text[..body_len].rfind(' ').map_or(0, |at| at + 1);
        let word = &self.text[start..body_len];
        let Some(stem) = word.strip_suffix('다') else {
            return;
        };
        let Some(last) = stem.chars().last().and_then(hangul::Syllable::from_char) else {
            return;
        };
        if !word.chars().all(|c| hangul::Syllable::from_char(c).is_some())
            || (word.ends_with("니다") && !word.ends_with("아니다"))
            || (last.jong == hangul::jong::N && word != "모른다")
        {
            return;
        }
        let replaced = if word == "모른다" {
            "몰라".to_string()
        } else if let Some(base) = word.strip_suffix("아니다") {
            format!("{base}아니야")
        } else if let Some(base) = word.strip_suffix("이다") {
            format!("{base}{}", hangul::josa(base, "이야", "야"))
        } else if stem.ends_with(['었', '았', '였', '했', '겠']) {
            format!("{stem}어")
        } else {
            let kind = if stem.ends_with(['있', '없']) {
                crate::conjugate::PredKind::Existence
            } else {
                crate::conjugate::PredKind::Descriptive
            };
            crate::conjugate::Stem::new(stem, kind).a_form()
        };
        let old_len = word.len();
        self.text.replace_range(start..body_len, &replaced, Producer::SoftenDa);
        self.start_shift = replaced.len() as isize - old_len as isize;
    }

    pub(super) fn render(&mut self, node: PlanNodeKind) {
        let suppress_space = std::mem::take(&mut self.suppress_next_space);
        match node {
            PlanNodeKind::Word { text, explicitly_spaced, .. } => {
                self.render_word(&text, explicitly_spaced, suppress_space);
            }
            PlanNodeKind::Predicate(predicate) => {
                self.render_predicate_chain(predicate, suppress_space);
            }
            PlanNodeKind::Nominal(chain) => self.render_nominal_chain(chain, suppress_space),
            PlanNodeKind::Punctuation { text, opening, placement } => {
                self.render_punctuation(text, opening, placement);
            }
            PlanNodeKind::QuotedJosa { with_coda, without_coda } => {
                self.render_quoted_josa(with_coda, without_coda);
            }
            PlanNodeKind::ClosingBracketParticles(particles) => self.render_closing_bracket_particles(&particles),
            PlanNodeKind::CommaCopula { with_coda, without_coda, plain_forms } => {
                self.render_comma_copula(with_coda, without_coda, plain_forms);
            }
            PlanNodeKind::StopCopula { with_coda, without_coda } => {
                self.render_stop_copula(with_coda, without_coda);
            }
            PlanNodeKind::PoliteTail { text, placement, fallback } => {
                self.render_polite_tail(text, placement, &fallback, suppress_space);
            }
            PlanNodeKind::Layout(text) if text.is_empty() => self.suppress_next_space = suppress_space,
            PlanNodeKind::Layout(text) => self.render_gap(&text),
            PlanNodeKind::Residual(text) => {
                self.text.push_str(&text);
                self.previous = Previous::Whitespace;
            }
            PlanNodeKind::KanaTail(surface) => self.render_kana_tail(&surface, suppress_space),
            PlanNodeKind::StutterStart { repeat_count, fallback, literal } => {
                self.append_word("", false, suppress_space);
                self.defer_insert_at(self.text.len());
                self.pending_stutters.push(PendingStutter {
                    position: self.text.len(),
                    repeat_count,
                    fallback,
                    literal,
                });
            }
            PlanNodeKind::StutterFiller => {}
        }
    }

    fn trailing_gap(&self) -> Option<usize> {
        let start = self.gap_start.filter(|&start| self.deferred_insert_end <= start)?;
        let tail = self.text.get(start..)?;
        (!tail.is_empty() && tail.chars().all(char::is_whitespace)).then_some(start)
    }

    pub(super) fn defer_insert_at(&mut self, position: usize) {
        self.deferred_insert_end = self.deferred_insert_end.max(position);
    }

    fn render_gap(&mut self, whitespace: &str) {
        if self.trailing_gap().is_none() {
            self.gap_start = Some(self.text.len());
            self.text.push_str(whitespace);
        }
        self.previous = Previous::Whitespace;
    }

    fn dot_token_follows(&self) -> bool {
        let (start, next) = self.node_span;
        start < next
            && !self.origins.gap_before(next)
            && self.tokens.get(next).is_some_and(|token| token.surface.starts_with(DOT_MARKS))
    }

    fn starts_dot_run(&self, mark: &str) -> bool {
        let Some(rest) = mark.strip_prefix(DOT_MARKS) else { return false };
        rest.starts_with(DOT_MARKS) || (rest.is_empty() && self.dot_token_follows())
    }

    fn is_flush_mark(&self, mark: &str) -> bool {
        mark.starts_with(COMMA_MARKS)
            || (mark.starts_with(SENTENCE_END_MARKS_NO_ELLIPSIS) && !self.starts_dot_run(mark))
    }

    fn drop_gap_before_flush_mark(&mut self, mark: &str) {
        let Some(start) = self.trailing_gap() else { return };
        if !self.is_flush_mark(mark) {
            return;
        }
        self.start_shift -= (self.text.len() - start) as isize;
        self.text.truncate_from(start, Producer::GapDrop);
    }

    fn drop_gap_before_josa(&mut self) {
        let Some(start) = self.trailing_gap() else { return };
        if !takes_josa_flush(&self.text[..start]) {
            return;
        }
        self.start_shift -= (self.text.len() - start) as isize;
        self.text.truncate_from(start, Producer::GapDrop);
    }

    fn render_quoted_josa(&mut self, with_coda: &'static str, without_coda: &'static str) {
        self.drop_gap_before_josa();
        let (with_coda, without_coda) = self.speech_style().restyled_josa((with_coda, without_coda));
        let josa = quoted_josa_form(&self.text, with_coda, without_coda);
        if !josa.is_empty() && ends_with_spacing_mark(&self.text) && !ends_with_abbreviation(&self.text) {
            self.text.push(' ');
        }
        self.text.push_str(josa);
        self.previous = Previous::Word;
        self.mark_genitive_end();
    }

    fn render_closing_bracket_particles(&mut self, particles: &[grammar::nominal_chain::ParticleKind]) {
        self.drop_gap_before_josa();
        let speech = self.speech_style();
        fold_chain_particles(&mut self.text, 0, NounEnd::Other, particles, ChainHead::Ordinary, speech);
        self.previous = Previous::Word;
        self.mark_genitive_end();
    }

    fn render_word(&mut self, text: &str, explicitly_spaced: bool, suppress_space: bool) {
        if !self.transliterated_node && matches!(text, "요" | "죠" | "까요") {
            if self.text.ends_with(',') && matches!(self.text[..self.text.len() - 1].chars().last(), Some('요' | '죠')) {
                self.text.truncate_from(self.text.len() - 1, Producer::DupPolite);
                self.start_shift = -1;
                self.late_drops.add(punct::PunctReason::DupPolite, 1);
                return;
            }
            self.soften_da_before_comma();
        }
        self.append_word(text, explicitly_spaced, suppress_space);
    }

    fn render_punctuation(&mut self, text: String, opening: bool, placement: PunctPlacement) {
        if placement == PunctPlacement::BeforeNegation {
            let at = [" 않", " 아니"].iter().filter_map(|word| self.text.rfind(word)).max();
            if let Some(at) = at {
                let mark = korean_punctuation(&text).into_owned();
                self.text.insert_str(at, &mark, Producer::BeforeNegation);
                self.retro_mark = Some(mark);
                return;
            }
        }
        if self.mark_join == MarkJoin::LoanwordDot && !self.text.is_empty() {
            self.loanword_dots += 1;
            if !self.text.ends_with(' ') {
                self.text.push(' ');
            }
            self.previous = Previous::Word;
            self.suppress_next_space = true;
            return;
        }
        let is_middle_dot = !text.is_empty() && text.chars().all(|character| character == '・');
        self.drop_gap_before_flush_mark(&text);
        self.separate_opening_quotation(&text, opening);
        self.separate_item_number(&text);
        self.text.push_str(&korean_punctuation(&text));
        let blank_after_closing = text.is_empty()
            && matches!(self.previous, Previous::Punctuation { opening: false })
            && self.text.ends_with('…');
        if !blank_after_closing {
            self.previous = Previous::Punctuation { opening };
        }
        if is_middle_dot || matches!(self.mark_join, MarkJoin::RangeWave | MarkJoin::SourceTouching) {
            self.suppress_next_space = true;
        }
    }

    fn separate_item_number(&mut self, text: &str) {
        if text.starts_with(|mark| matches!(mark, '①'..='⑳')) && ends_with_spacing_mark(&self.text) {
            self.text.push(' ');
        }
    }

    fn separate_opening_quotation(&mut self, text: &str, opening: bool) {
        let follows_text = matches!(
            self.previous,
            Previous::Word | Previous::Punctuation { opening: false }
        );
        let needs_space = opening
            && !text.is_empty()
            && is_opening_quotation(text)
            && follows_text
            && !self.text.is_empty()
            && !self.text.ends_with(char::is_whitespace);
        if needs_space {
            self.text.push(' ');
        }
    }

    pub(super) fn write_long_mark(&mut self, output_start: usize) {
        if self.text.len() > output_start && !self.text.ends_with(LONG_MARK_OUTPUT) {
            self.text.push(LONG_MARK_OUTPUT);
            self.long_marks += 1;
        }
    }

    fn render_comma_copula(
        &mut self,
        with_coda: &'static str,
        without_coda: &'static str,
        plain_forms: Option<(&'static str, &'static str)>,
    ) {
        let plain_register = plain_forms.is_some()
            && self.register_for(&inflection::Inflection::plain(
                ir::FrameEnding::DECLARATIVE,
                "lex.orphan_comma_copula",
            )) == inflection::Register::Plain;
        let (with_coda, without_coda) = match plain_forms {
            Some(forms) if plain_register => forms,
            _ => (with_coda, without_coda),
        };
        let before_punct = self.text.trim_end_matches(['…', '‥', '⋯', '.', ',', ' ']);
        let form = hangul::josa(before_punct, with_coda, without_coda);
        if self.text.ends_with(',') {
            self.text.push(' ');
        }
        self.text.push_str(form);
        self.previous = Previous::Word;
    }

    fn render_stop_copula(&mut self, with_coda: &'static str, without_coda: &'static str) {
        let before_punct = self
            .text
            .trim_end_matches(['…', '‥', '⋯', '.', '?', '!', '？', '！', '。', ' ']);
        let form = hangul::josa(before_punct, with_coda, without_coda);
        if !self.text.ends_with(' ') {
            self.text.push(' ');
        }
        self.text.push_str(form);
        self.previous = Previous::Word;
    }

    fn render_polite_tail(
        &mut self,
        text: &'static str,
        placement: PolitePlacement,
        fallback: &str,
        suppress_space: bool,
    ) {
        let comma = self.text.ends_with(',');
        self.soften_da_before_comma();
        let trimmed = self.text.trim_end_matches(['…', '‥', '⋯', '―', '─', '—', ',', ' ']);
        let last = trimmed.chars().last();
        let after_punct = matches!(self.previous, Previous::Punctuation { .. });
        let fits = after_punct
            && last.is_some_and(|c| hangul::Syllable::from_char(c).is_some() || c.is_ascii_alphanumeric());
        let attach = placement != PolitePlacement::Detached;
        if attach && after_punct && matches!(last, Some('요' | '죠')) {
            if comma {
                self.drop_polite_comma();
            }
        } else if attach && fits {
            let form = if placement == PolitePlacement::AttachedAfterNoun {
                let (with_coda, without_coda) = match text {
                    "죠" => ("이죠", "죠"),
                    "까요" => ("일까요", "까요"),
                    "네요" => ("이네요", "네요"),
                    "거든요" => ("이거든요", "거든요"),
                    "래요" => ("이래요", "래요"),
                    "인가요" => ("인가요", "인가요"),
                    "고요" => ("이고요", "고요"),
                    _ => ("이에요", "예요"),
                };
                hangul::josa(trimmed, with_coda, without_coda)
            } else {
                text
            };
            if comma && placement == PolitePlacement::Joined {
                self.drop_polite_comma();
            } else if comma && !form.is_empty() && !form.starts_with('?') {
                self.text.push(' ');
            }
            self.text.push_str(form);
            self.previous = Previous::Word;
        } else if !attach && last.is_some() {
            if comma {
                self.text.push(' ');
                self.text.push_str(text);
                self.previous = Previous::Word;
            } else {
                self.append_word(text, false, suppress_space);
            }
        } else {
            self.append_word(fallback, false, suppress_space);
        }
    }

    fn drop_polite_comma(&mut self) {
        self.text.truncate_from(self.text.len() - 1, Producer::DupPolite);
        self.start_shift = -1;
        self.late_drops.add(punct::PunctReason::DupPolite, 1);
    }

    fn render_kana_tail(&mut self, surface: &str, suppress_space: bool) {
        let can_join_previous = self.kana_tail_active
            && matches!(self.previous, Previous::Word)
            && hangul::last_syllable(&self.text).is_some();
        let mut merged = false;
        if can_join_previous
            && let Some(new_text) = kana::append_kana_tail(&self.text, surface)
        {
            self.text.replace_from(last_character_start(&self.text), Producer::KanaTail, new_text);
            merged = true;
        }
        if merged {
            self.kana_tail_active = true;
        } else if !matches!(self.previous, Previous::Word)
            && kana::contains_small_vowel(surface)
        {
            if let Some(korean) = kana::transliterate_kana(surface) {
                self.append_word(&korean, false, suppress_space);
                self.kana_tail_active = true;
            } else {
                self.kana_tail_active = false;
            }
        } else if matches!(self.previous, Previous::None | Previous::Punctuation { opening: true })
            && self.sokuon_stands_alone
            && kana::is_sokuon_run(surface)
        {
            self.append_word(SOKUON_ONLY_INTERJECTION, false, suppress_space);
            self.kana_tail_active = true;
        } else {
            self.kana_tail_active = false;
        }
    }

    pub(super) fn resolve_pending_stutters(&mut self, content_start: usize) -> usize {
        let target_syllable = stuttered_syllable(self.text[content_start..].trim_start());
        let pending = std::mem::take(&mut self.pending_stutters);
        let mut inserted_total = 0usize;
        for entry in pending.into_iter().rev() {
            let text = if entry.literal {
                entry.fallback.unwrap_or_default()
            } else {
                match &target_syllable {
                    Some(syllable) => syllable.repeat(entry.repeat_count),
                    None => entry.fallback.unwrap_or_default(),
                }
            };
            if !text.is_empty() {
                self.text.insert_str(entry.position, &text, Producer::StutterInsert);
                inserted_total += text.len();
            }
        }
        inserted_total
    }

    pub(super) fn mark_genitive_end(&mut self) {
        self.genitive_end = self.text.ends_with(GENITIVE_JOSA).then_some(self.text.len());
    }

    fn drop_genitive_before_bound_noun(&mut self, next: &str) {
        let marked = self.genitive_end.take();
        if marked == Some(self.text.len()) && starts_with_genitive_refusing_noun(next) {
            let kept = self.text.len() - GENITIVE_JOSA.len();
            self.text.truncate_from(kept, Producer::GenitiveDrop);
            self.start_shift = -(GENITIVE_JOSA.len() as isize);
        }
    }

    pub(super) fn append_word(&mut self, text: &str, explicitly_spaced: bool, suppress_space: bool) {
        self.separate_word(text, explicitly_spaced, suppress_space);
        self.text.push_str(text);
        self.previous = Previous::Word;
    }

    pub(super) fn append_tracked_word(
        &mut self,
        word: TrackedText,
        explicitly_spaced: bool,
        suppress_space: bool,
    ) {
        self.separate_word(word.as_str(), explicitly_spaced, suppress_space);
        self.text.append_tracked(word);
        self.previous = Previous::Word;
    }

    fn separate_word(&mut self, text: &str, explicitly_spaced: bool, suppress_space: bool) {
        self.drop_genitive_before_bound_noun(text);
        let needs_space = !suppress_space
            && !self.text.is_empty()
            && !matches!(self.previous, Previous::Whitespace | Previous::None)
            && (explicitly_spaced
                || matches!(self.previous, Previous::Word)
                || matches!(self.previous, Previous::Punctuation { opening: false }));
        let already_separated =
            self.text.ends_with(char::is_whitespace) || text.starts_with(char::is_whitespace);
        if needs_space && !already_separated {
            self.text.push(' ');
        }
    }
}

fn last_character_start(text: &str) -> usize {
    text.char_indices().next_back().map_or(0, |(at, _)| at)
}
