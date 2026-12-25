use crate::token::{PosClass, pos, CopulaForm};
use crate::transfer::grammar::adverbial_frame::{
    AdverbialFrame, Governor, GovernorFacts, HostContent, NiMark, YouHead, YouHost, YouNiRole, YouNiVerb,
    you_ni_frame,
};
use super::*;

pub mod bakari_not_that;

pub use self::bakari_not_that::bakari_not_that_tail;

#[derive(Clone, Copy)]
pub enum Pat {
    Lemma(PosClass, &'static str),
    LemmaUntagged(PosClass, &'static str),
    Surface(PosClass, &'static str),
    AnySurface(&'static str),
    AnyLemma(&'static str),
    LemmaClass(SemClass),
    LemmaSurface(PosClass, &'static str, &'static str),
    SurfaceClass(PosClass, SemClass),
}

impl Pat {
    fn matches(self, token: &Token) -> bool {
        match self {
            Pat::Lemma(pos, lemma) => token.is_lemma(pos, lemma),
            Pat::LemmaUntagged(pos, lemma) => token.is_lemma_untagged(pos, lemma),
            Pat::Surface(pos, surface) => token.is_surface(pos, surface),
            Pat::AnySurface(surface) => token.surface.as_ref() == surface,
            Pat::AnyLemma(lemma) => token.lemma.as_ref() == lemma,
            Pat::LemmaClass(class) => semantic_class::has_sym(token.lemma.sym(), class),
            Pat::LemmaSurface(pos, lemma, surface) => {
                token.is_lemma(pos, lemma) && token.surface.as_ref() == surface
            }
            Pat::SurfaceClass(pos, class) => {
                token.is(pos) && semantic_class::has_sym(token.surface_sym(), class)
            }
        }
    }
}

pub fn seq_prefix(tokens: &[Token], pats: &[Pat]) -> Option<usize> {
    if tokens.len() < pats.len() {
        return None;
    }
    pats.iter()
        .zip(tokens)
        .all(|(pat, token)| pat.matches(token))
        .then_some(pats.len())
}

pub fn seq_exact(tokens: &[Token], pats: &[Pat]) -> bool {
    tokens.len() == pats.len() && seq_prefix(tokens, pats).is_some()
}

const NAI_TAIL: Pat = Pat::LemmaUntagged(pos::ADJECTIVE_NON_INDEPENDENT, "無い");
const SHIKA: Pat = Pat::Surface(pos::ADVERBIAL_PARTICLE, "しか");
const HOKA: Pat = Pat::AnyLemma("他");
const YORI: Pat = Pat::AnySurface("より");
const HA: Pat = Pat::AnySurface("は");
pub const ONLY_NAI_SHAPES: [&[Pat]; 5] =
    [&[SHIKA, NAI_TAIL], &[HOKA, NAI_TAIL], &[HOKA, HA, NAI_TAIL], &[YORI, HOKA, NAI_TAIL], &[YORI, HOKA, HA, NAI_TAIL]];
const ARU: Pat = Pat::AnyLemma("有る");
pub const ONLY_ARU_SHAPES: [&[Pat]; 5] =
    [&[SHIKA, ARU], &[HOKA, ARU], &[HOKA, HA, ARU], &[YORI, HOKA, ARU], &[YORI, HOKA, HA, ARU]];
pub fn stem_is_potential_text(stem: &Stem) -> bool {
    stem.kind == PredKind::Existence && stem.outer_is_potential()
}

pub fn naku_negated_base(stem: &Stem) -> Option<Stem> {
    lexical_negation_stem(stem, UnknownStem::Moreu)
        .or_else(|| stem_is_potential_text(stem).then(|| negate_stem_layered(stem)))
}

pub fn naku_mo_nai_stem(stem: &Stem) -> Stem {
    let favour = stem.outer_layer().is_some_and(|layer| {
        matches!(layer.op, LayerOp::Benefactive | LayerOp::BenefactiveHonorific)
    });
    if favour {
        return Stem::layered_regular(
            stem,
            Layer::new(
                LayerOp::Potential { sahen: false },
                Join::Prospective { past: false },
                " 수도 있",
                PredKind::Existence,
            ),
        );
    }
    match naku_negated_base(stem) {
        Some(base) => Stem::layered_regular(
            &base,
            Layer::new(
                LayerOp::Negate(NegKind::Copula),
                Join::Adnominal { past: false },
                " 것도 아니",
                PredKind::Descriptive,
            ),
        ),
        None => Stem::layered_regular(
            stem,
            Layer::new(LayerOp::Negate(NegKind::Copula), Join::Go, "지 않는 것도 아니", PredKind::Descriptive),
        ),
    }
}

pub fn naku_ha_nai_stem(stem: &Stem) -> Stem {
    match naku_negated_base(stem) {
        Some(base) => Stem::layered_regular(
            &base,
            Layer::new(
                LayerOp::Negate(NegKind::Copula),
                Join::Adnominal { past: false },
                " 건 아니",
                PredKind::Descriptive,
            ),
        ),
        None if stem.kind == PredKind::Descriptive => Stem::layered_regular(
            stem,
            Layer::phrase(Join::Go, "지 않은 건 아니", PredKind::Descriptive),
        ),
        None => Stem::layered_regular(
            stem,
            Layer::new(LayerOp::Negate(NegKind::Copula), Join::Go, "지 않는 건 아니", PredKind::Descriptive),
        ),
    }
}

pub fn match_naku_ha_mo_nai(tokens: &[Token], ha: &str) -> Option<(usize, bool)> {
    let [naku, particle, rest @ ..] = tokens else {
        return None;
    };
    if !(naku.is_lemma(pos::AUX_VERB, "ない")
        && naku.form.is_plain(JaForm::Continuative)
        && particle.is_surface(pos::BINDING_PARTICLE, ha))
    {
        return None;
    }
    match rest {
        [nai, ..]
            if nai.is_nai_adjective()
                && (nai.form.function.ends_clause() || nai.form == CForm::CONTINUATIVE_SOKUONBIN) =>
        {
            Some((3, false))
        }
        [aru, masu, n, ..]
            if aru.lemma.as_ref() == "有る"
                && aru.form.is_stem_continuative()
                && masu.is_masu()
                && n.is_lemma(pos::AUX_VERB, "ず") =>
        {
            Some((5, true))
        }
        _ => None,
    }
}

pub const PERMISSION: &[Pat] = &[
    Pat::SurfaceClass(pos::CONJUNCTIVE_PARTICLE, SemClass::TeDeSurface),
    Pat::Surface(pos::BINDING_PARTICLE, "も"),
    Pat::LemmaClass(SemClass::TeMoPermissionHead),
];
pub const APPEARANCE: &[Pat] = &[Pat::Lemma(pos::ADJECTIVAL_NOUN_AUX_STEM, "そう-様態")];

pub fn match_ni_iku_kuru(tokens: &[Token]) -> Option<usize> {
    seq_prefix(tokens, &[Pat::Surface(pos::CASE_PARTICLE, "に")])?;
    let head = tokens.get(1)?;
    (is_move_verb(head) && !head.mark.repeated_potential).then_some(2)
}

pub fn match_adjective_ku_ha_nai(tokens: &[Token]) -> Option<(usize, bool)> {
    seq_prefix(
        tokens,
        &[Pat::Surface(pos::BINDING_PARTICLE, "は"), Pat::LemmaUntagged(pos::ADJECTIVE_NON_INDEPENDENT, "無い")],
    )?;
    let nai = tokens.get(1)?;
    match nai.form {
        form if form.is_dictionary_form() || form == CForm::CONTINUATIVE_SOKUONBIN => Some((2, false)),
        CForm::STEM_SA => {
            let sou = tokens.get(2)?;
            sou.is_appearance_sou().then_some((3, true))
        }
        _ => None,
    }
}

pub struct ModalSpan {
    pub len: usize,
    pub polite: bool,
    pub form: NecessityForm,
}

pub(super) fn is_negative_conjecture(token: &Token) -> bool {
    token.is_lemma(pos::AUX_VERB, "まい")
}

fn is_necessity_negation(token: &Token) -> bool {
    is_negation_morpheme(token) || is_negative_conjecture(token)
}

pub fn ends_with_negative_conjecture(span: &[Token]) -> bool {
    span.last().is_some_and(is_negative_conjecture)
}

fn obligation2_form(tokens: &[Token]) -> NecessityForm {
    let starts_with_naito = tokens.first().is_some_and(|a| a.form.is_plain(JaForm::Terminal));
    if starts_with_naito { NecessityForm::Naito } else { NecessityForm::Nakya }
}

fn obligation_form(tokens: &[Token]) -> NecessityForm {
    let by_ba = tokens.get(1).is_some_and(|b| b.is_surface(pos::CONJUNCTIVE_PARTICLE, "ば"));
    if by_ba { NecessityForm::Nakereba } else { NecessityForm::Nakute }
}

pub fn nakya_span(tokens: &[Token], host: Option<&Token>) -> Option<ModalSpan> {
    let len = nakya_nakucha_len(tokens, host)?;
    Some(ModalSpan { len, polite: false, form: NecessityForm::Nakya })
}

pub fn match_obligation2(tokens: &[Token], host: Option<&Token>) -> Option<ModalSpan> {
    let first_len = obligation2_trigger_len(tokens, host)?;
    let form = obligation2_form(tokens);
    let rest = &tokens[first_len..];
    if let [ike, nai, ..] = rest
        && is_ikeru_or_naru(ike, IkaForm::Accept)
        && ((nai.is(pos::AUX_VERB) && semantic_class::has_exact_lemma(nai, SemClass::NaiNuZuLemma))
            || is_negative_conjecture(nai))
    {
        return Some(ModalSpan { len: first_len + 2, polite: false, form });
    }
    if let [ike, masu, n, ..] = rest
        && is_ikeru_or_naru(ike, IkaForm::Accept)
        && masu.is_masu()
        && masu.form.is_plain(JaForm::Irrealis)
        && (n.is_zu_n() || is_negative_conjecture(n))
    {
        return Some(ModalSpan { len: first_len + 3, polite: true, form });
    }
    if let [dame, ..] = rest
        && dame.is_lemma(pos::NOUN, "駄目")
    {
        return Some(ModalSpan { len: first_len + 1, polite: false, form });
    }
    None
}

pub fn match_obligation(tokens: &[Token], host: Option<&Token>) -> Option<ModalSpan> {
    let naru_offset = obligation_trigger_len(tokens, host)?;
    let form = obligation_form(tokens);
    let naru = tokens.get(naru_offset)?;
    let after = tokens.get(naru_offset + 1)?;
    if !is_ikeru_or_naru(naru, IkaForm::accept_when(after.surface.as_ref() == "ん")) {
        return None;
    }
    if is_necessity_negation(after) {
        return Some(ModalSpan { len: naru_offset + 2, polite: false, form });
    }
    if after.is_masu() {
        let negation = tokens.get(naru_offset + 2)?;
        if is_necessity_negation(negation) {
            return Some(ModalSpan { len: naru_offset + 3, polite: true, form });
        }
    }
    None
}

pub fn match_prohibition(tokens: &[Token]) -> Option<ModalSpan> {
    let n = prohibition_trigger_len(tokens)?;
    let second = tokens.get(n)?;
    let followed_by_n = tokens.get(n + 1).is_some_and(|after| after.surface.as_ref() == "ん");
    if is_ikeru_or_naru(second, IkaForm::accept_when(followed_by_n)) {
        let after = tokens.get(n + 1)?;
        if is_necessity_negation(after) {
            return Some(ModalSpan { len: n + 2, polite: false, form: NecessityForm::Tewa });
        }
        if after.is_masu() {
            let negation = tokens.get(n + 2)?;
            if is_necessity_negation(negation) {
                return Some(ModalSpan { len: n + 3, polite: true, form: NecessityForm::Tewa });
            }
        }
        return None;
    }
    if second.lemma.as_ref() == "駄目" {
        if let Some(copula) = tokens.get(n + 1)
            && copula.is_da_or_desu_aux()
        {
            let polite = copula.has_desu_lemma();
            return Some(ModalSpan { len: n + 2, polite, form: NecessityForm::Tewa });
        }
        let turns_into = tokens.get(n + 1).is_some_and(|after| after.is_surface(pos::CASE_PARTICLE, "に"));
        if !turns_into {
            return Some(ModalSpan { len: n + 1, polite: false, form: NecessityForm::Tewa });
        }
    }
    None
}

pub struct AppearanceCopula {
    pub len: usize,
    pub past: bool,
    pub polite: bool,
}

pub fn appearance_copula(tokens: &[Token], cursor: usize) -> Option<AppearanceCopula> {
    let first = tokens.get(cursor)?;
    let plain_da = first.is_copula(CopulaForm::Plain);
    if plain_da || first.is_dialect_copula() {
        return Some(AppearanceCopula { len: 1, past: false, polite: false });
    }
    if first.is_copula(CopulaForm::Polite) {
        return Some(AppearanceCopula { len: 1, past: false, polite: true });
    }
    if first.is_copula(CopulaForm::PlainPast) {
        if appearance_past_ta(tokens, cursor + 1) {
            return Some(AppearanceCopula { len: 2, past: true, polite: false });
        }
        return None;
    }
    if first.is_copula(CopulaForm::PolitePast) {
        if appearance_past_ta(tokens, cursor + 1) {
            return Some(AppearanceCopula { len: 2, past: true, polite: true });
        }
        return None;
    }
    None
}

fn appearance_past_ta(tokens: &[Token], idx: usize) -> bool {
    let Some(ta) = tokens.get(idx) else { return false };
    is_ta_aux_plain_terminal(ta)
        || (is_past_ta_rentai(tokens, idx)
            && tokens.get(idx + 1).is_some_and(is_no_nominalizer_or_final_surface))
}

fn is_no_nominalizer_or_final_surface(token: &Token) -> bool {
    is_nominalizer_no(token) || (token.is(pos::FINAL_PARTICLE) && token.surface.as_ref() == "の")
}

pub fn seeming_head(tokens: &[Token], cursor: usize) -> Option<bool> {
    let head = tokens.get(cursor)?;
    if !(head.is(pos::ADJECTIVAL_NOUN_AUX_STEM)
        && semantic_class::has_exact_lemma(head, SemClass::QuoteCueResemblanceStem))
    {
        return None;
    }
    Some(head.lemma.as_ref() == "様")
}

const ADVERBIAL_NI_FORM: CForm = CForm::CONTINUATIVE_NI;
const LIKENESS_NI_KANA: &str = "ゴトク";

fn host_verb_in_class(input: &ChainInput<'_>, state: &ChainState, class: SemClass) -> bool {
    last_token_before(input, state.cursor)
        .is_some_and(|verb| verb.is(pos::VERB) && semantic_class::has_base(&verb.lemma, class))
}

fn is_attributed_manner(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let has_subject = input.ctx.prev.previous_nominal_ga_content_last_token.is_some()
        || input.ctx.prev.previous_nominal_bare_no();
    let next_is_predicate = input.ctx.next.kind() == Some(BunsetsuKind::Predicate);
    has_subject
        && !next_is_predicate
        && host_verb_in_class(input, state, SemClass::AttributedMannerVerb)
}

pub struct SeemingFrom {
    pub stem: Stem,
    pub consumed: usize,
    pub frame: AdverbialFrame,
    pub quote_len: usize,
}

const SEEMING_SIMILE_LEN: usize = 2;

struct SeemingSite<'a> {
    input: &'a ChainInput<'a>,
    state: &'a ChainState,
    stem: &'a Stem,
    has_ni: bool,
}

impl SeemingSite<'_> {
    fn surface_past(&self) -> bool {
        self.state.tense.effective() == Tense::Past
    }

    fn reading_past(&self) -> bool {
        self.state.tense.reading() == Tense::Past
    }

    fn head_len(&self) -> usize {
        1 + usize::from(self.has_ni)
    }

    fn potential(&self) -> bool {
        self.state.stem.outer_is_potential()
    }

    fn progressive(&self) -> bool {
        self.state.last == ChainTag::Progressive
    }

    fn adnominal_phrase(&self, text: &'static str) -> Stem {
        let join = Join::Adnominal { past: self.surface_past() };
        let layer = Layer::phrase(join, text, PredKind::Descriptive);
        Stem::layered_regular(self.stem, layer).with_closed()
    }

    fn host(&self) -> YouHost {
        let content = if self.state.stem.kind == PredKind::Action {
            HostContent::Verb
        } else {
            HostContent::Stative
        };
        YouHost {
            content,
            negative: self.state.polarity == Polarity::Negative,
            potential: self.potential(),
            past: self.reading_past(),
            progressive: self.progressive(),
            polite: self.state.polite,
            copula_continuative: false,
            sets_standard: host_verb_in_class(self.input, self.state, SemClass::StandardSettingVerb),
            states_absence: last_token_before(self.input, self.state.cursor)
                .is_some_and(Token::is_nonexistence_adjective)
                && !self.input.ctx.prev.previous_nominal_mo(),
            knowledge_state: self.names_knowledge_state(),
            key_verb_acts: self.progressive_over_action(),
            simile_marked: self.input.ctx.before.simile_adverb(),
            likens: self.marked_likeness() || self.likens(),
        }
    }

    fn marked_likeness(&self) -> bool {
        let ni = self.input.tokens.get(self.state.cursor + 1);
        ni.is_some_and(|ni| ni.kana.as_ref() == LIKENESS_NI_KANA)
    }

    fn host_verb(&self) -> Option<YouNiVerb<'_>> {
        if self.state.stem.kind != PredKind::Action {
            return None;
        }
        match &self.input.content[..] {
            [.., noun, suru] if suru.lemma_base() == "為る" => Some(YouNiVerb::of(noun)),
            [.., verb] if verb.is(pos::VERB) => Some(YouNiVerb::of(verb)),
            _ => None,
        }
    }

    fn next_governs(&self, role: YouNiRole) -> bool {
        self.input.ctx.next.kind() == Some(BunsetsuKind::Predicate)
            && self.input.next_first().is_some_and(|first| YouNiVerb::of(first).takes(role))
    }

    fn likens(&self) -> bool {
        if self.next_governs(YouNiRole::Aims) || self.made_clear_to_someone() {
            return false;
        }
        let voices = &self.input.tokens[..self.state.cursor];
        if voices.iter().any(Token::is_causative_aux) {
            return false;
        }
        let passive = voices.iter().any(Token::is_passive_aux);
        let role = match (self.next_governs(YouNiRole::Orders), passive) {
            (true, true) => return false,
            (true, false) => YouNiRole::LikensSaying,
            (false, true) => YouNiRole::LikensPassive,
            (false, false) if self.input.ctx.next.is_comma() => YouNiRole::LikensComma,
            (false, false) => YouNiRole::Likens,
        };
        self.host_verb().is_some_and(|verb| verb.takes(role))
    }

    fn made_clear_to_someone(&self) -> bool {
        let ctx = &self.input.ctx;
        (ctx.scope.agent_ni_before || ctx.prev.previous_nominal_ni_mo())
            && host_verb_in_class(self.input, self.state, SemClass::UnderstandKnowVerb)
    }

    fn ordered(&self) -> bool {
        self.next_governs(YouNiRole::Orders)
            && self.input.tokens.len() == self.state.cursor + self.head_len()
            && self.host_verb().is_some_and(|verb| {
                let manner = verb.takes(YouNiRole::LikensSaying) && !self.next_governs(YouNiRole::Aims);
                !manner && !verb.takes(YouNiRole::AimsSaying)
            })
    }

    fn progressive_over_action(&self) -> bool {
        const STATE_LAYERS: [LayerOp; 2] = [LayerOp::Progressive, LayerOp::Resultative];
        STATE_LAYERS
            .into_iter()
            .find_map(|op| self.state.stem.without_outer_layer(op))
            .is_some_and(|inner| inner.kind == PredKind::Action)
    }

    fn names_knowledge_state(&self) -> bool {
        self.input.content.last().is_some_and(|key_verb| {
            key_verb.is(pos::VERB)
                && semantic_class::has_sym(key_verb.lemma.sym(), SemClass::PcIsCognitionProgressive)
        })
    }

    fn head(&self) -> YouHead {
        let ni = if self.has_ni {
            NiMark::Separate
        } else if bare_marked_you(self.input, self.state.cursor) {
            NiMark::Fused
        } else {
            NiMark::Absent
        };
        YouHead { ni }
    }

    fn quoted(&self) -> bool {
        let quote_cue = SemClass::PatternTteToLemma;
        self.input
            .tokens
            .get(self.state.cursor + self.head_len())
            .is_some_and(|token| {
                semantic_class::has_exact_lemma(token, quote_cue) || token.is_tte_surface_quote()
            })
    }

    fn quote_extended(&self) -> bool {
        let after_particle = self.state.cursor + self.head_len() + 1;
        self.input.tokens.get(after_particle..).is_some_and(|rest| !rest.iter().all(quote::is_quote_tone))
    }

    fn says_passively(&self) -> bool {
        self.input.ctx.next.is_say_passive()
    }

    fn governor(&self) -> Governor {
        let next = &self.input.ctx.next;
        let predicate_follows = next.kind() == Some(BunsetsuKind::Predicate);
        let first = self.input.next_first().filter(|_| predicate_follows);
        let lemma = first.map(|token| token.lemma.as_ref());
        let facts = GovernorFacts {
            wishes: first.is_some_and(Token::has_wish_lemma),
            perceives: self.perceives(first),
            becomes: lemma == Some("成る"),
            makes: lemma == Some("為る"),
            causes: super::voice::next_is_causative_result_suru(self.input),
            unmet: self.input.ctx.next.main_predicate_unmet(),
            directs: self.input.ctx.next.main_predicate_directs(),
            passive: self.input.ctx.next.main_predicate_passive(),
            addressed: self.input.ctx.next.main_predicate_addressed(),
            quoted: self.quoted() || self.says_passively() || self.ordered(),
            says: self.input.ctx.next.quote.licenses_tte_quote(),
            quote_extended: self.quote_extended(),
            predicate_follows,
        };
        Governor::of_facts(next, facts)
    }

    fn perceives(&self, first: Option<&Token>) -> bool {
        first.is_some_and(|token| {
            token.has_perceive_lemma() || (!self.quoted() && token.lemma.as_ref() == "思う")
        })
    }

    fn render(&self, frame: AdverbialFrame) -> SeemingFrom {
        match frame {
            AdverbialFrame::Comparison => self.simile(self.head_len()),
            AdverbialFrame::Manner => self.attributed_manner(),
            AdverbialFrame::Likeness => self.likeness(),
            AdverbialFrame::Purpose => self.purpose(false),
            AdverbialFrame::Wish => self.purpose(true),
            AdverbialFrame::QuotedWish => self.quoted_wish(),
            AdverbialFrame::Directive => self.directive(),
            AdverbialFrame::Become | AdverbialFrame::Make => self.passthrough(frame),
        }
    }

    fn seeming(&self, stem: Stem, consumed: usize, frame: AdverbialFrame) -> SeemingFrom {
        let rest = self.input.tokens.get(self.state.cursor + consumed..);
        let quote_len = rest.map_or(0, trailing_quote_particle_len);
        SeemingFrom { stem, consumed, frame, quote_len }
    }

    fn simile(&self, consumed: usize) -> SeemingFrom {
        let stem = self.adnominal_phrase(if self.states_impression() { " 것" } else { " 것처럼" });
        self.seeming(stem, consumed, AdverbialFrame::Comparison)
    }

    fn states_impression(&self) -> bool {
        self.input.next_first().is_some_and(Token::states_impression)
    }

    fn attributed_manner(&self) -> SeemingFrom {
        let stem = self.adnominal_phrase(" 대로");
        self.seeming(stem, SEEMING_SIMILE_LEN, AdverbialFrame::Manner)
    }

    fn purpose(&self, wish: bool) -> SeemingFrom {
        let text = if wish { "기를" } else { "도록" };
        let layer = Layer::phrase(Join::Go, text, self.stem.kind);
        let stem = Stem::layered(self.stem, layer).with_closed();
        let frame = if wish { AdverbialFrame::Wish } else { AdverbialFrame::Purpose };
        self.seeming(stem, self.head_len(), frame)
    }

    fn likeness(&self) -> SeemingFrom {
        let layer = Layer::phrase(Join::Go, "듯이", self.stem.kind);
        let stem = Stem::layered(self.stem, layer).with_closed();
        self.seeming(stem, self.head_len(), AdverbialFrame::Likeness)
    }

    fn quoted_wish(&self) -> SeemingFrom {
        let layer = Layer::phrase(Join::Go, "기를 바라", PredKind::Action);
        let stem = Stem::layered(self.stem, layer);
        self.seeming(stem, self.head_len(), AdverbialFrame::QuotedWish)
    }

    fn asked_favor(&self) -> Option<Stem> {
        let base = &self.state.stem;
        last_token_before(self.input, self.state.cursor)
            .filter(|giving| giving.is_lemma(pos::VERB, "呉れる"))?;
        let favor = base.text.strip_suffix('주')?.trim_end();
        let asked = Layer::phrase(Join::Text, " 달", PredKind::Action);
        Some(Stem::layered_text_over(base, favor, PredKind::Action, asked))
    }

    fn directive(&self) -> SeemingFrom {
        let stem = if self.host().lacks_imperative() {
            Stem::layered(self.stem, Layer::phrase(Join::Go, "도록 하", PredKind::Action))
        } else if self.state.polarity == Polarity::Negative {
            prohibit_stem(&self.state.stem)
        } else if let Some(favor) = self.asked_favor() {
            favor
        } else {
            self.state.stem.clone()
        };
        self.seeming(stem, self.head_len(), AdverbialFrame::Directive)
    }

    fn passthrough(&self, frame: AdverbialFrame) -> SeemingFrom {
        self.seeming(self.stem.clone(), self.head_len(), frame)
    }
}

pub fn seeming_adverbial_from(input: &ChainInput<'_>, state: &ChainState) -> Option<SeemingFrom> {
    let is_you = seeming_head(input.tokens, state.cursor)?;
    let has_ni = input
        .tokens
        .get(state.cursor + 1)
        .is_some_and(|ni| ni.is_da_aux() && ni.form == ADVERBIAL_NI_FORM);
    let stem = if state.polarity == Polarity::Negative {
        negate_stem_layered(&state.stem)
    } else {
        state.stem.clone()
    };
    let site = SeemingSite { input, state, stem: &stem, has_ni };
    if is_you {
        return you_adverbial(&site);
    }
    Some(site.simile(SEEMING_SIMILE_LEN))
}

fn you_adverbial(site: &SeemingSite) -> Option<SeemingFrom> {
    let host = site.host();
    let manner = site.has_ni
        && !host.past
        && !host.progressive
        && is_attributed_manner(site.input, site.state);
    if manner {
        return Some(site.render(AdverbialFrame::Manner));
    }
    let frame = you_ni_frame(host, site.governor(), site.head())?;
    Some(site.render(frame))
}

fn bare_marked_you(input: &ChainInput<'_>, cursor: usize) -> bool {
    let token = &input.tokens[cursor];
    input.tokens.len() == cursor + 1
        && token.is_surface(pos::ADJECTIVAL_NOUN_AUX_STEM, "よう")
        && token.form == ADVERBIAL_NI_FORM
}

pub fn quote_mood_from_conjugation(head_cform: Option<CForm>) -> Option<QuoteMood> {
    if head_cform.is_some_and(|form| form.is(JaForm::Imperative)) {
        Some(QuoteMood::Imperative)
    } else if head_cform.is_some_and(|form| form.is(JaForm::Volitional)) {
        Some(QuoteMood::Propositive)
    } else {
        None
    }
}

pub struct QuoteTail {
    pub has_ka: bool,
    pub is_tte: bool,
    pub followed_by_iu: bool,
    pub consumed: usize,
}

pub fn quote_tail_from(tokens: &[Token], cursor: usize) -> Option<QuoteTail> {
    quote_tail_from_inner(tokens, cursor, false)
}

pub fn quote_tail_from_connective_to(tokens: &[Token], cursor: usize) -> Option<QuoteTail> {
    quote_tail_from_inner(tokens, cursor, true)
}

fn quote_tail_from_inner(
    tokens: &[Token],
    cursor: usize,
    allow_connective_to: bool,
) -> Option<QuoteTail> {
    let rest = &tokens[cursor..];
    if rest.is_empty() {
        return None;
    }
    let mut index = 0;
    let has_ka = rest[0].is_surface(pos::FINAL_PARTICLE, "か");
    if has_ka {
        index += 1;
    }
    let particle = rest.get(index)?;
    let is_tte = if particle.is_surface(pos::CASE_PARTICLE, "と")
        || (allow_connective_to && particle.is_surface(pos::CONJUNCTIVE_PARTICLE, "と"))
    {
        false
    } else if particle.is_surface(pos::ADVERBIAL_PARTICLE, "って") {
        true
    } else {
        return None;
    };
    index += 1;
    if index == rest.len() {
        return Some(QuoteTail {
            has_ka,
            is_tte,
            followed_by_iu: false,
            consumed: index,
        });
    }
    let iu = rest.get(index)?;
    if index + 1 == rest.len() && iu.is_say_verb() {
        return Some(QuoteTail {
            has_ka,
            is_tte,
            followed_by_iu: true,
            consumed: index + 1,
        });
    }
    None
}

pub fn quote_verb_licenses_tte(content_tokens: &[Token]) -> bool {
    let Some(head) = content_tokens.first() else {
        return false;
    };
    if semantic_class::has_any_text(
        head.lemma.text(),
        &[SemClass::QuoteVerbCore, SemClass::QuoteVerbCall, SemClass::QuoteVerbReportTo],
    ) {
        return true;
    }
    if head.is(pos::PREFIX)
        && let Some(second) = content_tokens.get(1)
        && semantic_class::has_sym(second.lemma.sym(), SemClass::QuoteVerbCore)
    {
        return true;
    }
    let Some(last) = content_tokens.last() else {
        return false;
    };
    let suru_end = if last.is_lemma(pos::VERB_NON_INDEPENDENT, "為さる") && content_tokens.len() >= 2 {
        content_tokens.len() - 1
    } else {
        content_tokens.len()
    };
    let suru_last = &content_tokens[suru_end - 1];
    if suru_last.is_lemma(pos::VERB_NON_INDEPENDENT, "為る") {
        let noun_index = suru_end.checked_sub(2);
        if let Some(noun) = noun_index.and_then(|index| content_tokens.get(index))
            && noun.is(pos::NOUN)
        {
            return semantic_class::has_sym(noun.lemma.sym(), SemClass::QuoteSuru);
        }
    }
    false
}

pub fn quote_verb_licenses_nominal_copula(
    content_tokens: &[Token],
    function_tokens: &[Token],
) -> bool {
    let Some(head) = content_tokens.first() else {
        return false;
    };
    match head.lemma.as_ref() {
        "見る" => false,
        "分かる" => {
            let affirmative_past = function_tokens.iter().any(|token| {
                token.is_ta_aux()
                    && !token.form.is(JaForm::Conditional)
            });
            affirmative_past && !function_negated(function_tokens)
        }
        _ => quote_verb_licenses_tte(content_tokens),
    }
}

pub fn quote_verb_licenses_remote_copula(
    content_tokens: &[Token],
    function_tokens: &[Token],
) -> bool {
    let Some(head) = content_tokens.first() else {
        return false;
    };
    let lemma = head.lemma.as_ref();
    if semantic_class::has(lemma, SemClass::QuoteVerbRemoteTo) {
        return true;
    }
    semantic_class::has(lemma, SemClass::QuoteVerbFactive)
        && !function_negated(function_tokens)
        && !function_tokens.first().is_some_and(crate::transfer::grammar::is_voice_aux)
        && quote_verb_licenses_nominal_copula(content_tokens, function_tokens)
}

fn function_negated(function_tokens: &[Token]) -> bool {
    function_tokens.iter().any(|token| {
        token.is(pos::AUX_VERB)
            && semantic_class::has_sense_free(&token.lemma, SemClass::NegativeAuxLemma)
    })
}

pub fn quote_verb_needs_cue(content_tokens: &[Token]) -> bool {
    content_tokens
        .first()
        .is_some_and(|head| {
            let report_verb_alone = content_tokens.len() == 1
                && semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteVerbReportTo);
            semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteVerbMarked) && !report_verb_alone
        })
}

