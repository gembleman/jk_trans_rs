use crate::transfer::inflection::InflectionRole;
use crate::transfer::grammar::site::ForceReason;
use crate::transfer::ir::FinalMood;
use crate::token::joined_surface;
use super::*;

type InsistentEnding = (FrameEnding, &'static str, &'static str);

struct InsistentRead<'a, 'i> {
    stem: &'a Stem,
    input: &'a ChainInput<'i>,
    tail: InsistentTail,
    prefix: &'i [Token],
    te_request: bool,
    kudasai: bool,
}

struct MoodProbe<'a> {
    tail: InsistentTail,
    prefix: &'a [Token],
    inner: &'a Inflection,
}

struct EndingProbe<'a, 'i> {
    read: &'a InsistentRead<'a, 'i>,
    bare: FrameEnding,
}

type MoodSubstitution = fn(&MoodProbe) -> Option<FrameEnding>;
type EndingStage = fn(&EndingProbe) -> Option<InsistentEnding>;

static MOOD_SUBSTITUTIONS: [(&str, MoodSubstitution); 3] = [
    ("attempt_imperative", try_keep_attempt_imperative),
    ("plainize_negative_imperative", try_plainize_quote_imperative),
    ("plainize_benefactive_volitional", try_plainize_benefactive_volitional),
];

static INSISTENT_ENDINGS: [(&str, EndingStage); 6] = [
    ("tte_ba", try_tte_ba_ending),
    ("tsuu_no", try_tsuu_no_ending),
    ("ttara", try_ttara_ending),
    ("tsutte_darou", try_tsutte_darou_ending),
    ("tte_n_nara", try_tte_n_nara_ending),
    ("quote_no", try_quote_no_ending),
];

fn is_soft_imperative_na(prefix: &[Token], input: &ChainInput<'_>) -> bool {
    matches!(prefix, [na] if na.is_lemma(pos::FINAL_PARTICLE, "な"))
        && input.content.last().is_some_and(|head| {
            head.is(pos::VERB) && head.form.is_stem_continuative()
        })
}

fn blocks_generic_quote_tail(input: &ChainInput<'_>, tail: InsistentTail, prefix: &[Token]) -> bool {
    let last = prefix.last().or(input.content.last());
    let imperative_quote_question = matches!(tail, InsistentTail::QuoteNo(kind) if ir::is_quote_no_ka(kind))
        && last.is_some_and(|t| t.is(pos::VERB) && t.form.is(JaForm::Imperative));
    let generic_quote_tail = matches!(tail, InsistentTail::TteNnara)
        || matches!(
            tail,
            InsistentTail::QuoteNo(kind)
                if ir::quote_nda_spoken(kind).is_some() || ir::is_quote_no_ka(kind)
        );
    generic_quote_tail
        && !imperative_quote_question
        && last.is_some_and(|t| {
            (t.is(pos::VERB) || t.is(pos::AUX_VERB))
                && matches!(
                    t.form.function,
                    JaForm::Imperative | JaForm::Continuative | JaForm::Conditional | JaForm::Irrealis
                )
        })
}

fn is_declarative_like(bare: FrameEnding) -> bool {
    matches!(bare, FrameEnding::DECLARATIVE | FrameEnding::ASSERTIVE)
}

fn is_imperative_like(bare: FrameEnding) -> bool {
    matches!(bare, FrameEnding::IMPERATIVE | FrameEnding::IMPERATIVE_LITERARY)
}

fn try_keep_attempt_imperative(probe: &MoodProbe) -> Option<FrameEnding> {
    ends_with_attempt_imperative(probe.prefix).then_some(FrameEnding::IMPERATIVE)
}

fn try_plainize_quote_imperative(probe: &MoodProbe) -> Option<FrameEnding> {
    let quote_no_statement = matches!(probe.tail, InsistentTail::QuoteNo(kind) if !ir::is_quote_no_ka(kind));
    (quote_no_statement && probe.inner.ending.typed.aux_mood == Some(AuxMood::Imperative))
        .then_some(FrameEnding::DECLARATIVE)
}

fn try_plainize_benefactive_volitional(probe: &MoodProbe) -> Option<FrameEnding> {
    let mood = probe.inner.ending.typed.aux_mood;
    let volitional_proposal = mood == Some(AuxMood::Volitional)
        && matches!(probe.inner.bare_final_mood(), Some(FinalMood::Propositive | FinalMood::Confirm));
    (mood == Some(AuxMood::Benefactive) || volitional_proposal).then_some(FrameEnding::DECLARATIVE)
}

