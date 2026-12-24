#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum QuoteMood {
    Declarative,
    Question,
    Imperative,
    Propositive,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdnTense {
    Tensed,
    Prospective,
    Past,
    Realis,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NomKind {
    Gi,
    Eum,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModalKind {
    Guess,
    Hearsay,
    Wonder,
    Reminder,
    Recall,
    Exclaim,
    Surprise,
    ObligationReminder,
    Resolve,
    Possible,
    Presumed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rel {
    And,
    After,
    Even,
    Condition,
    CondDeclarative,
    Reason,
    Sequence,
    Concessive,
    Background,
    While,
    Alternative,
    Purpose,
    Intention,
    Either,
    Replace,
    AsSoonAs,
    Deoni,
    Discovery,
    Counterfactual,
    Transition,
    Alternating,
    Carried,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Particle {
    Topic,
    Also,
    Subject,
    Object,
    Genitive,
    Dative,
    Locative,
    Means,
    With,
    Only,
    Bakke,
    Until,
    EvenRado,
    EvenJocha,
    Koso,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FixedMode {
    Attach,
    Word,
    Replace,
    CopulaReplace,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SplitNext {
    Shireru,
    Ikaga,
    OmouChoice,
    Kosu,
    NounHead,
    QuoteVerb,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FinalMood {
    Declarative,
    Question,
    Assertive,
    Exclamative,
    Confirm,
    Imperative,
    Propositive,
    Prohibitive,
    Request,
    Unmarked,
    Trail,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Frame {
    Adnominal(AdnTense),
    Head(&'static str),
    Nominal(NomKind),
    Copula,
    Negate,
    Past,
    Polite,
    Quote(QuoteMood),
    Modal(ModalKind),
    EmbeddedQuestion,
    Relation(Rel),
    Focus(Particle),
    Final(FinalMood),
    Adverbial(Option<Particle>),
    Fixed { text: &'static str, mode: FixedMode },
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum AuxMood {
    Imperative,
    Benefactive,
    Volitional,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CopulaBody {
    Honorific,
    Concessive,
    ConcessiveShaped,
    Particled,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum FinalShade {
    GivePromise,
    GivePromiseAsking,
    KeepPlain,
    StatesFact,
    HumbleVolitional,
    InvitationQuestion,
    WillQuestion,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Retro {
    Intention,
    Progressive,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum KaClosing {
    Statement,
    Exclamation,
    Rebuke,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ReasonClose {
    Copula,
    Conjecture,
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Typed {
    pub final_shade: Option<FinalShade>,
    pub hayaku: bool,
    pub retro: Option<Retro>,
    pub aux_mood: Option<AuxMood>,
    pub ni_form: bool,
    pub manner: bool,
    pub copula_body: Option<CopulaBody>,
    pub literary: bool,
    pub casual_final: bool,
    pub rhetorical: bool,
    pub split_next: Option<SplitNext>,
    pub fold_tense: bool,
    pub question_mark: bool,
    pub spoken: bool,
    pub volitional: bool,
    pub wh_head: bool,
    pub renyou_stop: bool,
    pub na_form: bool,
    pub te_form: bool,
    pub tte_quote: bool,
    pub unmarked_ask: bool,
    pub deliberative: bool,
    pub asked_by_mark: bool,
    pub asked_final: bool,
    pub mused: bool,
    pub reason_close: Option<ReasonClose>,
}

impl Typed {
    pub fn negation_adds_no_particle(self) -> bool {
        self.asked_final || self.copula_body == Some(CopulaBody::Particled)
    }

    pub const fn bare(self) -> Typed {
        Typed {
            aux_mood: None,
            ni_form: false,
            manner: false,
            copula_body: None,
            final_shade: None,
            hayaku: false,
            retro: None,
            unmarked_ask: false,
            deliberative: false,
            asked_by_mark: false,
            asked_final: false,
            ..self
        }
    }

    pub const NONE: Typed = Typed {
        final_shade: None,
        hayaku: false,
        retro: None,
        aux_mood: None,
        ni_form: false,
        manner: false,
        copula_body: None,
        literary: false,
        casual_final: false,
        rhetorical: false,
        split_next: None,
        fold_tense: false,
        question_mark: false,
        spoken: false,
        volitional: false,
        wh_head: false,
        renyou_stop: false,
        na_form: false,
        te_form: false,
        tte_quote: false,
        unmarked_ask: false,
        deliberative: false,
        asked_by_mark: false,
        asked_final: false,
        mused: false,
        reason_close: None,
    };
}


pub use jk_trans_rules_ir::limits::MAX_FRAMES;

#[derive(Clone, Copy)]
pub struct Frames {
    items: [Frame; MAX_FRAMES],
    len: u8,
}

impl Default for Frames {
    fn default() -> Self {
        Self::new()
    }
}

impl Frames {
    pub const fn new() -> Self {
        Frames { items: [Frame::Copula; MAX_FRAMES], len: 0 }
    }

    #[inline(always)]
    pub const fn of(list: &[Frame]) -> Self {
        let mut items = [Frame::Copula; MAX_FRAMES];
        let mut index = 0;
        while index < list.len() {
            items[index] = list[index];
            index += 1;
        }
        Frames { items, len: list.len() as u8 }
    }

    pub fn push(&mut self, frame: Frame) {
        debug_assert!(usize::from(self.len) < MAX_FRAMES, "Frames capacity exceeded");
        self.items[usize::from(self.len)] = frame;
        self.len += 1;
    }

    pub fn extend<I: IntoIterator<Item = Frame>>(&mut self, frames: I) {
        for frame in frames {
            self.push(frame);
        }
    }

    pub fn as_slice(&self) -> &[Frame] {
        &self.items[..usize::from(self.len)]
    }
}

impl std::ops::Deref for Frames {
    type Target = [Frame];
    fn deref(&self) -> &[Frame] {
        self.as_slice()
    }
}

impl std::ops::DerefMut for Frames {
    fn deref_mut(&mut self) -> &mut [Frame] {
        let len = usize::from(self.len);
        &mut self.items[..len]
    }
}

impl IntoIterator for Frames {
    type Item = Frame;
    type IntoIter = std::iter::Take<std::array::IntoIter<Frame, MAX_FRAMES>>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.into_iter().take(usize::from(self.len))
    }
}

impl PartialEq for Frames {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for Frames {}

impl std::fmt::Debug for Frames {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

macro_rules! fr {
    ($($frame:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut frames = Frames::new();
        $( frames.push($frame); )*
        frames
    }};
}

use AdnTense as A;
use FinalMood as FM;
use Frame as F;
use ModalKind as M;
use Particle as P;
use Rel as R;

pub const fn tensed() -> Frame {
    F::Adnominal(A::Tensed)
}
const fn prosp() -> Frame {
    F::Adnominal(A::Prospective)
}
const fn past_adn() -> Frame {
    F::Adnominal(A::Past)
}
const fn geot() -> Frame {
    F::Head("것")
}
const fn rel(r: Rel) -> Frame {
    F::Relation(r)
}
const fn foc(p: Particle) -> Frame {
    F::Focus(p)
}
const fn decl() -> Frame {
    F::Final(FM::Declarative)
}
const fn question() -> Frame {
    F::Final(FM::Question)
}
const fn quote() -> Frame {
    F::Quote(QuoteMood::Declarative)
}
const fn fixed(text: &'static str) -> Frame {
    F::Fixed { text, mode: FixedMode::Attach }
}
const fn fixed_as(text: &'static str, mode: FixedMode) -> Frame {
    F::Fixed { text, mode }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    Whole,
    Closed,
    Final(FinalMood),
    Relation(Rel),
    Adnominal(AdnTense),
    Adverbial(Option<Particle>),
    Nominal(NomKind),
    Quote(QuoteMood),
    QuoteFocus(Particle),
    QuoteAdnominal(QuoteMood),
}

impl Role {
    pub const fn frames(self) -> &'static [Frame] {
        match self {
            Role::Whole | Role::Closed => &[],
            Role::Final(mood) => match mood {
                FinalMood::Declarative => &[Frame::Final(FinalMood::Declarative)],
                FinalMood::Question => &[Frame::Final(FinalMood::Question)],
                FinalMood::Assertive => &[Frame::Final(FinalMood::Assertive)],
                FinalMood::Exclamative => &[Frame::Final(FinalMood::Exclamative)],
                FinalMood::Confirm => &[Frame::Final(FinalMood::Confirm)],
                FinalMood::Imperative => &[Frame::Final(FinalMood::Imperative)],
                FinalMood::Propositive => &[Frame::Final(FinalMood::Propositive)],
                FinalMood::Prohibitive => &[Frame::Final(FinalMood::Prohibitive)],
                FinalMood::Request => &[Frame::Final(FinalMood::Request)],
                FinalMood::Unmarked => &[Frame::Final(FinalMood::Unmarked)],
                FinalMood::Trail => panic!("Trail is not a column but the trail marker"),
            },
            Role::Relation(r) => relation_frames(r),
            Role::Adnominal(tense) => match tense {
                AdnTense::Tensed => &[Frame::Adnominal(AdnTense::Tensed)],
                AdnTense::Prospective => &[Frame::Adnominal(AdnTense::Prospective)],
                AdnTense::Past => &[Frame::Adnominal(AdnTense::Past)],
                AdnTense::Realis => &[Frame::Adnominal(AdnTense::Realis)],
            },
            Role::Adverbial(particle) => match particle {
                None => &[Frame::Adverbial(None)],
                Some(Particle::Topic) => &[Frame::Adverbial(Some(Particle::Topic))],
                Some(Particle::Also) => &[Frame::Adverbial(Some(Particle::Also))],
                Some(Particle::Only) => &[Frame::Adverbial(Some(Particle::Only))],
                Some(Particle::Bakke) => &[Frame::Adverbial(Some(Particle::Bakke))],
                Some(Particle::Until) => &[Frame::Adverbial(Some(Particle::Until))],
                Some(Particle::EvenJocha) => &[Frame::Adverbial(Some(Particle::EvenJocha))],
                Some(Particle::EvenRado) => &[Frame::Adverbial(Some(Particle::EvenRado))],
                Some(_) => panic!("particle not used by the adverbial role"),
            },
            Role::Nominal(kind) => match kind {
                NomKind::Gi => &[Frame::Nominal(NomKind::Gi)],
                NomKind::Eum => &[Frame::Nominal(NomKind::Eum)],
            },
            Role::Quote(mood) => match mood {
                QuoteMood::Declarative => &[Frame::Quote(QuoteMood::Declarative)],
                QuoteMood::Question => &[Frame::Quote(QuoteMood::Question)],
                QuoteMood::Imperative => &[Frame::Quote(QuoteMood::Imperative)],
                QuoteMood::Propositive => &[Frame::Quote(QuoteMood::Propositive)],
            },
            Role::QuoteFocus(particle) => match particle {
                Particle::Topic => &[Frame::Quote(QuoteMood::Declarative), Frame::Focus(Particle::Topic)],
                Particle::Also => &[Frame::Quote(QuoteMood::Declarative), Frame::Focus(Particle::Also)],
                _ => panic!("particle not used by the role after a quote"),
            },
            Role::QuoteAdnominal(mood) => match mood {
                QuoteMood::Declarative => {
                    &[Frame::Quote(QuoteMood::Declarative), Frame::Adnominal(AdnTense::Tensed)]
                }
                QuoteMood::Question => &[Frame::Quote(QuoteMood::Question), Frame::Adnominal(AdnTense::Tensed)],
                QuoteMood::Imperative => {
                    &[Frame::Quote(QuoteMood::Imperative), Frame::Adnominal(AdnTense::Tensed)]
                }
                QuoteMood::Propositive => {
                    &[Frame::Quote(QuoteMood::Propositive), Frame::Adnominal(AdnTense::Tensed)]
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameEnding {
    pub frames: &'static [Frame],
    pub role: Role,
    pub typed: Typed,
    pub trail: bool,
    pub head: bool,
}

impl FrameEnding {
    pub fn is_unmarked_wonder_quote(self) -> bool {
        matches!(self.role, Role::Quote(_))
            && !self.typed.volitional
            && self.frames.contains(&Frame::Modal(ModalKind::Wonder))
    }

    pub fn is_same_wording(self, other: FrameEnding) -> bool {
        self.frames == other.frames && self.role == other.role
    }

    pub const fn bare(self) -> FrameEnding {
        FrameEnding { typed: self.typed.bare(), ..self }
    }

    pub const fn keep_marks(self, from: FrameEnding) -> FrameEnding {
        FrameEnding {
            typed: Typed {
                final_shade: from.typed.final_shade,
                hayaku: from.typed.hayaku,
                retro: from.typed.retro,
                ..self.typed
            },
            ..self
        }
    }

    pub const fn with_final_shade(self, shade: FinalShade) -> FrameEnding {
        FrameEnding { typed: Typed { final_shade: Some(shade), ..self.typed }, ..self }
    }

    pub const fn with_hayaku(self) -> FrameEnding {
        FrameEnding { typed: Typed { hayaku: true, ..self.typed }, ..self }
    }

    pub const fn with_retro(self, retro: Retro) -> FrameEnding {
        FrameEnding { typed: Typed { retro: Some(retro), ..self.typed }, ..self }
    }

    pub fn same_shape(self, other: FrameEnding) -> bool {
        self.bare() == other.bare()
    }

    pub const fn with_aux_mood(self, mood: AuxMood) -> FrameEnding {
        FrameEnding { typed: Typed { aux_mood: Some(mood), ..self.typed }, ..self }
    }

    pub const fn with_reason_close(self, close: ReasonClose) -> FrameEnding {
        FrameEnding { typed: Typed { reason_close: Some(close), ..self.typed }, ..self }
    }

    pub const fn without_reason_close(self) -> FrameEnding {
        FrameEnding { typed: Typed { reason_close: None, ..self.typed }, ..self }
    }

    pub const fn with_fold_tense(self) -> FrameEnding {
        FrameEnding { typed: Typed { fold_tense: true, ..self.typed }, ..self }
    }

    pub const fn with_ni_form(self) -> FrameEnding {
        FrameEnding { typed: Typed { ni_form: true, ..self.typed }, ..self }
    }

    pub const fn with_manner(self) -> FrameEnding {
        FrameEnding { typed: Typed { manner: true, ..self.typed }, ..self }
    }

    pub const fn with_copula_body(self, body: CopulaBody) -> FrameEnding {
        FrameEnding { typed: Typed { copula_body: Some(body), ..self.typed }, ..self }
    }
}

const fn link_frames(frames: &'static [Frame], typed: Typed) -> FrameEnding {
    FrameEnding { frames, role: Role::Whole, typed, trail: false, head: false }
}

const fn link_head(frames: &'static [Frame], typed: Typed) -> FrameEnding {
    FrameEnding { frames, role: Role::Whole, typed, trail: false, head: true }
}

const fn join_frames<const N: usize>(ops: &[Frame], role: &[Frame]) -> [Frame; N] {
    assert!(ops.len() + role.len() == N);
    let mut out = [F::Copula; N];
    let mut index = 0;
    while index < ops.len() {
        out[index] = ops[index];
        index += 1;
    }
    let mut at = 0;
    while at < role.len() {
        out[index + at] = role[at];
        at += 1;
    }
    out
}

macro_rules! op_role {
    ($head:expr, $ops:expr, $role:expr, $typed:expr) => {{
        const OPS: &[Frame] = $ops;
        const ROLE: Role = $role;
        const LEN: usize = OPS.len() + ROLE.frames().len();
        const JOINED: [Frame; LEN] = join_frames(OPS, ROLE.frames());
        FrameEnding { frames: &JOINED, role: ROLE, typed: $typed, trail: false, head: $head }
    }};
}

macro_rules! link {
    ([$($frame:expr),* $(,)?], $typed:expr) => {{
        const FRAMES: &[Frame] = &[$($frame),*];
        link_frames(FRAMES, $typed)
    }};
    ([$($frame:expr),* $(,)?] + $role:expr, $typed:expr) => {
        op_role!(false, &[$($frame),*], $role, $typed)
    };
    ($ops:ident + $role:expr, $typed:expr) => {
        op_role!(false, $ops, $role, $typed)
    };
}

macro_rules! link_head {
    ([$($frame:expr),* $(,)?], $typed:expr) => {{
        const FRAMES: &[Frame] = &[$($frame),*];
        link_head(FRAMES, $typed)
    }};
    ([$($frame:expr),* $(,)?] + $role:expr, $typed:expr) => {
        op_role!(true, &[$($frame),*], $role, $typed)
    };
    ($ops:ident + $role:expr, $typed:expr) => {
        op_role!(true, $ops, $role, $typed)
    };
}

fn intern(frames: &[Frame]) -> &'static [Frame] {
    static POOL: std::sync::Mutex<Vec<&'static [Frame]>> = std::sync::Mutex::new(Vec::new());
    let mut pool = POOL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(known) = pool.iter().find(|known| ***known == *frames) {
        return known;
    }
    let leaked: &'static [Frame] = Box::leak(frames.to_vec().into_boxed_slice());
    pool.push(leaked);
    leaked
}

const fn relation_frames(r: Rel) -> &'static [Frame] {
    match r {
        R::And => &[F::Relation(R::And)],
        R::After => &[F::Relation(R::After)],
        R::Even => &[F::Relation(R::Even)],
        R::Condition => &[F::Relation(R::Condition)],
        R::CondDeclarative => &[F::Relation(R::CondDeclarative)],
        R::Reason => &[F::Relation(R::Reason)],
        R::Sequence => &[F::Relation(R::Sequence)],
        R::Concessive => &[F::Relation(R::Concessive)],
        R::Background => &[F::Relation(R::Background)],
        R::While => &[F::Relation(R::While)],
        R::Alternative => &[F::Relation(R::Alternative)],
        R::Purpose => &[F::Relation(R::Purpose)],
        R::Intention => &[F::Relation(R::Intention)],
        R::Either => &[F::Relation(R::Either)],
        R::Replace => &[F::Relation(R::Replace)],
        R::AsSoonAs => &[F::Relation(R::AsSoonAs)],
        R::Deoni => &[F::Relation(R::Deoni)],
        R::Discovery => &[F::Relation(R::Discovery)],
        R::Counterfactual => &[F::Relation(R::Counterfactual)],
        R::Transition => &[F::Relation(R::Transition)],
        R::Alternating => &[F::Relation(R::Alternating)],
        R::Carried => &[F::Relation(R::Carried)],
    }
}

pub const fn relation(r: Rel) -> FrameEnding {
    FrameEnding {
        frames: relation_frames(r),
        role: Role::Relation(r),
        typed: Typed::NONE,
        trail: false,
        head: false,
    }
}

pub const fn relation_final(r: Rel) -> FrameEnding {
    FrameEnding {
        frames: relation_frames(r),
        role: Role::Relation(r),
        typed: Typed::NONE,
        trail: true,
        head: false,
    }
}

pub fn continues_clause(ending: FrameEnding) -> bool {
    matches!(ending.frames, [F::Relation(R::And | R::Sequence)])
}

pub fn relation_focus(r: Rel, p: Particle) -> FrameEnding {
    link_frames(intern(&[F::Relation(r), F::Focus(p)]), Typed::NONE)
}

pub fn frames_ending(frames: &[Frame]) -> FrameEnding {
    link_frames(intern(frames), Typed::NONE)
}

pub fn finalize(ending: FrameEnding) -> FrameEnding {
    let mut frame_ending = ending;
    debug_assert!(!frame_ending.trail, "already Trail");
    frame_ending.trail = true;
    frame_ending
}

pub fn is_plain_relation(ending: FrameEnding) -> bool {
    !ending.trail && matches!(ending.frames, [F::Relation(_)]) && ending.bare().typed == Typed::NONE
}

pub fn is_relation(ending: FrameEnding, r: Rel) -> bool {
    is_plain_relation(ending) && ending.frames == [F::Relation(r)]
}

pub fn has_relation(ending: FrameEnding, r: Rel) -> bool {
    is_relation(ending, r) || is_relation_final(ending, r)
}

pub fn retarget_relation(from: FrameEnding, to: FrameEnding) -> FrameEnding {
    if from.trail { finalize(to) } else { to }
}

pub fn is_relation_final(ending: FrameEnding, r: Rel) -> bool {
    ending.trail && ending.frames == [F::Relation(r)] && ending.bare().typed == Typed::NONE
}

pub fn is_trail(ending: FrameEnding) -> bool {
    ending.trail && !super::generate::is_quote_shape(ending.frames)
}

pub fn is_connective(ending: FrameEnding) -> bool {
    !ending.head && !is_clause_shape(ending.frames) && !super::generate::is_quote_shape(ending.frames) && !is_not_that(ending)
}

fn is_clause_shape(frames: &[Frame]) -> bool {
    super::generate::is_noun_clause_shape(frames)
        || matches!(frames, [F::EmbeddedQuestion, ..] | [F::Adnominal(A::Prospective), F::EmbeddedQuestion, ..])
}

pub fn while_tail(text: &'static str) -> FrameEnding {
    if text.is_empty() {
        return relation(R::While);
    }
    let frames = with_text_nonempty(fr![rel(R::While)], text);
    link_frames(intern(frames.as_slice()), Typed::NONE)
}

const FOLD_TENSE: Typed = Typed { fold_tense: true, ..Typed::NONE };
const CASUAL: Typed = Typed { casual_final: true, ..Typed::NONE };
const FOLD_TENSE_CASUAL: Typed = Typed { fold_tense: true, casual_final: true, ..Typed::NONE };
const RHETORICAL: Typed = Typed { rhetorical: true, ..Typed::NONE };
const FOLD_TENSE_RHETORICAL: Typed = Typed { fold_tense: true, rhetorical: true, ..Typed::NONE };

const fn word(text: &'static str) -> Frame {
    F::Fixed { text, mode: FixedMode::Word }
}
const fn bakari() -> Frame {
    F::Fixed { text: "막", mode: FixedMode::Attach }
}
const fn gi() -> Frame {
    F::Nominal(NomKind::Gi)
}

fn suffix_frames(text: &'static str) -> Frames {
    match text.trim() {
        "" => fr![],
        "는" | "은" => fr![foc(P::Topic)],
        "도" => fr![foc(P::Also)],
        "가" | "이" => fr![foc(P::Subject)],
        "을" | "를" => fr![foc(P::Object)],
        "의" => fr![foc(P::Genitive)],
        "에" => fr![foc(P::Dative)],
        "에서" => fr![foc(P::Locative)],
        "으로" | "로" => fr![foc(P::Means)],
        "과" | "와" => fr![foc(P::With)],
        "만" => fr![foc(P::Only)],
        "밖에" => fr![foc(P::Bakke)],
        "까지" => fr![foc(P::Until)],
        "라도" => fr![foc(P::EvenRado)],
        "조차" => fr![foc(P::EvenJocha)],
        "등" => fr![F::Head("등")],
        "등을" => fr![F::Head("등"), foc(P::Object)],
        _ => fr![fixed(text)],
    }
}

fn with_text(mut frames: Frames, text: &'static str) -> Frames {
    frames.extend(suffix_frames(text));
    frames
}

fn with_text_nonempty(frames: Frames, text: &'static str) -> Frames {
    debug_assert!(!text.trim().is_empty(), "use the paired variant without an argument instead of an empty string argument: {frames:?}");
    with_text(frames, text)
}

impl FrameEnding {
    #[inline(always)]
    pub fn full_frames(&self) -> Frames {
        let mut frames = Frames::of(self.frames);
        if self.trail {
            frames.push(F::Final(FM::Trail));
        }
        frames
    }
}

pub mod builders;
pub mod enumerate;
pub mod named_endings;
pub mod notation;
pub mod quote;

pub use builders::*;
pub use enumerate::known_endings;
pub use named_endings::*;
pub use notation::frames_notation;
pub use notation::trace_body;
pub use quote::*;
