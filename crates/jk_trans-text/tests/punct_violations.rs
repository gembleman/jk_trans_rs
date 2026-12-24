use std::path::Path;

use jk_trans_text::data_source::install_source_tree;
use jk_trans_text::nfkc::normalize_input;
use jk_trans_text::quote_mark::QuoteSites;
use jk_trans_text::rewrite::{Rewrite, RewriteLog, punct_violations};

const REPOSITORY_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const READING_PAREN_KIND: &str = "reading-paren";
const DIALECT_KIND: &str = "dialect";
const MERGED_KIND: &str = "merged";
const LISP_KIND: &str = "lisp";
const SMALL_VOWEL_KIND: &str = "small-vowel";
const STUTTER_KIND: &str = "stutter";
const READING_PAREN_SENTENCES: [&str; 3] = [
    "平壌（ピョンヤン）に住む",
    "東京（とうきょう）に行く",
    "漢字（かんじ）を書く",
];

struct Rewritten {
    original: &'static str,
    analysis: String,
    records: Vec<Rewrite>,
}

impl Rewritten {
    fn violation_kinds(&self) -> Vec<&'static str> {
        punct_violations(self.original, &self.analysis, &self.records, &QuoteSites::default())
            .into_iter()
            .map(|record| record.kind)
            .collect()
    }

    fn merged_records(&self) -> Vec<&Rewrite> {
        self.records.iter().filter(|record| record.kind == MERGED_KIND).collect()
    }
}

fn rewritten(
    original: &'static str,
    later_edits: impl FnOnce(&mut String, &mut RewriteLog),
) -> Rewritten {
    install_source_tree(Path::new(REPOSITORY_ROOT));
    let mut log = RewriteLog::default();
    let mut analysis = normalize_input(original, &mut log).into_owned();
    later_edits(&mut analysis, &mut log);
    Rewritten { original, analysis, records: log.into_records() }
}

fn replace(
    analysis: &mut String,
    log: &mut RewriteLog,
    kind: &'static str,
    needle: &str,
    with: &str,
) {
    let start = analysis.find(needle).expect("needle in analysis text");
    let end = start + needle.len();
    analysis.replace_range(start..end, with);
    log.record(kind, start, end, with.len());
}

fn drop_reading_paren(analysis: &mut String, log: &mut RewriteLog) {
    let start = analysis.find('(').expect("opening paren after nfkc");
    let end = start + analysis[start..].find(')').expect("closing paren after nfkc") + 1;
    analysis.replace_range(start..end, "");
    log.record(READING_PAREN_KIND, start, end, 0);
}

#[test]
fn reading_paren_merged_with_nfkc_is_not_a_violation() {
    for original in READING_PAREN_SENTENCES {
        let sentence = rewritten(original, drop_reading_paren);
        assert_eq!(sentence.merged_records().len(), 1, "{original}");
        assert_eq!(sentence.violation_kinds(), Vec::<&str>::new(), "{original}");
    }
}

#[test]
fn exemption_survives_a_later_merge() {
    let sentence = rewritten("東京（とうきょう）に行く", |analysis, log| {
        drop_reading_paren(analysis, log);
        replace(analysis, log, DIALECT_KIND, "京に", "京へ");
    });
    assert_eq!(sentence.merged_records().len(), 1);
    assert_eq!(sentence.violation_kinds(), Vec::<&str>::new());
}

#[test]
fn merged_non_exempt_kinds_that_drop_punctuation_still_fail() {
    let sentence = rewritten("そうだ！！", |analysis, log| {
        replace(analysis, log, DIALECT_KIND, "!!", "");
    });
    assert_eq!(sentence.violation_kinds(), vec![MERGED_KIND]);
}

#[test]
fn same_edit_with_an_exempt_kind_is_not_a_violation() {
    let sentence = rewritten("そうだ！！", |analysis, log| {
        replace(analysis, log, READING_PAREN_KIND, "!!", "");
    });
    assert_eq!(sentence.merged_records().len(), 1);
    assert_eq!(sentence.violation_kinds(), Vec::<&str>::new());
}

#[test]
fn lisp_respelling_that_absorbs_a_prolonged_mark_is_not_a_violation() {
    let sentence = rewritten("くださーい、", |analysis, log| {
        replace(analysis, log, LISP_KIND, "くださーい", "ください");
    });
    assert_eq!(sentence.violation_kinds(), Vec::<&str>::new());
}

#[test]
fn lisp_respelling_that_also_drops_other_punctuation_still_fails() {
    let sentence = rewritten("くださーい、", |analysis, log| {
        replace(analysis, log, LISP_KIND, "くださーい、", "ください");
    });
    assert_eq!(sentence.violation_kinds(), vec![LISP_KIND]);
}

#[test]
fn lisp_does_not_fold_the_wave_mark() {
    let sentence = rewritten("くださ〜い", |analysis, log| {
        replace(analysis, log, LISP_KIND, "くださ〜い", "ください");
    });
    assert_eq!(sentence.violation_kinds(), vec![LISP_KIND]);
}

#[test]
fn small_vowel_particle_elongation_may_drop_prolonged_and_wave_marks() {
    for (original, needle) in [("そうだよー、", "よー"), ("そうだよ〜、", "よ〜"), ("そうだよー〜、", "よー〜")] {
        let sentence = rewritten(original, |analysis, log| {
            replace(analysis, log, SMALL_VOWEL_KIND, needle, "よ");
        });
        assert_eq!(sentence.violation_kinds(), Vec::<&str>::new(), "{original}");
    }
}

#[test]
fn small_vowel_elongation_that_also_drops_other_punctuation_still_fails() {
    let sentence = rewritten("そうだよー、", |analysis, log| {
        replace(analysis, log, SMALL_VOWEL_KIND, "よー、", "よ");
    });
    assert_eq!(sentence.violation_kinds(), vec![SMALL_VOWEL_KIND]);
}

#[test]
fn folding_survives_a_later_merge() {
    let sentence = rewritten("くださーい", |analysis, log| {
        replace(analysis, log, LISP_KIND, "くださーい", "ください");
        replace(analysis, log, DIALECT_KIND, "ください", "くれ");
    });
    assert_eq!(sentence.merged_records().len(), 1);
    assert_eq!(sentence.violation_kinds(), Vec::<&str>::new());
}

#[test]
fn merge_that_absorbed_a_folding_kind_still_fails_on_other_punctuation() {
    let sentence = rewritten("くださーい!", |analysis, log| {
        replace(analysis, log, LISP_KIND, "くださーい", "ください");
        replace(analysis, log, DIALECT_KIND, "ください!", "くれ");
    });
    assert_eq!(sentence.violation_kinds(), vec![MERGED_KIND]);
}

#[test]
fn merged_non_folding_kinds_that_drop_a_prolonged_mark_still_fail() {
    let sentence = rewritten("そうだよー", |analysis, log| {
        replace(analysis, log, DIALECT_KIND, "だよ", "だ");
        replace(analysis, log, STUTTER_KIND, "だー", "だ");
    });
    assert_eq!(sentence.merged_records().len(), 1);
    assert_eq!(sentence.violation_kinds(), vec![MERGED_KIND]);
}