impl<'a, 'i> InsistentRead<'a, 'i> {
    fn split(
        stem: &'a Stem,
        input: &'a ChainInput<'i>,
        tail: InsistentTail,
        prefix: &'i [Token],
    ) -> Self {
        let (prefix, te_request, kudasai) = match (tail, prefix) {
            (InsistentTail::QuoteNo(_) | InsistentTail::TteNnara, _) => (prefix, false, false),
            (_, [rest @ .., te, kudasai]) if te.is_te_de() && kudasai.lemma.as_ref() == "下さる" => {
                (rest, true, true)
            }
            (_, [rest @ .., te]) if te.is_te_de() => (rest, true, false),
            _ => (prefix, false, false),
        };
        InsistentRead { stem, input, tail, prefix, te_request, kudasai }
    }

    fn parse_inner(
        &self,
        chain_trace: Option<&mut Vec<String>>,
        argument_shift: &mut ArgumentShift,
    ) -> Option<(Stem, Inflection)> {
        let (stem, input, tail, prefix) = (self.stem, self.input, self.tail, self.prefix);
        if self.te_request && prefix.is_empty() {
            return Some((stem.clone(), Inflection::plain(FrameEnding::IMPERATIVE, "chain.insistent_te")));
        }
        if is_soft_imperative_na(prefix, input) && matches!(tail, InsistentTail::TteBa) {
            return Some((stem.clone(), Inflection::plain(FrameEnding::IMPERATIVE, "chain.insistent_na")));
        }
        let mut inner_ctx = input.ctx.clone();
        inner_ctx.prev.suppress_ends_conditional();
        inner_ctx.next.site.without_nominal_head();
        inner_ctx.next.site.forced_terminal(ForceReason::QuoteInner);
        let inner = ChainInput { tokens: prefix, ctx: &inner_ctx, after_token: None, ..input.clone() };
        let (inner_stem, inner_infl) =
            parse_function_chain_carrying(stem, &inner, chain_trace, argument_shift)?;
        Some((inner_stem, self.settle_mood(inner_infl)))
    }

    fn settle_mood(&self, inner: Inflection) -> Inflection {
        if self.te_request {
            return settle_te_prefix(self.prefix, inner);
        }
        let probe = MoodProbe { tail: self.tail, prefix: self.prefix, inner: &inner };
        match MOOD_SUBSTITUTIONS.iter().find_map(|(_, substitution)| substitution(&probe)) {
            Some(base) => Inflection { ending: base.keep_marks(inner.ending), ..inner },
            None => inner,
        }
    }

    fn convert_request(&self, stem: Stem, inflection: Inflection) -> (Stem, Inflection) {
        let ordinary_tail =
            !matches!(self.tail, InsistentTail::QuoteNo(_) | InsistentTail::Ttara | InsistentTail::TteNnara);
        let bare = inflection.ending.bare();
        let plain_mood = is_declarative_like(bare) || is_imperative_like(bare);
        if self.te_request && !self.kudasai && ordinary_tail && plain_mood {
            let (request_stem, polarity) = request_quote_stem(stem, &inflection, self.input, false);
            return (request_stem, Inflection { polarity, ..inflection });
        }
        (stem, inflection)
    }

    fn convert_prohibition(&self, stem: Stem, inflection: Inflection) -> (Stem, Inflection) {
        let prohibitive_tail =
            matches!(self.tail, InsistentTail::TteBa | InsistentTail::TsuuNo | InsistentTail::TsutteDarou { .. });
        if prohibitive_tail && inflection.bare_final_mood() == Some(FinalMood::Prohibitive) {
            let ending = FrameEnding::IMPERATIVE.keep_marks(inflection.ending);
            return (prohibit_stem(&stem), Inflection { ending, ..inflection });
        }
        (stem, inflection)
    }

    fn quote_mood(&self) -> QuoteMood {
        if self.te_request { QuoteMood::Imperative } else { QuoteMood::Declarative }
    }
}

fn try_tte_ba_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::TteBa = probe.read.tail else {
        return None;
    };
    let qmood = if is_declarative_like(probe.bare) {
        probe.read.quote_mood()
    } else if is_imperative_like(probe.bare) {
        QuoteMood::Imperative
    } else {
        return None;
    };
    Some((ir::insistent(qmood), "chain.insistent_tte_ba", "InsistentTteBa"))
}

fn try_tsuu_no_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::TsuuNo = probe.read.tail else {
        return None;
    };
    let qmood = if is_declarative_like(probe.bare) {
        probe.read.quote_mood()
    } else if is_imperative_like(probe.bare) {
        QuoteMood::Imperative
    } else {
        return None;
    };
    Some((ir::insistent(qmood), "chain.insistent_tsuu_no", "InsistentTsuuNo"))
}