pub fn is_to_particle(token: &Token) -> bool {
    token.surface.as_ref() == "と" && (token.is(pos::CASE_PARTICLE) || token.is(pos::CONJUNCTIVE_PARTICLE))
}

pub fn quote_cue_before_to(segment_tokens: &[Token]) -> bool {
    let [.., last, to] = segment_tokens else {
        return false;
    };
    if !is_to_particle(to) {
        return false;
    }
    (last.is(pos::AUX_VERB)
        && semantic_class::has_sym(last.lemma.sym(), SemClass::PcQuoteCueBeforeTo))
        || last.form.is(JaForm::Imperative)
        || last.form.is(JaForm::Volitional)
        || last.is(pos::FINAL_PARTICLE)
        || (last.is(pos::ADJECTIVE)
            && semantic_class::has_exact_lemma(last, SemClass::PatternHoshiiLemma))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CondSite {
    Plain,
    Dattara,
    Nara,
}

#[derive(Clone, Copy, Debug)]
pub struct CondTailContext {
    pub is_final: bool,
    pub is_comma: bool,
    pub quote_ok: bool,
    pub tte_ok: bool,
    pub quote_after_comma: bool,
    pub wishful_stem: bool,
}

pub fn state_wishes_before_plain_na(state: &ChainState) -> bool {
    state.polarity == Polarity::Affirmative
        && (state.last == ChainTag::Progressive
            || state.stem.kind == PredKind::Existence
            || state.stem.outer_is_existence_aux()
            || state.outer_benefactive_from_source()
            || state.stem.outer_is_benefactive_honorific())
}

impl CondSite {
    fn condition_ending(self, tail: &'static str) -> FrameEnding {
        if self == CondSite::Plain { ir::cond_condition(tail) } else { ir::cond_declarative(tail) }
    }

    fn quote_ending(self, tail: &'static str) -> FrameEnding {
        if self == CondSite::Plain { ir::cond_wish(tail) } else { ir::cond_declarative(tail) }
    }
}

impl CondTailContext {
    fn quote_can_close(self) -> bool {
        self.quote_ok || self.is_final || self.is_comma
    }

    fn plain_na_wishes(self, na: &Token) -> bool {
        self.quote_after_comma || (self.is_final && (self.wishful_stem || is_stretched(na)))
    }
}

fn is_cond_quote(quote: &Token, tte_ok: bool) -> bool {
    quote.is_surface(pos::CASE_PARTICLE, "と")
        || (tte_ok && quote.is_surface(pos::ADVERBIAL_PARTICLE, "って"))
}

fn is_concessive_copula(da: &Token, ke: &Token, after: &[Token]) -> bool {
    da.is(pos::AUX_VERB)
        && da.has_bare_copula_spelling()
        && ke.is(pos::CONJUNCTIVE_PARTICLE)
        && semantic_class::has_sym(ke.surface_sym(), SemClass::KeredoGaSurface)
        && (after.is_empty() || trailing_final_particles_only(after))
}

fn is_plain_ne(ne: &Token) -> bool {
    ne.is_plain_final_particle(SemClass::NeYoLemma)
}

pub fn cond_tail_kind(
    site: CondSite,
    tail: &[Token],
    context: CondTailContext,
) -> Option<FrameEnding> {
    match tail {
        [na] if site != CondSite::Nara
            && na.is_lemma(pos::FINAL_PARTICLE, "な")
            && (context.is_final || context.is_comma) =>
        {
            let wishes = context.plain_na_wishes(na);
            Some(if wishes { ir::cond_wish("") } else { site.condition_ending("") })
        }
        [na, quote]
            if site != CondSite::Nara
                && na.is_lemma(pos::FINAL_PARTICLE, "な")
                && quote.is_quote_particle()
                && context.quote_can_close() =>
        {
            Some(ir::cond_wish("하고"))
        }
        [quote] if is_cond_quote(quote, context.tte_ok) && context.quote_can_close() => {
            Some(site.quote_ending("하고"))
        }
        [da, ke, after @ ..] if is_concessive_copula(da, ke, after) => {
            let polite = da.has_desu_lemma();
            Some(site.condition_ending(if polite { "말이지만요" } else { "말이지만" }))
        }
        [ne] if is_plain_ne(ne) => {
            Some(site.condition_ending(if context.is_final { "말이야" } else { "" }))
        }
        _ => None,
    }
}

pub fn next_is_koto_de(input: &ChainInput<'_>) -> bool {
    input.ctx.next.next_is_nominal()
        && input.next_first().is_some_and(|t| t.lemma.as_ref() == "事")
        && input.next_function_first().is_some_and(|t| {
            t.surface.as_ref() == "で" && (t.is(pos::CASE_PARTICLE) || t.is_da_aux())
        })
}

pub fn prev_is_quote_form(state: &ChainState, input: &ChainInput<'_>) -> bool {
    state.you_ni_quote.is_some()
        || input.cform_before_or_head(state.cursor).is_some_and(|form| form.function.closes_quote())
}

pub fn is_ka_any(token: &Token) -> bool {
    (token.is_lemma(pos::ADVERBIAL_PARTICLE, "か") || token.is_lemma(pos::FINAL_PARTICLE, "か")) && !token.has_wave_dash()
}

pub fn tte_only_quote_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::QuoteVerbTteOnly)
}

