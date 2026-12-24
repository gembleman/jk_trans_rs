use super::*;

pub fn zu_prohibition_head(head: Option<&Token>, katakana_n: bool) -> bool {
    head.is_some_and(|head| {
        head.is(pos::VERB)
            && (head.conjugation_type.is(ctype::MODERN_ICHIDAN)
                || head.conjugation_type.is(ctype::KA_IRREGULAR)
                || (katakana_n && head.conjugation_type.is(ctype::GODAN_RA)))
            && head.lemma.sense_free().ends_with('る')
            && !crate::transfer::rewrite_table::CommonList::StativeIchidanVerbs
                .contains(head.lemma_before_choice())
    })
}
