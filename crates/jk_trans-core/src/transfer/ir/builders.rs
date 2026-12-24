use super::*;

pub fn noun_clause(p: Particle) -> FrameEnding {
    let frames: &'static [Frame] = match p {
        P::Topic => &[F::Adnominal(A::Tensed), F::Head("것"), F::Focus(P::Topic)],
        P::Subject => &[F::Adnominal(A::Tensed), F::Head("것"), F::Focus(P::Subject)],
        P::Object => &[F::Adnominal(A::Tensed), F::Head("것"), F::Focus(P::Object)],
        P::Also => &[F::Adnominal(A::Tensed), F::Head("것"), F::Focus(P::Also)],
        P::With => &[F::Adnominal(A::Tensed), F::Head("것"), F::Focus(P::With)],
        other => unreachable!("not a particle after nominalizing の: {other:?}"),
    };
    link_frames(frames, Typed::NONE)
}
pub fn noun_clause_follow(follow: &[Frame]) -> FrameEnding {
    let mut frames = Frames::new();
    frames.push(tensed());
    frames.push(geot());
    frames.extend(follow.iter().copied());
    link_head(intern(frames.as_slice()), Typed::NONE)
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostLink {
    Adnominal(AdnTense),
    Nominal(NomKind),
}

impl HostLink {
    fn frame(self) -> Frame {
        match self {
            HostLink::Adnominal(tense) => F::Adnominal(tense),
            HostLink::Nominal(kind) => F::Nominal(kind),
        }
    }

    fn folds_tense(self) -> bool {
        matches!(self, HostLink::Adnominal(A::Prospective) | HostLink::Nominal(_))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct NounHead {
    pub lead: Option<&'static str>,
    pub link: HostLink,
    pub word: &'static str,
}

impl NounHead {
    fn frames_with(self, follow: &[Frame]) -> Frames {
        let mut frames = Frames::new();
        if let Some(lead) = self.lead {
            frames.push(fixed(lead));
        }
        frames.push(self.link.frame());
        frames.push(F::Head(self.word));
        frames.extend(follow.iter().copied());
        frames
    }

    fn typed(self, base: Typed) -> Typed {
        Typed { fold_tense: base.fold_tense || self.link.folds_tense(), ..base }
    }
}

const NOUN_HEAD_FRAMES: usize = 3;

pub fn noun_head_bare(head: NounHead, follow: &[Frame]) -> Option<FrameEnding> {
    (NOUN_HEAD_FRAMES + follow.len() <= MAX_FRAMES)
        .then(|| link_head(intern(head.frames_with(follow).as_slice()), head.typed(Typed::NONE)))
}

pub fn noun_head_copula(
    head: NounHead,
    follow: &[Frame],
    copula: FrameEnding,
    negative: bool,
    past: bool,
    polite: bool,
) -> Option<FrameEnding> {
    if NOUN_HEAD_FRAMES + follow.len() + 1 > MAX_FRAMES {
        return None;
    }
    let tail = copula.frames.strip_prefix(&[F::Copula]).unwrap_or(copula.frames);
    let mut frames = head.frames_with(follow);
    frames.push(F::Copula);
    if negative && !tail.contains(&F::Negate) {
        frames.push(F::Negate);
    }
    if past && !tail.contains(&F::Past) {
        frames.push(F::Past);
    }
    if negative && polite && !tail.contains(&F::Polite) {
        frames.push(F::Polite);
    }
    if frames.len() + tail.len() > MAX_FRAMES {
        return None;
    }
    frames.extend(tail.iter().copied());
    let typed = head.typed(copula.typed);
    Some(FrameEnding { trail: copula.trail, ..link_head(intern(frames.as_slice()), typed) })
}

pub fn head_copula_closed_with(ending: FrameEnding, relation: FrameEnding) -> Option<FrameEnding> {
    let [relation_frame @ F::Relation(_)] = relation.frames else {
        return None;
    };
    let [lead @ .., F::Final(FM::Declarative)] = ending.frames else {
        return None;
    };
    let copula_at = lead.iter().rposition(|frame| *frame == F::Copula)?;
    let is_copula_body = |frame: &Frame| matches!(frame, F::Negate | F::Past | F::Polite);
    let closable = ending.head && lead[copula_at + 1..].iter().all(is_copula_body);
    if !closable || lead.len() >= MAX_FRAMES {
        return None;
    }
    let mut frames = Frames::new();
    frames.extend(lead.iter().copied());
    frames.push(*relation_frame);
    let typed = Typed { fold_tense: ending.typed.fold_tense, ..Typed::NONE };
    Some(FrameEnding { trail: relation.trail, ..link_head(intern(frames.as_slice()), typed) })
}

pub fn closes_head_with(ending: FrameEnding, relation: Rel) -> bool {
    ending.head && ending.frames.last() == Some(&F::Relation(relation))
}

pub fn embedded_question(prospective: bool, foci: &[Particle]) -> FrameEnding {
    if !prospective && foci.is_empty() {
        return EMBEDDED_QUESTION_PLAIN;
    }
    let mut frames = Frames::new();
    if prospective {
        frames.push(prosp());
    }
    frames.push(F::EmbeddedQuestion);
    frames.extend(foci.iter().map(|particle| foc(*particle)));
    link_frames(intern(frames.as_slice()), Typed::NONE)
}

pub fn embedded_question_copula(prospective: bool, tail: &'static str) -> FrameEnding {
    let mut frames = Frames::new();
    if prospective {
        frames.push(prosp());
    }
    frames.push(F::EmbeddedQuestion);
    frames.push(F::Fixed { text: tail, mode: FixedMode::Attach });
    link_frames(intern(frames.as_slice()), Typed::NONE)
}

macro_rules! not_that_ends {
    (@typed) => { Typed::NONE };
    (@typed $typed:expr) => { $typed };
    ($list:ident;
     $($(#[$doc:meta])* $name:ident = $ge:expr, [$($frame:expr),* $(,)?] $(, $typed:expr)?;)*) => {
        $( $(#[$doc])* pub const $name: Self = NotThatEnd {
            ge: $ge,
            rest: &[$($frame),*],
            typed: not_that_ends!(@typed $($typed)?),
        }; )*
        pub const $list: &[NotThatEnd] = &[$(Self::$name),*];
    };
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NotThatEnd {
    ge: bool,
    rest: &'static [Frame],
    typed: Typed,
}

impl NotThatEnd {
    const fn plain(ge: bool, rest: &'static [Frame]) -> Self {
        NotThatEnd { ge, rest, typed: Typed::NONE }
    }

    pub fn same_tail(&self, other: &NotThatEnd) -> bool {
        self.rest == other.rest && self.typed == other.typed
    }

    pub fn asks_wonder_or_question(&self) -> bool {
        self.rest
            .iter()
            .any(|frame| *frame == F::Modal(M::Wonder) || *frame == F::Final(FM::Question))
    }

    pub const fn bare(asks: bool) -> Self {
        if asks {
            Self::plain(false, &[F::Final(FM::Question)])
        } else {
            Self::plain(false, &[F::Final(FM::Unmarked)])
        }
    }
    not_that_ends! { ALL;
        PAST = false, [F::Past, F::Final(FM::Unmarked)];
        POLITE_PAST = false, [F::Past, F::Polite, F::Final(FM::Unmarked)];
        POLITE_PAST_RECALL = false, [F::Past, F::Polite, F::Modal(M::Recall)];
        POLITE = false, [F::Polite, F::Final(FM::Unmarked)];
        POLITE_CONFIRM = false, [F::Polite, F::Final(FM::Confirm)];
        WONDER = false, [F::Modal(M::Wonder)];
        POLITE_WONDER = false, [F::Polite, F::Modal(M::Wonder)];
        POLITE_GUESS = false, [F::Polite, F::Modal(M::Guess)];
        CASUAL_GUESS = false, [F::Modal(M::Guess)];
        QUOTE_WONDER = false, [F::Modal(M::Wonder), quote()];
        QUOTE_WONDER_NA = true, [F::Modal(M::Wonder), quote()];
        PAST_WONDER = false, [F::Past, F::Modal(M::Wonder)];
        PAST_QUOTE_WONDER = false, [F::Past, F::Modal(M::Wonder), quote()];
        EMBEDDED_QUESTION = false, [F::EmbeddedQuestion];
        DENY = true, [F::Final(FM::Assertive)];
        BECAUSE = true, [rel(R::Reason)];
        CONNECTIVE = true, [rel(R::Replace)];
        ISNT = false, [F::Final(FM::Question)], RHETORICAL;
        WONDER_GE = true, [F::Modal(M::Wonder)];
        GUESS_CONCESSIVE = true, [F::Modal(M::Guess), rel(R::Concessive)];
        GUESS_AND = true, [F::Modal(M::Guess), rel(R::And)];
        GUESS_REASON = true, [F::Modal(M::Guess), rel(R::Reason)];
        GUESS_REASON_POLITE =
            true, [F::Modal(M::Guess), rel(R::Reason), F::Polite, F::Final(FM::Trail)];
        GUESS_QUOTE = true, [F::Modal(M::Guess), quote()];
        MAYBE = true, [F::Modal(M::Possible)];
        MAYBE_POLITE = true, [F::Polite, F::Modal(M::Possible)];
        MAYBE_STEM = true, [F::Modal(M::Possible)],
            Typed { split_next: Some(SplitNext::Shireru), ..Typed::NONE };
        WONDER_ENUM = true, [F::Modal(M::Wonder), fixed("라든가")];
        WONDER_DEGREE = true, [F::Modal(M::Wonder), fixed(" 싶을 정도로")];
        QUOTED = true, [quote()];
        QUOTED_ADNOMINAL = true, [quote(), tensed()];
        ADNOMINAL = true, [tensed()];
        REASONED = true, [rel(R::Sequence)];
        BACKGROUND = true, [rel(R::Background)];
        CONDITION = true, [rel(R::Condition)];
        PROTEST = false, [fixed("란 말이야")];
    }
}

pub fn not_that(formal: bool, tail: NotThatEnd, bare_noun: bool) -> FrameEnding {
    let mut frames = Frames::new();
    if bare_noun {
        frames.push(foc(P::Subject));
    } else {
        frames.push(tensed());
        frames.push(if formal {
            geot()
        } else if tail.ge {
            F::Head("게")
        } else {
            F::Head("거")
        });
    }
    frames.extend([F::Copula, F::Negate]);
    frames.extend(tail.rest.iter().copied());
    link_frames(intern(frames.as_slice()), Typed { literary: formal, ..tail.typed })
}

#[derive(Clone, Copy, Debug)]
pub struct NotThatParts {
    pub formal: bool,
    pub bare_noun: bool,
    pub tail: NotThatEnd,
}

pub fn not_that_parts(ending: FrameEnding) -> Option<NotThatParts> {
    let frame_ending = ending;
    if frame_ending.trail {
        return None;
    }
    let (bare_noun, ge, rest) = match frame_ending.frames {
        [F::Adnominal(A::Tensed), F::Head(head @ ("거" | "게" | "것")), F::Copula, F::Negate, rest @ ..] => {
            (false, *head == "게", rest)
        }
        [F::Focus(P::Subject), F::Copula, F::Negate, rest @ ..] => (true, false, rest),
        _ => return None,
    };
    Some(NotThatParts {
        formal: frame_ending.typed.literary,
        bare_noun,
        tail: NotThatEnd { ge, rest, typed: Typed { literary: false, ..frame_ending.typed } },
    })
}

pub fn is_not_that(ending: FrameEnding) -> bool {
    not_that_parts(ending).is_some()
}

pub fn is_not_that_tail(ending: FrameEnding, formal: bool, tail: NotThatEnd) -> bool {
    not_that_parts(ending).is_some_and(|parts| parts.formal == formal && parts.tail.same_tail(&tail))
}

pub fn with_not_that_tail(ending: FrameEnding, tail: NotThatEnd) -> FrameEnding {
    match not_that_parts(ending) {
        Some(parts) => not_that(parts.formal, tail, parts.bare_noun),
        None => ending,
    }
}

pub fn guess_after_negation(ending: FrameEnding) -> (FrameEnding, bool) {
    let Some(parts) = not_that_parts(ending) else {
        return (ending, false);
    };
    let (polite, rest) = match parts.tail.rest {
        [F::Polite, rest @ ..] => (true, rest),
        rest => (false, rest),
    };
    let ending = match rest {
        [F::Modal(M::Wonder)] => FrameEnding::WONDER_GEOL,
        [F::Modal(M::Guess)] => link_frames(intern(&[F::Copula, F::Modal(M::Guess)]), parts.tail.typed),
        rest => link_frames(intern(rest), parts.tail.typed),
    };
    (ending, polite)
}

pub fn question_not_that(tail: NotThatEnd) -> FrameEnding {
    let mut frames = fr![F::EmbeddedQuestion, foc(P::Subject), F::Copula, F::Negate];
    frames.extend(tail.rest.iter().copied());
    link_frames(intern(frames.as_slice()), tail.typed)
}

impl FrameEnding {
    pub const fn name_topic(also: bool) -> FrameEnding {
        if also {
            link_head!([foc(P::Also)], Typed::NONE)
        } else {
            link_head!([foc(P::Topic)], Typed::NONE)
        }
    }

    pub fn fixed_word(text: &'static str) -> FrameEnding {
        link_head(intern(&[fixed_as(text, FixedMode::Replace)]), Typed::NONE)
    }

    pub fn attach(text: &'static str) -> FrameEnding {
        link_head(intern(&[fixed_as(text, FixedMode::Attach)]), Typed::NONE)
    }

    pub fn dano(suffix: &'static str) -> FrameEnding {
        link_head(intern(with_text(fr![fixed("(이)니")], suffix).as_slice()), Typed::NONE)
    }

    pub fn farewell(text: &'static str) -> FrameEnding {
        link_head(intern(&[fixed_as(text, FixedMode::CopulaReplace)]), Typed::NONE)
    }
}

macro_rules! by_particle {
    ($p:expr, $before:tt, $after:tt, $typed:expr; $($name:ident),+ $(,)?) => {
        match $p {
            $(P::$name => by_particle!(@one $before, $after, $typed, $name),)+
            _ => panic!("not a particle after the head noun family"),
        }
    };
    (@one [$($before:expr),*], [$($after:expr),*], $typed:expr, $name:ident) => {
        link_head!([$($before,)* foc(P::$name) $(, $after)*], $typed)
    };
}

macro_rules! by_mood {
    ($mood:expr, $arm:ident) => {
        match $mood {
            FrameEnding::DECLARATIVE => $arm!(F::Final(FM::Declarative), false),
            FrameEnding::QUESTION => $arm!(F::Final(FM::Question), false),
            FrameEnding::ASSERTIVE => $arm!(F::Final(FM::Assertive), false),
            FrameEnding::EXCLAMATIVE => $arm!(F::Final(FM::Exclamative), false),
            FrameEnding::CONFIRM => $arm!(F::Final(FM::Confirm), false),
            FrameEnding::WONDER => $arm!(F::Modal(M::Wonder), false),
            FrameEnding::IMPERATIVE => $arm!(F::Final(FM::Imperative), false),
            FrameEnding::PROPOSITIVE => $arm!(F::Final(FM::Propositive), false),
            FrameEnding::RECALL => $arm!(F::Modal(M::Recall), false),
            FrameEnding::RECALL_COPULA => $arm!(F::Modal(M::Recall), true),
            FrameEnding::PROHIBITIVE => $arm!(F::Final(FM::Prohibitive), false),
            FrameEnding::REQUEST => $arm!(F::Final(FM::Request), false),
            FrameEnding::REMINDER => $arm!(F::Modal(M::Reminder), false),
            FrameEnding::HEARSAY => $arm!(F::Modal(M::Hearsay), false),
            FrameEnding::OBLIGATION_REMINDER => $arm!(F::Modal(M::ObligationReminder), false),
            FrameEnding::RESOLVE => $arm!(F::Modal(M::Resolve), false),
            _ => panic!("not a sentence-final modal ending"),
        }
    };
}

const fn mood_typed(frame: Frame, wh_head: bool) -> Typed {
    Typed { fold_tense: true, casual_final: matches!(frame, F::Final(FM::Declarative)), wh_head, ..Typed::NONE }
}

pub const fn only_quote_no(p: Particle) -> FrameEnding {
    match p {
        P::Dative => link_head!([prosp(), F::Head("뿐"), F::Copula, quote(), rel(R::Background)], FOLD_TENSE),
        P::Topic => link_head!([prosp(), F::Head("뿐"), F::Copula, quote(), tensed(), geot(), foc(P::Topic)], FOLD_TENSE),
        P::Subject => link_head!([prosp(), F::Head("뿐"), F::Copula, quote(), tensed(), geot(), foc(P::Subject)], FOLD_TENSE),
        P::Also => link_head!([prosp(), F::Head("뿐"), F::Copula, quote(), tensed(), geot(), foc(P::Also)], FOLD_TENSE),
        P::Object => link_head!([prosp(), F::Head("뿐"), F::Copula, quote(), tensed(), geot(), foc(P::Object)], FOLD_TENSE),
        _ => panic!("not a particle after 뿐 + って + の"),
    }
}
pub fn only_than(particle: &'static str) -> FrameEnding {
    match particle_of(particle) {
        None => link_head!([gi(), foc(P::Only), tensed(), geot(), fixed("보다")], FOLD_TENSE),
        Some(p) => by_particle!(p, [gi(), foc(P::Only), tensed(), geot(), fixed("보다")], [], FOLD_TENSE; Topic, Also),
    }
}
pub const fn only_mood(mood: FrameEnding) -> FrameEnding {
    macro_rules! arm {
        ($f:expr, $wh:expr) => {{
            const FRAMES: &[Frame] = &[prosp(), F::Head("뿐"), F::Copula, $f];
            link_head(FRAMES, mood_typed($f, $wh))
        }};
    }
    by_mood!(mood, arm)
}

pub const DAKE_RELATIONS: [Rel; 3] = [Rel::And, Rel::Reason, Rel::Background];

pub const COPULA_HEAD_RELATIONS: [Rel; 4] = [R::And, R::Reason, R::Background, R::CondDeclarative];

pub fn just_did_mood(mood: FrameEnding) -> FrameEnding {
    if mood == FrameEnding::DECLARATIVE {
        return JUST_DID;
    }
    macro_rules! arm {
        ($f:expr, $wh:expr) => {{
            const FRAMES: &[Frame] = &[bakari(), past_adn(), F::Head("참"), F::Copula, $f];
            link_head(FRAMES, Typed { wh_head: $wh, ..Typed::NONE })
        }};
    }
    by_mood!(mood, arm)
}

pub const fn just_did_relation(r: Rel) -> FrameEnding {
    match r {
        R::And => link_head!([bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::And)], Typed::NONE),
        R::Reason => JUST_DID_REASON,
        R::Background => JUST_DID_BACKGROUND,
        R::CondDeclarative => {
            link_head!([bakari(), past_adn(), F::Head("참"), F::Copula, rel(R::CondDeclarative)], Typed::NONE)
        }
        _ => panic!("not a connective after 참"),
    }
}

pub fn purpose_mood(mood: FrameEnding) -> FrameEnding {
    if mood == FrameEnding::DECLARATIVE {
        return PURPOSE_FINAL;
    }
    macro_rules! arm {
        ($f:expr, $wh:expr) => {{
            const FRAMES: &[Frame] = &[gi(), F::Head("위해서"), F::Copula, $f];
            link_head(FRAMES, mood_typed($f, $wh))
        }};
    }
    by_mood!(mood, arm)
}

pub const fn purpose_relation(r: Rel) -> FrameEnding {
    match r {
        R::And => link_head!([gi(), F::Head("위해서"), F::Copula, rel(R::And)], FOLD_TENSE),
        R::Reason => link_head!([gi(), F::Head("위해서"), F::Copula, rel(R::Reason)], FOLD_TENSE),
        R::Background => link_head!([gi(), F::Head("위해서"), F::Copula, rel(R::Background)], FOLD_TENSE),
        R::CondDeclarative => PURPOSE_IF,
        _ => panic!("not a connective after 위해서"),
    }
}

pub const fn only_relation(r: Rel) -> FrameEnding {
    match r {
        R::And => link_head!([prosp(), F::Head("뿐"), F::Copula, rel(R::And)], FOLD_TENSE),
        R::Reason => link_head!([prosp(), F::Head("뿐"), F::Copula, rel(R::Reason)], FOLD_TENSE),
        R::Background => link_head!([prosp(), F::Head("뿐"), F::Copula, rel(R::Background)], FOLD_TENSE),
        _ => panic!("not a connective after 뿐"),
    }
}

pub const fn quote_dake_relation(r: Rel) -> FrameEnding {
    match r {
        R::And => link!([quote(), tensed(), geot(), F::Head("뿐"), F::Copula, rel(R::And)], Typed::NONE),
        R::Reason => link!([quote(), tensed(), geot(), F::Head("뿐"), F::Copula, rel(R::Reason)], Typed::NONE),
        R::Background => link!([quote(), tensed(), geot(), F::Head("뿐"), F::Copula, rel(R::Background)], Typed::NONE),
        _ => panic!("not a connective after 라는 것뿐"),
    }
}

pub const fn quote_dake_mood(mood: FrameEnding) -> FrameEnding {
    macro_rules! arm {
        ($f:expr, $wh:expr) => {{
            const FRAMES: &[Frame] = &[quote(), tensed(), geot(), F::Head("뿐"), F::Copula, $f];
            link_frames(FRAMES, Typed { wh_head: $wh, ..Typed::NONE })
        }};
    }
    by_mood!(mood, arm)
}

pub const fn cause_mood(mood: FrameEnding) -> FrameEnding {
    macro_rules! arm {
        ($f:expr, $wh:expr) => {{
            const FRAMES: &[Frame] = &[gi(), F::Head("때문"), F::Copula, $f];
            link_head(FRAMES, mood_typed($f, $wh))
        }};
    }
    by_mood!(mood, arm)
}

#[derive(Clone, Copy)]
pub struct BakariNotThat {
    pub just_did: bool,
    pub polite: bool,
    pub asks: bool,
    pub ironic: bool,
}

pub const fn bakari_not_that(shape: BakariNotThat) -> FrameEnding {
    let BakariNotThat { just_did, polite, asks, ironic } = shape;
    if just_did && ironic {
        return if polite {
            link_head!([bakari(), F::Polite, F::Modal(M::Reminder)], RHETORICAL)
        } else {
            link_head!([bakari(), F::Modal(M::Reminder)], RHETORICAL)
        };
    }
    match (just_did, polite, asks) {
        (true, false, false) => link_head!([bakari(), past_adn(), F::Head("게"), F::Copula, F::Negate, decl()], CASUAL),
        (true, true, false) => {
            link_head!([bakari(), past_adn(), F::Head("게"), F::Copula, F::Negate, F::Polite, decl()], CASUAL)
        }
        (true, false, true) => {
            link_head!([bakari(), past_adn(), F::Head("게"), F::Copula, F::Negate, question()], RHETORICAL)
        }
        (true, true, true) => {
            link_head!([bakari(), past_adn(), F::Head("게"), F::Copula, F::Negate, F::Polite, question()], RHETORICAL)
        }
        (false, false, false) => link_head!([tensed(), F::Head("게"), F::Copula, F::Negate, decl()], CASUAL),
        (false, true, false) => {
            link_head!([tensed(), F::Head("게"), F::Copula, F::Negate, F::Polite, decl()], CASUAL)
        }
        (false, false, true) => link_head!([tensed(), F::Head("게"), F::Copula, F::Negate, question()], RHETORICAL),
        (false, true, true) => {
            link_head!([tensed(), F::Head("게"), F::Copula, F::Negate, F::Polite, question()], RHETORICAL)
        }
    }
}

pub fn bakari_negative_closing(
    just_did: bool,
    polite: bool,
    closing: FrameEnding,
) -> FrameEnding {
    let mut rest = Frames::new();
    if polite {
        rest.push(F::Polite);
    }
    rest.extend(closing.frames.iter().copied());
    let negative = not_that(
        false,
        NotThatEnd {
            ge: true,
            rest: intern(rest.as_slice()),
            typed: Typed {
                casual_final: true,
                ..closing.typed
            },
        },
        false,
    );
    let mut frames = Frames::new();
    if just_did {
        frames.push(bakari());
        frames.push(past_adn());
        frames.extend(negative.frames[1..].iter().copied());
    } else {
        frames.extend(negative.frames.iter().copied());
    }
    FrameEnding {
        trail: closing.trail,
        ..link_head(intern(frames.as_slice()), negative.typed)
    }
}

pub fn until_time_particle(particle: &'static str) -> FrameEnding {
    match particle_of(particle) {
        None => UNTIL_TIME,
        Some(p) => by_particle!(
            p, [prosp(), F::Head("때"), foc(P::Until)], [], Typed::NONE;
            Topic, Also, Genitive, Subject, Object
        ),
    }
}
fn with_particle_run(head: &[Frame], foci: &[Particle], typed: Typed) -> FrameEnding {
    let mut frames = Frames::new();
    frames.extend(head.iter().copied());
    frames.extend(foci.iter().map(|particle| foc(*particle)));
    link_head(intern(frames.as_slice()), typed)
}
pub fn until_time_run(foci: &[Particle]) -> FrameEnding {
    with_particle_run(&[prosp(), F::Head("때"), foc(P::Until)], foci, Typed::NONE)
}
pub fn only_clause_run(foci: &[Particle]) -> FrameEnding {
    with_particle_run(&[tensed(), geot(), foc(P::Only)], foci, Typed::NONE)
}
pub fn bakari_only_run(foci: &[Particle]) -> FrameEnding {
    with_particle_run(&[gi(), foc(P::Only)], foci, Typed::NONE)
}
pub const fn degree_of(with_no: bool) -> FrameEnding {
    if with_no {
        link_head!([prosp(), F::Head("정도"), foc(P::Genitive)], Typed::NONE)
    } else {
        link_head!([prosp(), F::Head("정도"), foc(P::Means)], Typed::NONE)
    }
}
pub const fn like_to_point(with_ni: bool) -> FrameEnding {
    if with_ni {
        link_head!([prosp(), F::Head("듯"), F::Adverbial(None)], Typed::NONE)
    } else {
        link_head!([prosp(), F::Head("듯"), tensed()], Typed::NONE)
    }
}

pub const fn degree_exclusive() -> FrameEnding {
    link_head!([prosp(), F::Head("정도"), foc(P::Bakke)], FOLD_TENSE)
}

pub fn than(also: &'static str, nominalized: bool) -> FrameEnding {
    match (particle_of(also), nominalized) {
        (None, true) => link_head!([gi(), fixed("보다")], Typed::NONE),
        (None, false) => link_head!([tensed(), geot(), fixed("보다")], Typed::NONE),
        (Some(p), true) => by_particle!(p, [gi(), fixed("보다")], [], Typed::NONE; Topic, Also),
        (Some(p), false) => by_particle!(p, [tensed(), geot(), fixed("보다")], [], Typed::NONE; Topic, Also),
    }
}
pub fn etc(suffix: &'static str) -> FrameEnding {
    match particle_of(suffix) {
        None => link_head!([tensed(), F::Head("등")], Typed::NONE),
        Some(p) => by_particle!(
            p, [tensed(), F::Head("등")], [], Typed::NONE;
            Genitive, Object, Subject, Dative, Means, Topic, Also
        ),
    }
}
pub fn no_ni(suffix: &'static str) -> FrameEnding {
    match particle_of(suffix) {
        Some(p) => by_particle!(p, [tensed(), F::Head("데")], [], Typed::NONE; Topic, Also),
        None => panic!("not a particle after の + に"),
    }
}
pub fn question_etc(suffix: &'static str) -> FrameEnding {
    match particle_of(suffix) {
        None => link_head!([F::EmbeddedQuestion, F::Head("등")], Typed::NONE),
        Some(p) => by_particle!(
            p, [F::EmbeddedQuestion, F::Head("등")], [], Typed::NONE;
            Genitive, Object, Subject, Dative, Means, Topic, Also
        ),
    }
}
pub fn noun_clause_tail(tail: &'static str) -> FrameEnding {
    macro_rules! tail {
        ($text:literal) => {
            link_head!([tensed(), word($text)], Typed::NONE)
        };
    }
    match tail {
        "것이" => noun_clause(P::Subject),
        "것을" => noun_clause(P::Object),
        "것보다" => than("", false),
        "걸까 하고" => tail!("걸까 하고"),
        "것밖에" => tail!("것밖에"),
        "정도밖에" => tail!("정도밖에"),
        "것만이" => tail!("것만이"),
        "것만은" => tail!("것만은"),
        "것은 말이야" => tail!("것은 말이야"),
        "것도 그렇지만" => tail!("것도 그렇지만"),
        "거라든가" => tail!("거라든가"),
        "것과는" => tail!("것과는"),
        "것만" => tail!("것만"),
        "것 정도" => tail!("것 정도"),
        "것만큼" => tail!("것만큼"),
        "것까지" => tail!("것까지"),
        "걸까 하고는" => tail!("걸까 하고는"),
        "걸까 하고도" => tail!("걸까 하고도"),
        "건가 하고" => tail!("건가 하고"),
        "건지라든가" => tail!("건지라든가"),
        "건지조차" => tail!("건지조차"),
        "듯한" => tail!("듯한"),
        "듯이" => tail!("듯이"),
        "것만 못하다" => tail!("것만 못하다"),
        _ => panic!("unknown tail of nominal の"),
    }
}

pub fn purpose_ni(suffix: &'static str) -> FrameEnding {
    match particle_of(suffix) {
        None => link_head!([gi(), foc(P::Dative)], Typed::NONE),
        Some(p) => by_particle!(p, [gi(), foc(P::Dative)], [], Typed::NONE; Topic, Also),
    }
}
pub fn ji_particle(josa: &'static str) -> FrameEnding {
    match particle_of(josa) {
        Some(p) => by_particle!(p, [fixed("지")], [], Typed::NONE; Topic, Also),
        None => panic!("not a particle after 지"),
    }
}
pub fn purpose_ra(josa: &'static str) -> FrameEnding {
    match particle_of(josa) {
        Some(p) => relation_focus(R::Purpose, p),
        None => panic!("not a particle after 러"),
    }
}

pub const fn good_too(connective: bool) -> FrameEnding {
    if connective {
        link_head!([tensed(), geot(), foc(P::Also), word("좋다"), rel(R::And)], Typed::NONE)
    } else {
        link_head!([tensed(), geot(), foc(P::Also), word("좋다"), decl()], CASUAL)
    }
}
pub fn cond_wish(tail: &'static str) -> FrameEnding {
    let mut frames = fr![rel(R::Condition), fixed("바람")];
    if !tail.is_empty() {
        frames.push(word(tail));
    }
    link_head(intern(frames.as_slice()), Typed::NONE)
}
pub fn cond_condition(tail: &'static str) -> FrameEnding {
    if tail.is_empty() {
        return relation(R::Condition);
    }
    link_head(intern(&[rel(R::Condition), word(tail)]), Typed::NONE)
}
pub fn cond_declarative(tail: &'static str) -> FrameEnding {
    if tail.is_empty() {
        return relation(R::CondDeclarative);
    }
    link_head(intern(&[rel(R::CondDeclarative), word(tail)]), Typed::NONE)
}

fn particle_of(text: &str) -> Option<Particle> {
    Some(match text {
        "" => return None,
        "는" | "은" => P::Topic,
        "도" => P::Also,
        "가" | "이" => P::Subject,
        "을" | "를" => P::Object,
        "의" => P::Genitive,
        "에" => P::Dative,
        "에서" => P::Locative,
        "으로" | "로" => P::Means,
        "과" | "와" => P::With,
        "만" => P::Only,
        "밖에" => P::Bakke,
        "까지" => P::Until,
        "라도" => P::EvenRado,
        "조차" => P::EvenJocha,
        other => panic!("unknown particle argument {other:?}"),
    })
}

pub fn gi_particle(particle: &'static str) -> FrameEnding {
    match particle {
        "" => FrameEnding::NOMINALIZED,
        "도" => ALTERNATIVE_ALSO,
        "라도" => GI_RADO,
        "보다" => than("", true),
        "보다는" => than("는", true),
        "는" => GI_TOPIC,
        _ => panic!("not a particle after 기"),
    }
}