pub fn takes_tte_quote(verb: &Token) -> bool {
    quote_verb_licenses_tte(std::slice::from_ref(verb)) || tte_only_quote_verb(verb)
}

pub fn nante_quote_verb_content(content: &[Token]) -> bool {
    let Some(head) = content.first() else {
        return false;
    };
    if head.is(pos::VERB) && semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteVerbNante) {
        return true;
    }
    head.is(pos::NOUN)
        && semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteNounNante)
        && content.get(1).is_some_and(|suru| suru.is(pos::VERB) && suru.lemma.as_ref() == "為る")
}

pub fn nante_ask_verb_content(content: &[Token]) -> bool {
    let Some(head) = content.first() else {
        return false;
    };
    let adnominal = |t: &Token| t.form.is(JaForm::Adnominal);
    if head.is(pos::VERB) {
        return !adnominal(head)
            && !semantic_class::has_sym(head.lemma.sym(), SemClass::QuoteVerbNanteNotAsk)
            && nante_quote_verb_content(content);
    }
    head.is(pos::NOUN)
        && (head.lemma.as_ref() == "言い訳" || nante_quote_verb_content(content))
        && content.get(1).is_some_and(|suru| suru.is(pos::VERB) && suru.lemma.as_ref() == "為る" && !adnominal(suru))
}

