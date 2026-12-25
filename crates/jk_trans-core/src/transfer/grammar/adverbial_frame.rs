use super::ClauseSite;
use crate::data_table::{self, DataTable};
use crate::fast_hash::HashSet;
use crate::ja_form::JaForm;
use crate::table_schema::YOU_NI_VERBS;
use crate::token::{CopulaForm, Token, pos};
use crate::transfer::bunsetsu::Bunsetsu;
use crate::transfer::ir::{self, FrameEnding, Particle, QuoteMood};

const VERB_COLUMN: usize = 0;
const ROLE_COLUMN: usize = 1;

#[derive(Clone, Copy, Eq, Hash, PartialEq, strum::EnumString)]
#[strum(serialize_all = "snake_case")]
pub enum YouNiRole {
    Orders,
    Likens,
    LikensComma,
    LikensSaying,
    LikensPassive,
    AimsSaying,
    Aims,
}

static YOU_NI_VERB_ROLES: DataTable<HashSet<(&'static str, YouNiRole)>> =
    DataTable::new(load_you_ni_verb_roles);

fn load_you_ni_verb_roles() -> Result<HashSet<(&'static str, YouNiRole)>, String> {
    data_table::load_rows(&YOU_NI_VERBS)?
        .iter()
        .map(|row| {
            let role = row.cell(ROLE_COLUMN);
            let unknown = |_| format!("you_ni_verbs: unknown role `{role}`");
            Ok((row.cell(VERB_COLUMN), role.parse().map_err(unknown)?))
        })
        .collect()
}

#[derive(Clone, Copy)]
pub struct YouNiVerb<'a> {
    spellings: [&'a str; 2],
}

impl<'a> YouNiVerb<'a> {
    pub fn of(token: &'a Token) -> Self {
        Self { spellings: [token.surface.as_ref(), token.lemma_base()] }
    }

    pub fn takes(self, role: YouNiRole) -> bool {
        let roles: &HashSet<(&str, YouNiRole)> = YOU_NI_VERB_ROLES.get();
        self.spellings.into_iter().any(|verb| roles.contains(&(verb, role)))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AdverbialFrame {
    Manner,
    Make,
    Become,
    Comparison,
    Likeness,
    Purpose,
    Wish,
    QuotedWish,
    Directive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HostForm {
    Stem,
    Adnominal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum YouNiQuote {
    Directive,
    Wish,
}

impl YouNiQuote {
    pub fn mood(self) -> QuoteMood {
        match self {
            Self::Directive => QuoteMood::Imperative,
            Self::Wish => QuoteMood::Declarative,
        }
    }

    pub fn no_ending(self, particle: Particle) -> FrameEnding {
        match self {
            Self::Directive => ir::quote_no_in(self.mood(), particle),
            Self::Wish => ir::adnominal_no(particle),
        }
    }

    pub fn adnominal_ending(self, mood: QuoteMood) -> FrameEnding {
        match self {
            Self::Directive => ir::quote_adnominal(mood),
            Self::Wish => FrameEnding::ADNOMINAL,
        }
    }
}

impl AdverbialFrame {
    pub fn carried_quote(self) -> Option<YouNiQuote> {
        match self {
            Self::Directive => Some(YouNiQuote::Directive),
            Self::QuotedWish => Some(YouNiQuote::Wish),
            Self::Manner
            | Self::Make
            | Self::Become
            | Self::Comparison
            | Self::Likeness
            | Self::Purpose
            | Self::Wish => None,
        }
    }

    pub fn host_form(self) -> HostForm {
        match self {
            Self::Comparison => HostForm::Adnominal,
            Self::Manner
            | Self::Make
            | Self::Become
            | Self::Likeness
            | Self::Purpose
            | Self::Wish
            | Self::QuotedWish
            | Self::Directive => HostForm::Stem,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum YouNiEnding {
    Comparison,
    Impression,
    Wish,
    QuotedWish,
    Directive,
    Purpose,
    Likeness,
    RowManner,
    RowMannerDirective,
}

impl YouNiEnding {
    pub fn of(frame: AdverbialFrame) -> Self {
        match frame {
            AdverbialFrame::Comparison => Self::Comparison,
            AdverbialFrame::Wish => Self::Wish,
            AdverbialFrame::QuotedWish => Self::QuotedWish,
            AdverbialFrame::Directive => Self::Directive,
            AdverbialFrame::Manner
            | AdverbialFrame::Make
            | AdverbialFrame::Become
            | AdverbialFrame::Purpose => Self::Purpose,
            AdverbialFrame::Likeness => Self::Likeness,
        }
    }

    pub fn of_row_manner_host(frame: AdverbialFrame, host: YouHost, governor: Governor) -> Self {
        let ending = Self::of(frame);
        let compares = host.past || host.progressive || governor == Governor::Perceive;
        if host.negative {
            return ending;
        }
        match ending {
            Self::Comparison if !compares => Self::RowManner,
            Self::Purpose => Self::RowManner,
            Self::Directive => Self::RowMannerDirective,
            Self::Comparison
            | Self::Impression
            | Self::Wish
            | Self::QuotedWish
            | Self::Likeness
            | Self::RowManner
            | Self::RowMannerDirective => ending,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Governor {
    Become,
    Make,
    Cause,
    Unmet { directs: bool },
    Perceive,
    Wish,
    Quote { before_predicate: bool, directs: bool },
    QuoteCarried { directs: bool },
    Directs,
    Other,
    Comma,
    SentenceEnd,
    TrailingOff,
}

#[derive(Clone, Copy, Default)]
pub struct GovernorFacts {
    pub wishes: bool,
    pub perceives: bool,
    pub becomes: bool,
    pub makes: bool,
    pub causes: bool,
    pub unmet: bool,
    pub directs: bool,
    pub passive: bool,
    pub addressed: bool,
    pub quoted: bool,
    pub says: bool,
    pub quote_extended: bool,
    pub predicate_follows: bool,
}

impl GovernorFacts {
    fn carries_quote(self) -> bool {
        self.says || self.quote_extended
    }

    fn open_governor(self) -> Governor {
        if self.directs && self.addressed { Governor::Directs } else { Governor::Other }
    }
}

impl Governor {
    fn closes_clause(self) -> bool {
        matches!(self, Self::Comma | Self::SentenceEnd | Self::TrailingOff)
    }

    pub fn closing(site: &ClauseSite) -> Option<Self> {
        if site.is_final() {
            return Some(if site.trails_off() { Self::TrailingOff } else { Self::SentenceEnd });
        }
        site.is_comma().then_some(Self::Comma)
    }

    pub fn reading(site: &ClauseSite, facts: GovernorFacts) -> Self {
        if site.punct.ellipsis_only_next {
            return Self::TrailingOff;
        }
        Self::of_facts(site, facts)
    }

    pub fn of_facts(site: &ClauseSite, facts: GovernorFacts) -> Self {
        if facts.wishes {
            return Self::Wish;
        }
        if facts.perceives {
            return Self::Perceive;
        }
        if facts.becomes {
            return Self::Become;
        }
        if facts.causes {
            return Self::Cause;
        }
        if facts.makes {
            return Self::Make;
        }
        if facts.quoted {
            return if facts.carries_quote() {
                Self::QuoteCarried { directs: facts.directs }
            } else {
                Self::Quote { before_predicate: facts.predicate_follows, directs: facts.directs }
            };
        }
        if facts.unmet {
            return Self::Unmet { directs: facts.directs && facts.passive };
        }
        Self::closing(site).unwrap_or(facts.open_governor())
    }

    fn directs(self) -> bool {
        matches!(
            self,
            Self::Directs
                | Self::Unmet { directs: true }
                | Self::Quote { directs: true, .. }
                | Self::QuoteCarried { directs: true }
        )
    }

    fn is_plain_predicate(self) -> bool {
        matches!(self, Self::Other | Self::Directs)
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum HostContent {
    #[default]
    Verb,
    Stative,
    Shaped,
    Noun,
}

#[derive(Clone, Copy, Default)]
pub struct YouHost {
    pub content: HostContent,
    pub negative: bool,
    pub potential: bool,
    pub past: bool,
    pub progressive: bool,
    pub polite: bool,
    pub copula_continuative: bool,
    pub sets_standard: bool,
    pub states_absence: bool,
    pub knowledge_state: bool,
    pub key_verb_acts: bool,
    pub simile_marked: bool,
    pub likens: bool,
}

impl YouHost {
    pub fn lacks_imperative(self) -> bool {
        (self.content == HostContent::Stative && !self.keeps_state()) || self.potential
    }

    fn keeps_state(self) -> bool {
        self.progressive
            && self.key_verb_acts
            && !self.past
            && !self.polite
            && !self.knowledge_state
            && !self.simile_marked
    }

    pub fn of_host(tokens: &[Token], host: &Bunsetsu) -> Option<Self> {
        let content = host.content_after_honorific_prefix(tokens);
        let function = host.function(tokens);
        let last = tokens.get(host.span.end.checked_sub(1)?)?;
        Some(Self {
            content: host_content(content),
            negative: function.iter().any(|token| token.is_nai_negation() || token.is_zu_n()),
            potential: false,
            past: last.is_ta_aux() && last.form.is_plain(JaForm::Adnominal),
            progressive: false,
            polite: function.iter().any(is_polite),
            copula_continuative: function.iter().any(is_copula_continuative),
            sets_standard: false,
            states_absence: content.last().is_some_and(Token::is_nonexistence_adjective)
                && !focus_marks_subject(tokens, host),
            knowledge_state: false,
            key_verb_acts: false,
            simile_marked: false,
            likens: false,
        })
    }
}

fn focus_marks_subject(tokens: &[Token], host: &Bunsetsu) -> bool {
    host.span.start.checked_sub(1).and_then(|before| tokens.get(before)).is_some_and(Token::is_ha_or_mo)
}

fn host_content(content: &[Token]) -> HostContent {
    match content {
        [.., head] if head.is(pos::VERB) => HostContent::Verb,
        [.., head] if head.is(pos::ADJECTIVE) => HostContent::Stative,
        [head]
            if head.is(pos::ADJECTIVAL_NOUN_GENERAL)
                || head.is(pos::NOUN_COMMON_ADJECTIVAL_CAPABLE)
                || head.is(pos::NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE) =>
        {
            HostContent::Shaped
        }
        _ => HostContent::Noun,
    }
}

fn is_copula_continuative(token: &Token) -> bool {
    token.is_de_copula_or_case() || token.is_ja_copula_or_case()
}

fn is_polite(token: &Token) -> bool {
    token.is_masu() || token.is_copula(CopulaForm::Polite)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NiMark {
    Separate,
    Fused,
    Absent,
}

#[derive(Clone, Copy)]
pub struct YouHead {
    pub ni: NiMark,
}

impl YouHead {
    pub const SEPARATE_NI: Self = Self { ni: NiMark::Separate };
}

pub fn you_ni_host_form(host: YouHost, governor: Governor, head: YouHead) -> Option<HostForm> {
    you_ni_frame(host, governor, head).map(AdverbialFrame::host_form)
}

pub fn you_ni_frame(host: YouHost, governor: Governor, head: YouHead) -> Option<AdverbialFrame> {
    if governor.closes_clause() {
        return purposive_at_clause_end(host, governor)
            .or((head.ni == NiMark::Separate).then_some(AdverbialFrame::Comparison));
    }
    Some(frame_before_predicate(host, governor, head))
}

pub fn separate_you_ni_frame(host: YouHost, governor: Governor) -> AdverbialFrame {
    if governor.closes_clause() {
        return purposive_at_clause_end(host, governor).unwrap_or(AdverbialFrame::Comparison);
    }
    frame_before_predicate(host, governor, YouHead::SEPARATE_NI)
}

fn purposive_at_clause_end(host: YouHost, governor: Governor) -> Option<AdverbialFrame> {
    if governor == Governor::Comma && likens_host(host) {
        return Some(AdverbialFrame::Likeness);
    }
    is_purpose_like(host, governor).then(|| {
        if wishes_at_clause_end(host, governor) {
            AdverbialFrame::Wish
        } else {
            AdverbialFrame::Purpose
        }
    })
}

fn is_purpose_like(host: YouHost, governor: Governor) -> bool {
    let purposive_content = match host.content {
        HostContent::Verb => true,
        HostContent::Stative => host.states_absence,
        HostContent::Shaped | HostContent::Noun => {
            governor == Governor::Comma && !host.copula_continuative
        }
    };
    !host.past && !host.progressive && (purposive_content || host.potential || host.polite)
}

fn wishes_at_clause_end(host: YouHost, governor: Governor) -> bool {
    match governor {
        Governor::SentenceEnd => host.polite || host.potential,
        Governor::TrailingOff => host.polite,
        _ => false,
    }
}

fn frame_before_predicate(host: YouHost, governor: Governor, head: YouHead) -> AdverbialFrame {
    if let Some(frame) = frame_of_governing_verb(host, governor) {
        return frame;
    }
    if states_standard(host, governor, head) {
        return AdverbialFrame::Manner;
    }
    if governor.directs() && host.keeps_state() {
        return AdverbialFrame::Directive;
    }
    let compares = host.past
        || host.progressive
        || governor == Governor::Perceive
        || compares_noun_before_plain_predicate(host, governor);
    if compares && head.ni != NiMark::Fused {
        return AdverbialFrame::Comparison;
    }
    match governor {
        Governor::QuoteCarried { .. } => frame_under_carried_quote(host),
        Governor::Quote { before_predicate, .. } => frame_under_closed_quote(host, before_predicate),
        Governor::Make | Governor::Cause => AdverbialFrame::Purpose,
        _ if likens_host(host) => AdverbialFrame::Likeness,
        _ => AdverbialFrame::Purpose,
    }
}

fn likens_host(host: YouHost) -> bool {
    host.likens && !host.negative && !host.past && !host.progressive && !host.potential
}

fn frame_under_carried_quote(host: YouHost) -> AdverbialFrame {
    if host.polite { AdverbialFrame::QuotedWish } else { AdverbialFrame::Directive }
}

fn frame_under_closed_quote(host: YouHost, before_predicate: bool) -> AdverbialFrame {
    if host.polite {
        AdverbialFrame::Wish
    } else if host.lacks_imperative() && before_predicate {
        AdverbialFrame::Purpose
    } else {
        AdverbialFrame::Directive
    }
}

fn states_standard(host: YouHost, governor: Governor, head: YouHead) -> bool {
    host.sets_standard
        && matches!(governor, Governor::Unmet { .. })
        && head.ni == NiMark::Separate
        && !host.past
        && !host.progressive
        && !host.negative
}

fn compares_noun_before_plain_predicate(host: YouHost, governor: Governor) -> bool {
    host.content == HostContent::Noun && governor.is_plain_predicate()
}

fn frame_of_governing_verb(host: YouHost, governor: Governor) -> Option<AdverbialFrame> {
    match governor {
        Governor::Become => Some(AdverbialFrame::Become),
        Governor::Make | Governor::Cause if makes_stative_adverb(host) => Some(AdverbialFrame::Make),
        Governor::Cause if !host.past && !host.progressive => Some(AdverbialFrame::Make),
        Governor::Wish => Some(AdverbialFrame::Wish),
        _ => None,
    }
}

fn makes_stative_adverb(host: YouHost) -> bool {
    host.content == HostContent::Stative && !host.potential && !host.negative
}

pub fn adverbial_particle_ending(particle: &Token) -> Option<FrameEnding> {
    if particle.is(pos::BINDING_PARTICLE) {
        return match particle.lemma.as_ref() {
            "は" => Some(FrameEnding::ADVERBIAL_TOPIC),
            "も" => Some(FrameEnding::ADVERBIAL_ALSO),
            _ => None,
        };
    }
    if !particle.is(pos::ADVERBIAL_PARTICLE) {
        return None;
    }
    Some(match particle.lemma.as_ref() {
        "だけ" | "のみ" | "ばかり" => FrameEnding::ADVERBIAL_ONLY,
        "しか" => FrameEnding::ADVERBIAL_ONLY_NEGATIVE,
        "まで" => FrameEnding::ADVERBIAL_UNTIL,
        "さえ" | "すら" => FrameEnding::ADVERBIAL_EVEN,
        "でも" => FrameEnding::ADVERBIAL_AT_LEAST,
        _ => return None,
    })
}
