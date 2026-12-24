use super::*;

const fn whole_role(_mood: QuoteMood) -> Role {
    Role::Whole
}

macro_rules! by_quote_mood {
    ($mood:expr, [$($before:expr),*], [$($after:expr),*], $typed:expr, $trail:expr, $role:expr) => {
        match $mood {
            QuoteMood::Declarative => {
                const FRAMES: &[Frame] = &[$($before,)* F::Quote(QuoteMood::Declarative), $($after),*];
                FrameEnding {
                    frames: FRAMES,
                    role: $role(QuoteMood::Declarative),
                    typed: $typed,
                    trail: $trail,
                    head: false,
                }
            }
            QuoteMood::Question => {
                const FRAMES: &[Frame] = &[$($before,)* F::Quote(QuoteMood::Question), $($after),*];
                FrameEnding {
                    frames: FRAMES,
                    role: $role(QuoteMood::Question),
                    typed: $typed,
                    trail: $trail,
                    head: false,
                }
            }
            QuoteMood::Imperative => {
                const FRAMES: &[Frame] = &[$($before,)* F::Quote(QuoteMood::Imperative), $($after),*];
                FrameEnding {
                    frames: FRAMES,
                    role: $role(QuoteMood::Imperative),
                    typed: $typed,
                    trail: $trail,
                    head: false,
                }
            }
            QuoteMood::Propositive => {
                const FRAMES: &[Frame] = &[$($before,)* F::Quote(QuoteMood::Propositive), $($after),*];
                FrameEnding {
                    frames: FRAMES,
                    role: $role(QuoteMood::Propositive),
                    typed: $typed,
                    trail: $trail,
                    head: false,
                }
            }
        }
    };
}

pub const fn quotative(mood: QuoteMood) -> FrameEnding {
    by_quote_mood!(mood, [], [], Typed::NONE, false, Role::Quote)
}
pub const fn quote_adnominal(mood: QuoteMood) -> FrameEnding {
    by_quote_mood!(mood, [], [F::Adnominal(A::Tensed)], Typed::NONE, false, Role::QuoteAdnominal)
}
pub const fn insistent(mood: QuoteMood) -> FrameEnding {
    by_quote_mood!(mood, [], [F::Fixed { text: "니까", mode: FixedMode::Attach }], Typed::NONE, true, whole_role)
}
pub const fn appalled_by_quote(mood: QuoteMood) -> FrameEnding {
    by_quote_mood!(mood, [], [F::Modal(M::Surprise)], Typed::NONE, false, whole_role)
}

const TTE_QUOTE: Typed = Typed { tte_quote: true, ..Typed::NONE };
const TTE_QUOTE_VOLITIONAL: Typed = Typed { tte_quote: true, volitional: true, ..Typed::NONE };

pub const QUOTE_FACTIVE_TEXT: &str = " 것을";

pub fn quote_factive() -> FrameEnding {
    let frames = with_text(fr![quote(), tensed()], QUOTE_FACTIVE_TEXT);
    link_frames(intern(frames.as_slice()), Typed::NONE)
}

pub fn quote_tte_suffix(mood: QuoteMood, tail: &'static str) -> FrameEnding {
    if tail.is_empty() {
        return if mood == QuoteMood::Propositive {
            by_quote_mood!(mood, [], [F::Adnominal(A::Tensed)], TTE_QUOTE_VOLITIONAL, false, Role::QuoteAdnominal)
        } else {
            quote_adnominal(mood)
        };
    }
    let frames = with_text(fr![F::Quote(mood), tensed()], tail);
    link_frames(intern(frames.as_slice()), if mood == QuoteMood::Propositive { TTE_QUOTE_VOLITIONAL } else { TTE_QUOTE })
}
pub fn quote_tte_go(mood: QuoteMood, tail: &'static str) -> FrameEnding {
    if tail.is_empty() {
        return if mood == QuoteMood::Propositive {
            by_quote_mood!(mood, [], [], TTE_QUOTE_VOLITIONAL, false, Role::Quote)
        } else {
            quotative(mood)
        };
    }
    let frames = with_text(fr![F::Quote(mood)], tail);
    link_frames(intern(frames.as_slice()), if mood == QuoteMood::Propositive { TTE_QUOTE_VOLITIONAL } else { TTE_QUOTE })
}