pub fn is_nante_time_word(head: &Token) -> bool {
    semantic_class::has_sym(head.lemma.sym(), SemClass::PcIsNanteTimeWord)
}

pub fn nante_thought_verb(token: &Token) -> bool {
    token.is(pos::VERB) && semantic_class::has_sym(token.lemma.sym(), SemClass::ThinkFollow)
}

pub fn function_has_negation(function: &[Token]) -> bool {
    function.iter().any(|t| {
        (t.is(pos::AUX_VERB)
            && semantic_class::has_sense_free(&t.lemma, SemClass::PatternNaiZuLemma))
            || t.is_nai_adjective()
            || t.is_masu_mase()
    })
}

pub fn function_has_potential(function: &[Token]) -> bool {
    function.iter().any(|t| {
        t.is(pos::AUX_VERB) && semantic_class::has_sym(t.lemma.sym(), SemClass::PotentialMarker)
    })
}

pub fn bakari_past_copula_tail(after: &[Token]) -> Option<(FrameEnding, bool)> {
    let is_kara = |t: &Token| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "から");
    let is_shi = |t: &Token| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "し");
    let is_kedo = |t: &Token| {
        t.is(pos::CONJUNCTIVE_PARTICLE)
            && semantic_class::has_sym(t.surface_sym(), SemClass::KeredoKeredomoGaSurface)
    };
    match after {
        [k, light @ ..] if is_kara(k) && (light.is_empty() || trailing_final_particles_only(light)) => {
            Some((ir::relation_final(Rel::Reason), false))
        }
        [s, light @ ..] if is_shi(s) && (light.is_empty() || trailing_final_particles_only(light)) => {
            Some((ir::relation_final(Rel::And), false))
        }
        [k, light @ ..] if is_kedo(k) && (light.is_empty() || trailing_final_particles_only(light)) => {
            Some((ir::relation_final(Rel::Concessive), false))
        }
        [no, ni] if no.is_surface(pos::NOMINALIZING_PARTICLE, "の") && ni.is_surface(pos::CASE_PARTICLE, "に") => {
            Some((ir::relation_final(Rel::Background), false))
        }
        [no, da, light @ ..]
            if no.is(pos::NOMINALIZING_PARTICLE)
                && semantic_class::has_sym(no.surface_sym(), SemClass::TailNominalizer)
                && da.is(pos::AUX_VERB)
                && semantic_class::has_exact_lemma(da, SemClass::DesuDaLemma)
                && (light.is_empty() || trailing_final_particles_only(light)) =>
        {
            Some((FrameEnding::ASSERTIVE, da.has_desu_lemma()))
        }
        _ => None,
    }
}

