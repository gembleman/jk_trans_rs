use jk_trans_text::hangul::is_hangul_syllable;
use std::ops::Range;

use crate::control::scan_controls;
use crate::kana::transliterate_kana;
use crate::nfkc::normalize_key;
use crate::transfer::tracked_text::{EditSink, Producer, RewriteStage};
use crate::transfer::{FallbackReason, Translation};
use crate::transfer::grammar::nominal_chain::{
    hanja_char_syllable, initial_sound_law, sino_last_resort_reading,
};

const MIDDLE_DOT: &str = "\u{B7}";
const ELONGATION: &str = "~";
const HALFWIDTH_VOICED_MARK: &str = "\u{FF9E}";
const HALFWIDTH_SEMI_VOICED_MARK: &str = "\u{FF9F}";
const HYPHEN: &str = "-";
const YORI: &str = "\u{C694}\u{B9AC}";
const KOTO: &str = "\u{CF54}\u{D1A0}";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LastResortRun {
    pub source: String,
    pub output: String,
}

impl LastResortRun {
    pub fn label(&self) -> String {
        format!("{}=>{}", self.source, self.output)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LastResortReport {
    pub runs: Vec<LastResortRun>,
    pub dropped: u32,
}

impl LastResortReport {
    pub fn replaced_chars(&self) -> usize {
        self.runs.iter().map(|run| run.source.chars().count()).sum()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Kana,
    Kanji,
    Long,
    Iteration,
    Single,
}

fn kind_of(c: char) -> Option<Kind> {
    match c {
        '\u{3041}'..='\u{3096}' | '\u{30A1}'..='\u{30FA}' => Some(Kind::Kana),
        '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '々' => Some(Kind::Kanji),
        '\u{30FC}' => Some(Kind::Long),
        '\u{309D}' | '\u{309E}' | '\u{30FD}' | '\u{30FE}' => Some(Kind::Iteration),
        '\u{3099}'..='\u{309C}' | '\u{309F}' | '\u{30A0}' | '\u{30FB}' | '\u{30FF}' => {
            Some(Kind::Single)
        }
        _ => None,
    }
}

fn is_katakana(c: char) -> bool {
    ('\u{30A1}'..='\u{30FA}').contains(&c)
}

fn fold_rare_kana(c: char) -> char {
    match c {
        'ゐ' | 'ヰ' => 'い',
        'ゑ' | 'ヱ' => 'え',
        'ゕ' | 'ヵ' => 'か',
        'ゖ' | 'ヶ' => 'け',
        'ヷ' => 'ば',
        'ヸ' => 'び',
        'ヹ' => 'べ',
        'ヺ' => 'ぼ',
        other => other,
    }
}

fn single_reading(c: char) -> &'static str {
    match c {
        '\u{3099}' | '\u{309B}' => HALFWIDTH_VOICED_MARK,
        '\u{309A}' | '\u{309C}' => HALFWIDTH_SEMI_VOICED_MARK,
        '\u{309F}' => YORI,
        '\u{30A0}' => HYPHEN,
        '\u{30FB}' => MIDDLE_DOT,
        _ => KOTO,
    }
}

fn starts_with_hangul(text: &str) -> bool {
    text.chars().next().is_some_and(is_hangul_syllable)
}

fn repeated_syllable(text: &str) -> Option<String> {
    text.chars().last().filter(|&c| is_hangul_syllable(c)).map(String::from)
}

fn compatibility_variant(c: char) -> Option<char> {
    let mut buffer = [0u8; 4];
    let normalized = normalize_key(c.encode_utf8(&mut buffer));
    let mut chars = normalized.chars();
    chars.next().filter(|&variant| variant != c && chars.next().is_none())
}

fn hanja_syllable(c: char) -> Option<String> {
    hanja_char_syllable(c)
        .or_else(|| compatibility_variant(c).and_then(hanja_char_syllable))
        .map(str::to_owned)
}

struct Rewriter<'a> {
    chars: &'a [char],
    out: String,
    report: LastResortReport,
    sink: EditSink,
    source_cursor: usize,
}

impl Rewriter<'_> {
    fn previous_syllable(&self, local: &str) -> Option<String> {
        repeated_syllable(local).or_else(|| repeated_syllable(&self.out))
    }

    fn kana_reading(&mut self, run: &str) -> String {
        let folded: String = run.chars().map(fold_rare_kana).collect();
        let reading = transliterate_kana(&folded).unwrap_or_default();
        if reading.is_empty() {
            self.report.dropped += run.chars().count() as u32;
        }
        reading
    }

    fn kanji_syllables(&mut self, run: &str) -> String {
        let mut built = String::new();
        for c in run.chars() {
            let syllable = match c {
                '々' => self.previous_syllable(&built),
                _ => hanja_syllable(c),
            };
            match syllable {
                Some(syllable) => built.push_str(&syllable),
                None => self.report.dropped += 1,
            }
        }
        let word_initial = !self.out.chars().last().is_some_and(is_hangul_syllable);
        match word_initial {
            true => initial_sound_law(&built).unwrap_or(built),
            false => built,
        }
    }

