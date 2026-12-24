use super::*;

macro_rules! variants {
    ($ty:ident; unit [$($unit:ident),* $(,)?]; args [$($pat:pat => [$($value:expr),* $(,)?]),* $(,)?]) => {{
        #[allow(dead_code)]
        fn exhaustive(value: $ty) {
            match value {
                $($ty::$unit => (),)*
                $($pat => (),)*
            }
        }
        let _ = exhaustive;
        #[allow(unused_mut)]
        let mut out: Vec<$ty> = vec![$($ty::$unit),*];
        $( out.extend_from_slice(&[$($value),*] as &[$ty]); )*
        out
    }};
}


fn all_quote_moods() -> Vec<QuoteMood> {
    variants!(QuoteMood; unit [
        Declarative, Question, Imperative, Propositive,
    ]; args [])
}

fn all_not_that_tails() -> Vec<NotThatEnd> {
    let mut out = vec![NotThatEnd::bare(false), NotThatEnd::bare(true)];
    out.extend_from_slice(NotThatEnd::ALL);
    out
}

const EMBEDDED_QUESTION_TAILS: [&str; 23] = [
    " 정도",
    " 정도는",
    "밖에",
    "보다",
    "보다는",
    "다",
    "야",
    "라면",
    "인데",
    "인데요",
    "겠지",
    "겠죠",
    "예요",
    "요",
    "였습니다",
    "였으니까요",
    "였다",
    "였어요",
    "뿐이었다",
    "뿐이었어요",
    "이고",
    "뿐이다",
    "뿐이에요",
];

fn all_clause_endings() -> Vec<FrameEnding> {
    let mut out = CLAUSE_NAMED.to_vec();
    for particle in [P::Topic, P::Subject, P::Object, P::Also, P::With] {
        out.push(noun_clause(particle));
    }
    let foci: [&[Particle]; 18] = [
        &[Particle::Only],
        &[Particle::Only, Particle::Subject],
        &[Particle::Only, Particle::Means, Particle::Also],
        &[Particle::Only, Particle::Topic],
        &[Particle::Dative, Particle::Also],
        &[Particle::Dative, Particle::Topic],
        &[Particle::Genitive],
        &[Particle::Topic],
        &[Particle::Subject],
        &[Particle::Object],
        &[Particle::Also],
        &[Particle::Until],
        &[Particle::Until, Particle::Topic],
        &[Particle::EvenJocha],
        &[Particle::EvenJocha, Particle::Also],
        &[Particle::Only, Particle::Means],
        &[Particle::Means],
        &[Particle::Means, Particle::Also],
    ];
    out.push(embedded_question(true, &[]));
    for prospective in [false, true] {
        out.extend(foci.iter().map(|particles| embedded_question(prospective, particles)));
        out.extend(EMBEDDED_QUESTION_TAILS.iter().map(|tail| embedded_question_copula(prospective, tail)));
    }
    for tail in all_not_that_tails() {
        out.push(question_not_that(tail));
        for formal in [false, true] {
            for bare_noun in [false, true] {
                let ending = not_that(formal, tail, bare_noun);
                if !out.contains(&ending) {
                    out.push(ending);
                }
            }
        }
    }
    out
}