pub fn bakari_ja_or_dewa_len(tail: &[Token]) -> usize {
    match tail {
        [ja, ..]
            if (ja.is_da_aux() || ja.is_lemma(pos::AUX_VERB, "じゃ"))
                && ja.has_ja_surface() =>
        {
            1
        }
        [ja, ..] if ja.is_lemma(pos::CASE_PARTICLE, "で") && ja.has_ja_surface() => 1,
        [de, wa, ..]
            if de.is_de_copula_or_case()
                && wa.is_lemma(pos::BINDING_PARTICLE, "は") =>
        {
            2
        }
        _ => 0,
    }
}

pub struct BakariNegativeTail {
    pub consumed: usize,
    pub polite: bool,
    pub closing: FrameEnding,
    pub rhetorical_no: bool,
    pub legacy_question: Option<bool>,
}

enum ClauseLink {
    Relation(Rel),
    UnknownConjunction,
    NotClause,
}

fn split_explanation_head(rest: &[Token]) -> (&[Token], bool) {
    match rest {
        [no, da, tail @ ..]
            if is_not_that_no(no) && da.is_copula(CopulaForm::Plain) =>
        {
            (tail, false)
        }
        [no, desu, tail @ ..] if is_not_that_no(no) && super::ending::is_explanation_desu(desu) => {
            (tail, true)
        }
        [desu, tail @ ..] if super::ending::is_explanation_desu(desu) => (tail, true),
        _ => (rest, false),
    }
}

