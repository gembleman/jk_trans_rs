use super::super::content::word_stages::ContentRead;
use super::*;
use crate::case_frame::HeadAt;
use crate::transfer::pattern_trace::{self, Outcome, Phase};
use crate::transfer::table_eval;
use crate::transfer::table_eval::columns::{FactsIn, TokensIn};
use crate::transfer::table_eval::handle::{Chosen, ShapeLookup};
use crate::transfer::table_eval::static_tables::{NOMINAL_PATTERN_REF, NominalPatternRowIn};
use crate::transfer::orphan_hosts::fact_cell;
use jk_trans_rules_ir::generate_schema::{CparticleCond, ParticleCond};
use jk_trans_rules_ir::table_ir::fixed::Realization;

mod shidai;

const PATTERN_RULE: &str = "chain.nominal_pattern";

#[derive(Clone, Copy, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
enum NominalLink {
    Genitive,
    Joined,
}

struct NominalPattern<'a> {
    link: NominalLink,
    host_head: &'a Token,
    host_end: usize,
    run: std::ops::Range<usize>,
}

struct SelectedPattern {
    row: &'static str,
    text: &'static str,
}

pub(super) fn interpret(
    input: &NominalHeadInput<'_>,
    read: &mut ContentRead,
) -> Option<NominalChainMatch> {
    let pattern = genitive_pattern(input).or_else(|| joined_pattern(input, read))?;
    shidai::observe(input, &pattern);
    let selected = select_pattern(input, &pattern)?;
    let chain = match pattern.link {
        NominalLink::Genitive => genitive_chain(selected.text),
        NominalLink::Joined => {
            match shidai::ShidaiShape::of_run(&input.tokens[pattern.run.clone()]) {
                Some(shape) => shidai::chain(input, read, &pattern, &selected, shape)?,
                None => joined_chain(read, selected.text)?,
            }
        }
    };
    record_selection(&pattern, selected.row);
    Some(chain)
}

fn genitive_pattern<'a>(input: &NominalHeadInput<'a>) -> Option<NominalPattern<'a>> {
    let NominalHeadInput { origins, tokens, bunsetsu, content_tokens, .. } = *input;
    let [_] = content_tokens else { return None };
    let genitive_at = bunsetsu.content.start.checked_sub(1)?;
    let host_at = genitive_at.checked_sub(1)?;
    let joined_run = host_at..bunsetsu.function.end;
    (tokens.get(genitive_at)?.is_surface(pos::CASE_PARTICLE, "の")
        && origins.run_is_joined(joined_run.clone())
        && origins.run_is_boundary_free(joined_run))
    .then(|| NominalPattern {
        link: NominalLink::Genitive,
        host_head: &tokens[host_at],
        host_end: genitive_at,
        run: bunsetsu.content.start..bunsetsu.function.end,
    })
}

fn joined_pattern<'a>(
    input: &NominalHeadInput<'a>,
    read: &ContentRead,
) -> Option<NominalPattern<'a>> {
    let NominalHeadInput { origins, bunsetsu, content_tokens, .. } = *input;
    let terminal = read.terminal_single?;
    let [.., host_head, _functional] = content_tokens else { return None };
    let functional_at = bunsetsu.content.end.checked_sub(1)?;
    let joined_run = bunsetsu.content.start..bunsetsu.function.end;
    let run_end = shidai::copula_head_end(input.tokens, functional_at, bunsetsu.function.end);
    (terminal >= 1
        && origins.run_is_joined(joined_run.clone())
        && origins.run_is_boundary_free(joined_run))
    .then(|| NominalPattern {
        link: NominalLink::Joined,
        host_head,
        host_end: functional_at,
        run: functional_at..run_end,
    })
}

fn select_pattern(
    input: &NominalHeadInput<'_>,
    pattern: &NominalPattern<'_>,
) -> Option<SelectedPattern> {
    let tokens = input.tokens;
    let head_at = HeadAt::new(tokens, pattern.host_head, pattern.host_end);
    let no_fact = |_: CparticleCond| false;
    let no_class = |_: &str| false;
    let negated_ahead = |cond: ParticleCond| {
        matches!(cond, ParticleCond::HodoNegated) && input.quote_next.next_verb().hodo_negated
    };
    let lookup = NominalPatternRowIn {
        link: pattern.link.into(),
        run: TokensIn::of(&tokens[pattern.run.clone()]),
        host: FactsIn { lemma: None, head: Some(&head_at), fact: &no_fact, class: &no_class },
        follow: fact_cell(&negated_ahead),
    };
    let ShapeLookup::Selected(Chosen { row, .. }) = table_eval::select(NOMINAL_PATTERN_REF, &lookup)
    else {
        return None;
    };
    let Realization::Word(text) = row.out() else { return None };
    Some(SelectedPattern { row: row.id(), text })
}

fn genitive_chain(text: &'static str) -> NominalChainMatch {
    NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: vec![NominalWord::plain(text, PATTERN_RULE)],
        particles: vec![ParticleKind::Dative { personal: false }],
        tail: NominalTail::None,
        rule_id: PATTERN_RULE,
    }
}

fn host_slice(read: &ContentRead) -> Option<&[NominalWord]> {
    let host = &read.words[..read.terminal_single?];
    (!host.iter().any(|word| word.unknown)).then_some(host)
}

fn host_words(read: &mut ContentRead) -> Option<Vec<NominalWord>> {
    let host_len = host_slice(read)?.len();
    let mut words = std::mem::take(&mut read.words);
    words.truncate(host_len);
    Some(words)
}

fn joined_chain(read: &mut ContentRead, text: &'static str) -> Option<NominalChainMatch> {
    Some(NominalChainMatch {
        model_kept_genitive: false,
        spoken_drops_genitive: false,
        effect: ChainEffect::Plain,
        words: host_words(read)?,
        particles: vec![ParticleKind::LikeText(text)],
        tail: NominalTail::None,
        rule_id: PATTERN_RULE,
    })
}

fn record_selection(pattern: &NominalPattern<'_>, row: &str) {
    pattern_trace::record(|record| {
        let link: &'static str = pattern.link.into();
        record
            .phase(Phase::Interpret)
            .event("nominal_pattern")
            .text("row", row)
            .text("link", link)
            .interval("run", pattern.run.start, pattern.run.end)
            .result(Outcome::Selected);
    });
}