fn try_ttara_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::Ttara = probe.read.tail else {
        return None;
    };
    (probe.bare == FrameEnding::DECLARATIVE)
        .then(|| (ir::insistent(QuoteMood::Declarative), "chain.insistent_ttara", "InsistentTtara"))
}

fn godan_e_command_head(read: &InsistentRead) -> bool {
    read.prefix.is_empty()
        && read.input.content.last().is_some_and(|head| {
            head.is(pos::VERB)
                && head.conjugation_type.is(ctype::GODAN)
                && (head.form.is_plain(JaForm::Irrealis) || head.form.is_plain(JaForm::Conditional))
                && head.surface.ends_with(['え', 'け', 'げ', 'せ', 'て', 'ね', 'べ', 'め', 'れ'])
        })
}

fn try_tsutte_darou_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::TsutteDarou { .. } = probe.read.tail else {
        return None;
    };
    let godan_e = if is_declarative_like(probe.bare) {
        godan_e_command_head(probe.read)
    } else if is_imperative_like(probe.bare) {
        true
    } else {
        return None;
    };
    Some((ir::quote_reminder(godan_e), "chain.tsutte_darou", "TsutteDarou"))
}

fn try_tte_n_nara_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::TteNnara = probe.read.tail else {
        return None;
    };
    (probe.bare == FrameEnding::DECLARATIVE)
        .then(|| (ir::relation(Rel::CondDeclarative), "chain.tte_n_nara", "TteNnara"))
}

fn try_quote_no_ending(probe: &EndingProbe) -> Option<InsistentEnding> {
    let InsistentTail::QuoteNo(kind) = probe.read.tail else {
        return None;
    };
    let next = &probe.read.input.ctx.next;
    let spoken_kind = ir::quote_nda_spoken(kind);
    let asks = ir::is_quote_no_ka(kind);
    match probe.bare {
        FrameEnding::DECLARATIVE if spoken_kind.is_some() => {
            let spoken = spoken_kind == Some(true) || next.is_question_punct() || next.punct.punct_run_has_question;
            Some((ir::quote_nda(spoken), "chain.quote_n_da", "QuoteNda"))
        }
        FrameEnding::DECLARATIVE if asks => {
            Some((ir::quote_no_ka(next.is_question_punct()), "chain.quote_no_ka", "QuoteNoKa"))
        }
        FrameEnding::IMPERATIVE | FrameEnding::IMPERATIVE_LITERARY if asks => Some((
            ir::quote_no_ka_imperative(next.is_question_punct()),
            "chain.quote_no_ka_imperative",
            "QuoteNoKaImperative",
        )),
        FrameEnding::DECLARATIVE => Some((kind, "chain.quote_no", "QuoteNo")),
        current if current == ir::only_mood(FrameEnding::DECLARATIVE) && spoken_kind.is_none() && !asks => {
            Some((ir::only_quote_no_of(kind), "chain.only_quote_no", "OnlyQuoteNo"))
        }
        _ => None,
    }
}

pub fn parse_insistent_chain(
    stem: &Stem,
    input: &ChainInput<'_>,
    tail: InsistentTail,
    tail_len: usize,
    chain_trace: Option<&mut Vec<String>>,
    argument_shift: &mut ArgumentShift,
) -> Option<(Stem, Inflection)> {
    let mut chain_trace = chain_trace;
    let whole_prefix = &input.tokens[..input.tokens.len() - tail_len];
    if blocks_generic_quote_tail(input, tail, whole_prefix) {
        return None;
    }
    let read = InsistentRead::split(stem, input, tail, whole_prefix);
    let (new_stem, inflection) = read.parse_inner(chain_trace.as_deref_mut(), argument_shift)?;
    let (new_stem, inflection) = read.convert_request(new_stem, inflection);
    let (new_stem, inflection) = read.convert_prohibition(new_stem, inflection);
    let probe = EndingProbe { read: &read, bare: inflection.ending.bare() };
    let (ending, rule_id, op) = INSISTENT_ENDINGS.iter().find_map(|(_, stage)| stage(&probe))?;
    if let Some(lines) = chain_trace {
        let surface = joined_surface(&input.tokens[input.tokens.len() - tail_len..]);
        lines.push(format!("{surface}→{op}"));
    }
    let polite = inflection.polite || read.kudasai || matches!(tail, InsistentTail::TsutteDarou { polite: true });
    let role = InflectionRole::Plain;
    Some((new_stem, Inflection { ending, polite, rule_id, role, ..inflection }))
}