fn all_quote_endings() -> Vec<FrameEnding> {
    let mut out = Vec::new();
    for mood in all_quote_moods() {
        out.push(quotative(mood));
        out.push(quote_adnominal(mood));
        out.push(insistent(mood));
        out.push(appalled_by_quote(mood));
        if mood == QuoteMood::Propositive {
            out.push(quote_tte_suffix(mood, ""));
            out.push(quote_tte_go(mood, ""));
        }
        let tails = [" 둥", " 건", " 것만으로", " 것만으로도", " 거야", " 거냐", " 거예요", " 걸까"];
        for text in tails.into_iter().chain([" 듯", " 듯이", " 줄로만"]) {
            out.push(quote_tte_suffix(mood, text));
        }
        for text in ["는", "도", " 할 정도", " 할 정도로"] {
            out.push(quote_tte_go(mood, text));
        }
    }
    for particle in [
        Particle::Topic,
        Particle::Also,
        Particle::EvenJocha,
        Particle::EvenRado,
        Particle::Bakke,
        Particle::Only,
        Particle::Until,
    ] {
        out.push(quote_focus(particle));
    }
    for particle in [Particle::Topic, Particle::Subject, Particle::Also, Particle::Object, Particle::Dative] {
        out.push(quote_no(particle));
    }
    out.push(quote_factive());
    for flag in [false, true] {
        out.push(quote_no_ka(flag));
        out.push(quote_nda(flag));
        out.push(quote_reminder(flag));
        out.push(reason_quote(flag));
    }
    for text in ["고", "는 둥", "는"] {
        out.push(quote_nado(text));
    }
    for text in [" 하는 건", " 하는 것도", " 말이야", "일까", "일까요", " 하면"] {
        out.push(toka_suffix(text));
    }
    out.extend_from_slice(QUOTE_NAMED);
    out.extend(FrameEnding::MOODS.iter().copied().map(quote_dake_mood));
    out.extend(DAKE_RELATIONS.into_iter().map(quote_dake_relation));
    out
}

fn all_connectives() -> Vec<FrameEnding> {
    let mut out = CONNECTIVE_NAMED.to_vec();
    for rel in [
        Rel::And,
        Rel::After,
        Rel::Even,
        Rel::Condition,
        Rel::CondDeclarative,
        Rel::Reason,
        Rel::Sequence,
        Rel::Concessive,
        Rel::Background,
        Rel::While,
        Rel::Alternative,
        Rel::Either,
        Rel::AsSoonAs,
        Rel::Intention,
        Rel::Deoni,
        Rel::Discovery,
        Rel::Counterfactual,
        Rel::Transition,
        Rel::Alternating,
        Rel::Carried,
    ] {
        out.push(relation(rel));
    }
    let focused: [(Rel, &[Particle]); 5] = [
        (Rel::After, &[P::Genitive, P::Topic, P::Also, P::Subject, P::EvenRado]),
        (Rel::While, &[P::Also]),
        (Rel::And, &[P::Topic]),
        (Rel::Intention, &[P::Topic, P::Also, P::EvenRado, P::EvenJocha]),
        (Rel::Sequence, &[P::Topic]),
    ];
    for (rel, particles) in focused {
        out.extend(particles.iter().map(|particle| relation_focus(rel, *particle)));
    }
    for text in [
        " 하는", "라도", "라도 좋으니까", "라도 좋다면", "부터", "가", "는", "다", "라면", "일까", "라니",
    ] {
        out.push(while_tail(text));
    }
    out
}

fn push_unseen(out: &mut Vec<FrameEnding>, ending: FrameEnding) {
    if !out.contains(&ending) {
        out.push(ending);
    }
}

fn push_flagged_heads(out: &mut Vec<FrameEnding>) {
    for flag in [false, true] {
        out.push(degree_of(flag));
        out.push(like_to_point(flag));
        out.push(good_too(flag));
    }
}

fn push_mood_heads(out: &mut Vec<FrameEnding>) {
    for mood in FrameEnding::MOODS.iter().copied() {
        out.push(only_mood(mood));
        out.push(cause_mood(mood));
        out.push(just_did_mood(mood));
        out.push(purpose_mood(mood));
    }
}

fn push_relation_heads(out: &mut Vec<FrameEnding>) {
    for relation in COPULA_HEAD_RELATIONS {
        for ending in [just_did_relation(relation), purpose_relation(relation)] {
            push_unseen(out, ending);
        }
    }
    out.push(finalize(just_did_relation(R::Reason)));
    out.push(finalize(purpose_relation(R::Reason)));
    out.extend(DAKE_RELATIONS.into_iter().map(only_relation));
}