fn is_clause_link_particle(t: &Token) -> bool {
    t.is_plain_final_particle(SemClass::PatternNeNaYoSaLemma)
}

fn conjunction_relation(conj: &Token) -> Option<Rel> {
    match conj.surface.as_ref() {
        "から" => Some(Rel::Reason),
        _ if semantic_class::has_sym(conj.surface.sym(), SemClass::KeredoKeredomoGaSurface) => {
            Some(Rel::Concessive)
        }
        "し" => Some(Rel::And),
        _ => None,
    }
}

fn bakari_negative_clause_link(tail: &[Token]) -> ClauseLink {
    if let [conj, light @ ..] = tail
        && conj.is(pos::CONJUNCTIVE_PARTICLE)
        && !is_to_particle(conj)
        && light.iter().all(is_clause_link_particle)
    {
        return conjunction_relation(conj)
            .map_or(ClauseLink::UnknownConjunction, ClauseLink::Relation);
    }
    if let [no, de, light @ ..] = tail
        && is_not_that_no(no)
        && (de.is_surface(pos::CONJUNCTIVE_PARTICLE, "で")
            || de.is_de_copula())
        && (light.is_empty() || trailing_final_particles_only(light))
    {
        return ClauseLink::Relation(Rel::Sequence);
    }
    ClauseLink::NotClause
}