pub fn toka_suffix(text: &'static str) -> FrameEnding {
    let frames = with_text_nonempty(fr![quote(), fixed("든가")], text);
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub const fn quote_focus(p: Particle) -> FrameEnding {
    match p {
        P::Topic => link!([quote(), foc(P::Topic)], Typed::NONE),
        P::Also => link!([quote(), foc(P::Also)], Typed::NONE),
        P::EvenJocha => link!([quote(), foc(P::EvenJocha)], Typed::NONE),
        P::EvenRado => link!([quote(), foc(P::EvenRado)], Typed::NONE),
        P::Bakke => link!([quote(), foc(P::Bakke)], Typed::NONE),
        P::Only => link!([quote(), foc(P::Only)], Typed::NONE),
        P::Until => link!([quote(), foc(P::Until)], Typed::NONE),
        _ => panic!("not a particle after a quote"),
    }
}
pub fn quote_toka_of(mood: QuoteMood) -> FrameEnding {
    if mood == QuoteMood::Declarative {
        return TOKA;
    }
    let frames = fr![F::Quote(mood), fixed("든가")];
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub fn quote_focus_of(mood: QuoteMood, p: Particle) -> FrameEnding {
    if mood == QuoteMood::Declarative {
        return quote_focus(p);
    }
    let frames = fr![F::Quote(mood), foc(p)];
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub const fn quote_no(p: Particle) -> FrameEnding {
    match p {
        P::Topic => link!([quote(), tensed(), geot(), foc(P::Topic)], Typed::NONE),
        P::Subject => link!([quote(), tensed(), geot(), foc(P::Subject)], Typed::NONE),
        P::Also => link!([quote(), tensed(), geot(), foc(P::Also)], Typed::NONE),
        P::Object => link!([quote(), tensed(), geot(), foc(P::Object)], Typed::NONE),
        P::Dative => link!([quote(), rel(R::Background)], Typed::NONE),
        _ => panic!("not a particle after って+の"),
    }
}
pub fn quote_no_in(mood: QuoteMood, p: Particle) -> FrameEnding {
    let frames = fr![F::Quote(mood), tensed(), geot(), foc(p)];
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub fn adnominal_no(p: Particle) -> FrameEnding {
    let frames = fr![tensed(), geot(), foc(p)];
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub const fn quote_no_ka(question_mark: bool) -> FrameEnding {
    if question_mark {
        link!(
            [quote(), F::Head("말"), F::Copula, question()],
            Typed { rhetorical: true, question_mark: true, ..Typed::NONE }
        )
    } else {
        link!([quote(), F::Head("말"), F::Copula, question()], Typed { rhetorical: true, ..Typed::NONE })
    }
}
pub const fn quote_no_ka_imperative(question_mark: bool) -> FrameEnding {
    link!(
        [
            F::Quote(QuoteMood::Imperative),
            tensed(),
            geot(),
            F::Copula,
            question()
        ],
        Typed {
            rhetorical: true,
            question_mark,
            ..Typed::NONE
        }
    )
}
pub const fn quote_nda(spoken: bool) -> FrameEnding {
    if spoken {
        link!(
            [quote(), F::Head("말"), F::Copula, decl()],
            Typed { casual_final: true, spoken: true, ..Typed::NONE }
        )
    } else {
        link!([quote(), F::Head("말"), F::Copula, decl()], Typed { casual_final: true, ..Typed::NONE })
    }
}
pub const fn quote_reminder(imperative: bool) -> FrameEnding {
    if imperative {
        link!([F::Quote(QuoteMood::Imperative), F::Modal(M::Reminder)], Typed::NONE)
    } else {
        link!([quote(), F::Modal(M::Reminder)], Typed::NONE)
    }
}
pub fn quote_nado(text: &'static str) -> FrameEnding {
    let frames = with_text_nonempty(fr![F::Copula, quote()], text);
    link_frames(intern(frames.as_slice()), Typed::NONE)
}
pub const fn reason_quote(adnominal: bool) -> FrameEnding {
    if adnominal {
        link!([rel(R::Sequence), F::Copula, quote(), tensed()], Typed::NONE)
    } else {
        link!([rel(R::Sequence), F::Copula, quote()], Typed::NONE)
    }
}

pub fn only_quote_no_of(quote_no_ending: FrameEnding) -> FrameEnding {
    let frame_ending = quote_no_ending;
    let particle = match frame_ending.frames.last() {
        Some(F::Focus(p @ (P::Topic | P::Subject | P::Also | P::Object))) => *p,
        _ => P::Dative,
    };
    only_quote_no(particle)
}

pub fn quote_nda_spoken(ending: FrameEnding) -> Option<bool> {
    let frame_ending = ending;
    matches!(frame_ending.frames, [F::Quote(_), F::Head("말"), F::Copula, F::Final(FM::Declarative)])
        .then_some(frame_ending.typed.spoken)
}

pub fn is_quote_no_ka(ending: FrameEnding) -> bool {
    matches!(ending.frames, [F::Quote(_), F::Head("말"), F::Copula, F::Final(FM::Question)])
}