fn push_particle_heads(out: &mut Vec<FrameEnding>) {
    for particle in [Particle::Topic, Particle::Subject, Particle::Also, Particle::Object, Particle::Dative] {
        out.push(only_quote_no(particle));
    }
    for text in ["는", "도", "의", "가", "를"] {
        out.push(until_time_particle(text));
    }
    for text in ["", "는", "도"] {
        out.push(purpose_ni(text));
        out.push(only_than(text));
        out.push(than(text, false));
        out.push(than(text, true));
    }
    for text in ["는", "도"] {
        out.push(no_ni(text));
        out.push(ji_particle(text));
    }
    for text in ["도", "는", "라도", "조차"] {
        out.push(purpose_ra(text));
    }
    for text in ["", "의", "을", "이", "에", "으로", "은", "도"] {
        out.push(etc(text));
        out.push(question_etc(text));
    }
    out.push(embedded_question(false, &[Particle::Dative]));
}

fn push_noun_clause_heads(out: &mut Vec<FrameEnding>) {
    for text in [
        "것밖에", "정도밖에", "것만이", "것만은", "것은 말이야", "것도 그렇지만", "거라든가", "것과는", "것만", "것 정도",
        "것만큼", "것까지", "걸까 하고", "걸까 하고는", "걸까 하고도", "건가 하고", "건지라든가", "건지조차", "듯한",
        "듯이", "것만 못하다",
    ] {
        out.push(noun_clause_tail(text));
    }
}

fn push_cond_heads(out: &mut Vec<FrameEnding>) {
    for text in ["", "하고", "하는", "좋겠다", "좋겠다고", "좋겠어요"] {
        out.push(cond_wish(text));
    }
    for text in ["그렇지", "하고", "그렇다는"] {
        out.push(cond_condition(text));
    }
    for text in ["하고", "말이지만요", "말이지만", "말이야"] {
        out.push(cond_declarative(text));
    }
}

fn push_bakari_not_that_heads(out: &mut Vec<FrameEnding>) {
    for just_did in [false, true] {
        for polite in [false, true] {
            for asks in [false, true] {
                for ironic in [false, true] {
                    let not_that = BakariNotThat { just_did, polite, asks, ironic };
                    push_unseen(out, bakari_not_that(not_that));
                }
            }
        }
    }
}

fn all_head_endings() -> Vec<FrameEnding> {
    let mut out = HEAD_NAMED.to_vec();
    push_flagged_heads(&mut out);
    push_mood_heads(&mut out);
    push_relation_heads(&mut out);
    push_particle_heads(&mut out);
    push_noun_clause_heads(&mut out);
    push_cond_heads(&mut out);
    push_bakari_not_that_heads(&mut out);
    out
}
fn all_tail_endings() -> Vec<FrameEnding> {
    let mut out = FrameEnding::TAILS.to_vec();
    out.extend([
        FrameEnding::name_topic(false),
        FrameEnding::name_topic(true),
        FrameEnding::fixed_word("요컨대"),
    ]);
    for text in ["요", "냐", "인가", "라든가", ""] {
        out.push(FrameEnding::attach(text));
    }
    for text in ["건강해", "잘 지내", "덕분에 말이야"] {
        out.push(FrameEnding::farewell(text));
    }
    let dano_suffixes = ["", " 하는", " 하고", " 하는 것에", " 하는 것으로"];
    let dano_topic_suffixes = [" 하는 것은", " 하는 것이", " 하는 것을", " 하는 것도", " 하는 것보다"];
    for text in dano_suffixes.into_iter().chain(dano_topic_suffixes) {
        out.push(FrameEnding::dano(text));
    }
    out
}

pub fn known_endings() -> Vec<FrameEnding> {
    let mut out = FrameEnding::PLAIN.to_vec();
    out.extend_from_slice(FrameEnding::MOODS);
    out.extend_from_slice(FrameEnding::VARIANT_SHAPES);
    for ending in all_connectives() {
        out.push(ending);
        out.push(finalize(ending));
    }
    out.extend(all_clause_endings());
    out.extend(all_quote_endings());
    out.extend(all_head_endings());
    out.extend(all_tail_endings());
    out
}
