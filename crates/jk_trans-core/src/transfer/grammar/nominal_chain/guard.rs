use jk_trans_rules_ir::nominal_guard::*;

use super::QuoteNextContext;
use crate::Token;
use crate::semantic_class::SemClass;

pub(super) trait GuardSite {
    type Context: GuardContext;

    fn holds(&self, atom: <Self::Context as GuardContext>::Atom<SemClass>) -> bool;
}

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/skeleton/nominal_guards.rs"));

fn tail_token(tail: &[Token], field: TailField) -> Option<&Token> {
    match field {
        TailField::Tail0Surface | TailField::Tail0Lemma => tail.first(),
        TailField::Tail1Surface | TailField::Tail1Lemma => tail.get(1),
        TailField::Tail2Surface | TailField::Tail2Lemma => tail.get(2),
        TailField::LastSurface => tail.last(),
    }
}

pub(super) fn tail_holds(tail: &[Token], field: TailField, class: SemClass) -> bool {
    let Some(token) = tail_token(tail, field) else {
        return crate::semantic_class::has("", class);
    };
    let text = match field {
        TailField::Tail0Lemma | TailField::Tail1Lemma | TailField::Tail2Lemma => token.lemma.text(),
        TailField::Tail0Surface | TailField::Tail1Surface | TailField::Tail2Surface | TailField::LastSurface => {
            &token.surface
        }
    };
    crate::semantic_class::has_text(text, class)
}

pub(super) fn quote_holds(quote: &QuoteNextContext<'_>, flag: QuoteFlag) -> bool {
    match flag {
        QuoteFlag::Comma => quote.is_comma(),
        QuoteFlag::NextFinal => quote.is_final(),
        QuoteFlag::NextIsHazu => quote.next_is_hazu(),
        QuoteFlag::NextIsNominal => quote.next_is_nominal(),
        QuoteFlag::NextIsShireru => quote.next_is_shireru(),
        QuoteFlag::NanteQuote => quote.quote.nante_quote(),
        QuoteFlag::NanteQuoteNegThought => quote.quote.nante_quote_neg_thought(),
        QuoteFlag::LicensesTteQuote => quote.quote.licenses_tte_quote(),
        QuoteFlag::LicensesNominalCopulaQuote => quote.quote.licenses_nominal_copula_quote(),
        QuoteFlag::QuoteAfterBreak => quote.quote.quote_after_break(),
        QuoteFlag::QuestionPunct => quote.is_question_punct(),
        QuoteFlag::HeadIsNominal => quote.head_is_nominal,
        QuoteFlag::NextIsFormalNominal => quote.next_is_formal_nominal(),
        QuoteFlag::NextKotoNai => quote.next_koto_nai(),
        QuoteFlag::NextIsIeba => quote.next_is_ieba(),
        QuoteFlag::NextIsKimatteru => quote.follow.next_is_kimatteru(),
    }
}