    fn kanji_reading(&mut self, run: &str) -> String {
        sino_last_resort_reading(&normalize_key(run)).unwrap_or_else(|| self.kanji_syllables(run))
    }

    fn iteration_reading(&mut self, run: &str) -> String {
        let mut built = String::new();
        for _ in run.chars() {
            match self.previous_syllable(&built) {
                Some(syllable) => built.push_str(&syllable),
                None => self.report.dropped += 1,
            }
        }
        built
    }

    fn long_mark_reading(&self, start: usize, end: usize) -> String {
        let between_katakana = start > 0
            && is_katakana(self.chars[start - 1])
            && self.chars.get(end).copied().is_some_and(is_katakana);
        match between_katakana {
            true => String::new(),
            false => ELONGATION.to_owned(),
        }
    }

    fn glues_to_punctuation(&self, output: &str) -> bool {
        self.out.ends_with([',', '!', '?']) && starts_with_hangul(output)
    }

    fn replace(&mut self, kind: Kind, start: usize, end: usize) {
        let source: String = self.chars[start..end].iter().collect();
        let mut output = match kind {
            Kind::Kana => self.kana_reading(&source),
            Kind::Kanji => self.kanji_reading(&source),
            Kind::Long => self.long_mark_reading(start, end),
            Kind::Iteration => self.iteration_reading(&source),
            Kind::Single => single_reading(self.chars[start]).to_owned(),
        };
        if self.glues_to_punctuation(&output) {
            output.insert(0, ' ');
        }
        self.out.push_str(&output);
        let producer = match output.is_empty() {
            true => Producer::LastResortDeletion,
            false => Producer::LastResortReplace,
        };
        self.sink.report(producer, self.source_cursor, source.len(), &output);
        self.source_cursor += source.len();
        if kind != Kind::Long || !output.is_empty() {
            self.report.runs.push(LastResortRun { source, output });
        }
    }
}

fn run_end(chars: &[char], start: usize, kind: Kind) -> usize {
    match kind {
        Kind::Single => start + 1,
        _ => start + chars[start..].iter().take_while(|&&c| kind_of(c) == Some(kind)).count(),
    }
}

fn control_char_ranges(text: &str) -> Vec<Range<usize>> {
    let mut char_at = text.char_indices().map(|(byte, _)| byte).chain([text.len()]).enumerate().peekable();
    let mut char_index = |byte: usize| {
        while char_at.next_if(|&(_, at)| at < byte).is_some() {}
        char_at.peek().map_or(0, |&(index, _)| index)
    };
    scan_controls(text)
        .into_iter()
        .map(|(bytes, _)| {
            let start = char_index(bytes.start);
            start..char_index(bytes.end)
        })
        .collect()
}

fn rewrite(text: &str, recording: bool) -> (String, LastResortReport, EditSink) {
    let chars: Vec<char> = text.chars().collect();
    let mut rewriter = Rewriter {
        chars: &chars,
        out: String::with_capacity(text.len()),
        report: LastResortReport::default(),
        sink: EditSink::new(recording),
        source_cursor: 0,
    };
    let mut controls = control_char_ranges(text).into_iter().peekable();
    let mut index = 0;
    while index < chars.len() {
        while controls.next_if(|control| control.start < index).is_some() {}
        if let Some(control) = controls.next_if(|control| control.start == index) {
            let kept = &chars[control.clone()];
            rewriter.out.extend(kept);
            rewriter.source_cursor += kept.iter().map(|c| c.len_utf8()).sum::<usize>();
            index = control.end;
            continue;
        }
        match kind_of(chars[index]) {
            None => {
                rewriter.out.push(chars[index]);
                rewriter.source_cursor += chars[index].len_utf8();
                index += 1;
            }
            Some(kind) => {
                let end = run_end(&chars, index, kind);
                rewriter.replace(kind, index, end);
                index = end;
            }
        }
    }
    (rewriter.out, rewriter.report, rewriter.sink)
}

impl Translation {
    pub fn with_last_resort(mut self) -> Self {
        if self.fallback == Some(FallbackReason::Verbatim)
            || self.text.chars().all(|c| kind_of(c).is_none())
        {
            return self;
        }
        let (text, report, sink) = rewrite(&self.text, self.gloss_sites.is_some());
        let input = std::mem::replace(&mut self.text, text);
        if let Some(sites) = self.gloss_sites.as_mut() {
            let registry = sites.registry_mut();
            registry.record_rewrite(RewriteStage::LastResort, sink, &input, &self.text);
        }
        self.last_resort = report;
        self
    }
}
