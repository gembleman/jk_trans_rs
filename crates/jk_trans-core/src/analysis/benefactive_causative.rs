use crate::mecab::{BoundaryKind, CostedDocument, LatticeConstraint, MecabAnalyzer, MecabError};
use crate::token::{pos, Token};

use super::hiragana_vowel;

const TE_FORM_HINT: &str = "せて";
const CAUSATIVE_ENDING: char = 'せ';
const IRREALIS_VOWEL: char = 'あ';
const KURERU_LEMMA: &str = "呉れる";
const KUDASARU_LEMMA: &str = "下さる";
const GODAN_SA_DICTIONARY_FORM: char = 'す';

fn reads_as_sa_potential_of_irrealis(verb: &Token) -> bool {
    verb.is_godan_potential_verb()
        && verb.lemma_base_untagged().ends_with(GODAN_SA_DICTIONARY_FORM)
        && verb
            .surface
            .strip_suffix(CAUSATIVE_ENDING)
            .and_then(|stem| stem.chars().next_back())
            .and_then(hiragana_vowel)
            == Some(IRREALIS_VOWEL)
}

pub fn benefactive_causative_boundaries(
    analyzer: &MecabAnalyzer,
    text: &str,
    base: &[LatticeConstraint],
    known: Option<CostedDocument>,
) -> Result<(Vec<LatticeConstraint>, Option<CostedDocument>), MecabError> {
    if !text.contains(TE_FORM_HINT) {
        return Ok((Vec::new(), known));
    }
    let costed = match known {
        Some(costed) => costed,
        None => analyzer.analyze_costed_with_constraints(text, base)?,
    };
    let constraints = costed
        .document
        .tokens
        .windows(3)
        .filter(|window| {
            let benefactive = &window[2].token;
            reads_as_sa_potential_of_irrealis(&window[0].token)
                && window[1].token.is_te_de()
                && (benefactive.is_receive_benefactive_aux()
                    || benefactive.has_give_benefactive_lemma()
                    || benefactive.is_lemma(pos::VERB_NON_INDEPENDENT, KURERU_LEMMA)
                    || benefactive.is_lemma(pos::VERB_NON_INDEPENDENT, KUDASARU_LEMMA))
        })
        .map(|window| {
            let split = window[0].source_range.end - CAUSATIVE_ENDING.len_utf8();
            LatticeConstraint::Boundary(split, BoundaryKind::Token)
        })
        .collect();
    Ok((constraints, Some(costed)))
}
