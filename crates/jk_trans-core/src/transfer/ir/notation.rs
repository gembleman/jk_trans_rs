use super::*;

impl Typed {
    pub fn notation(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let flags = [
            (self.literary, "literary"),
            (self.casual_final, "casual_final"),
            (self.rhetorical, "rhetorical"),
            (self.fold_tense, "fold_tense"),
            (self.question_mark, "question_mark"),
            (self.spoken, "spoken"),
            (self.volitional, "volitional"),
            (self.wh_head, "wh_head"),
            (self.renyou_stop, "renyou_stop"),
            (self.na_form, "na_form"),
            (self.te_form, "te_form"),
            (self.tte_quote, "tte_quote"),
            (self.unmarked_ask, "unmarked_ask"),
            (self.deliberative, "deliberative"),
            (self.asked_by_mark, "asked_by_mark"),
            (self.aux_mood == Some(AuxMood::Imperative), "aux_imperative"),
            (self.aux_mood == Some(AuxMood::Benefactive), "aux_benefactive"),
            (self.aux_mood == Some(AuxMood::Volitional), "aux_volitional"),
            (self.ni_form, "ni_form"),
            (self.manner, "manner"),
            (self.copula_body == Some(CopulaBody::Honorific), "copula_honorific"),
            (self.copula_body == Some(CopulaBody::Concessive), "copula_concessive"),
            (self.copula_body == Some(CopulaBody::ConcessiveShaped), "copula_concessive_shaped"),
            (self.copula_body == Some(CopulaBody::Particled), "copula_particled"),
            (self.final_shade == Some(FinalShade::GivePromise), "final_give_promise"),
            (self.final_shade == Some(FinalShade::GivePromiseAsking), "final_give_promise_asking"),
            (self.final_shade == Some(FinalShade::KeepPlain), "final_keep_plain"),
            (self.final_shade == Some(FinalShade::StatesFact), "final_states_fact"),
            (self.final_shade == Some(FinalShade::HumbleVolitional), "final_humble_volitional"),
            (self.final_shade == Some(FinalShade::InvitationQuestion), "final_invitation_question"),
            (self.final_shade == Some(FinalShade::WillQuestion), "final_will_question"),
            (self.hayaku, "hayaku"),
            (self.retro == Some(Retro::Intention), "retro_intention"),
            (self.retro == Some(Retro::Progressive), "retro_progressive"),
        ];
        for (on, name) in flags {
            if on {
                parts.push(name.to_owned());
            }
        }
        if let Some(next) = self.split_next {
            parts.push(format!("split_next={next:?}"));
        }
        if parts.is_empty() { "-".to_owned() } else { parts.join(",") }
    }
}

pub fn trace_body(kind: &super::super::plan::PlanNodeKind) -> Option<String> {
    use super::super::grammar::nominal_chain::NominalTail;
    use super::super::plan::PlanNodeKind;
    let inflection = match kind {
        PlanNodeKind::Predicate(chain) => &chain.inflection,
        PlanNodeKind::Nominal(chain) => match &chain.tail {
            NominalTail::Copula(inflection) | NominalTail::Predicate(_, inflection) => inflection,
            NominalTail::None => return None,
        },
        _ => return None,
    };
    Some(format!("{} | {}", frames_notation(&inflection.frames()), inflection.ending.typed.notation()))
}

pub fn frames_notation(frames: &[Frame]) -> String {
    frames.iter().map(|frame| format!("{frame:?}")).collect::<Vec<_>>().join(" ")
}