fn is_negation_quote(q: &Token, licensed: bool) -> bool {
    q.is_surface(pos::CASE_PARTICLE, "と")
        || q.is_surface(pos::CONJUNCTIVE_PARTICLE, "と") && licensed
        || q.is_surface(pos::ADVERBIAL_PARTICLE, "って")
        || q.is_surface(pos::AUX_VERB, "って") && q.lemma.as_ref() == "つう"
}

fn focused_quote_particle(
    tail: &[Token],
    licensed: bool,
    input: &ChainInput<'_>,
) -> Option<Particle> {
    let [quote, focus] = tail else {
        return None;
    };
    let focused = is_negation_quote(quote, licensed)
        && focus.is(pos::BINDING_PARTICLE)
        && semantic_class::has_sym(focus.surface_sym(), SemClass::MoWaSurface)
        && (licensed || input.closes_or_symbol());
    focused.then(|| if focus.surface.as_ref() == "も" { Particle::Also } else { Particle::Topic })
}

fn bakari_negative_quote(tail: &[Token], input: &ChainInput<'_>) -> Option<FrameEnding> {
    let next = &input.ctx.next;
    let licensed = next.quote.licenses_tte_quote()
        || next.is_comma()
            && next
                .next_next_content_first_token
                .is_some_and(|t| quote_verb_licenses_tte(std::slice::from_ref(t)));
    if let Some(particle) = focused_quote_particle(tail, licensed, input) {
        return Some(ir::quote_focus(particle));
    }
    let (quote, followed_by_iu) = match tail {
        [quote] if is_negation_quote(quote, licensed) => (quote, false),
        [quote, iu]
            if is_negation_quote(quote, licensed)
                && iu.is_say_verb()
                && iu.form.is(JaForm::Adnominal) =>
        {
            (quote, true)
        }
        _ => return None,
    };
    let tte = quote.surface.as_ref() == "って";
    let adnominal =
        followed_by_iu || tte && next.head_is_nominal && !next.is_comma() && !next.is_quote_subject();
    if !(licensed || adnominal || tte && input.closes_or_symbol()) {
        return None;
    }
    Some(if adnominal {
        ir::quote_adnominal(QuoteMood::Declarative)
    } else {
        ir::quotative(QuoteMood::Declarative)
    })
}

fn bakari_negative_condition(tail: &[Token], input: &ChainInput<'_>) -> Option<FrameEnding> {
    let [to] = tail else {
        return None;
    };
    let next = &input.ctx.next;
    let condition = is_to_particle(to)
        && next.kind() == Some(BunsetsuKind::Predicate)
        && next.content_first_token.is_some_and(|verb| !takes_tte_quote(verb));
    condition.then(|| ir::relation(Rel::Condition))
}

fn bakari_negative_link(rest: &[Token], input: &ChainInput<'_>) -> Option<(FrameEnding, bool)> {
    let (tail, polite) = split_explanation_head(rest);
    let ending = match bakari_negative_clause_link(tail) {
        ClauseLink::Relation(relation) if input.closes_or_terminal_punct() => {
            ir::relation_final(relation)
        }
        ClauseLink::Relation(relation) => ir::relation(relation),
        ClauseLink::UnknownConjunction => return None,
        ClauseLink::NotClause => bakari_negative_quote(tail, input)
            .or_else(|| bakari_negative_condition(tail, input))?,
    };
    Some((ending, polite))
}

pub fn bakari_but_also_tail(tail: &[Token]) -> Option<usize> {
    let head_len = bakari_ja_or_dewa_len(tail);
    if head_len == 0 {
        return None;
    }
    let nai = tail.get(head_len)?;
    if !(nai.is_nai_adjective() && nai.surface.as_ref() == "なく") {
        return None;
    }
    let mut len = head_len + 1;
    if tail.get(len).is_some_and(|t| t.is_surface(pos::CONJUNCTIVE_PARTICLE, "て")) {
        len += 1;
    }
    (len == tail.len()).then_some(len)
}

pub fn mo_closed_here(input: &ChainInput<'_>, state: &ChainState) -> bool {
    let terminal = |form: CForm| form.function.ends_clause();
    if state.cursor == 0 {
        input
            .content
            .last()
            .is_some_and(|head| (head.is(pos::VERB) || head.is(pos::ADJECTIVE)) && terminal(head.form))
    } else {
        input.token_before_or_none(state.cursor).is_some_and(Token::is_mo_closing_aux)
    }
}
