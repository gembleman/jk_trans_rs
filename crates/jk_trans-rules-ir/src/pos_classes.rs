#[macro_export]
macro_rules! with_pos_classes {
    ($callback:ident) => {
        $callback! {
            AUX_VERB => ["助動詞"],
            VERB => ["動詞"],
            NOUN => ["名詞"],
            PARTICLE => ["助詞"],
            ADJECTIVE => ["形容詞"],
            FINAL_PARTICLE => ["助詞-終助詞"],
            PRONOUN => ["代名詞"],
            SUPPLEMENTARY_SYMBOL => ["補助記号"],
            ADVERB => ["副詞"],
            ADJECTIVAL_NOUN => ["形状詞"],
            CASE_PARTICLE => ["助詞-格助詞"],
            COMMA => ["補助記号-読点"],
            ADVERBIAL_PARTICLE => ["助詞-副助詞"],
            INTERJECTION => ["感動詞"],
            NOMINALIZING_PARTICLE => ["助詞-準体助詞"],
            VERB_NON_INDEPENDENT => ["動詞-非自立可能"],
            CONJUNCTIVE_PARTICLE => ["助詞-接続助詞"],
            SUFFIX_NOMINAL => ["接尾辞-名詞的"],
            ADNOMINAL => ["連体詞"],
            SUFFIX => ["接尾辞"],
            NOUN_NUMERAL => ["名詞-数詞"],
            BINDING_PARTICLE => ["助詞-係助詞"],
            PREFIX => ["接頭辞"],
            PERIOD => ["補助記号-句点"],
            NOUN_COMMON => ["名詞-普通名詞"],
            NOUN_COMMON_ADJECTIVAL_CAPABLE => ["名詞-普通名詞-形状詞可能"],
            NOUN_COMMON_ADVERBIAL_CAPABLE => ["名詞-普通名詞-副詞可能"],
            CONJUNCTION => ["接続詞"],
            SYMBOL => ["記号"],
            NOUN_PROPER_PERSON => ["名詞-固有名詞-人名"],
            ADJECTIVE_NON_INDEPENDENT => ["形容詞-非自立可能"],
            NOUN_PROPER => ["名詞-固有名詞"],
            SUFFIX_ADJECTIVAL => ["接尾辞-形容詞的"],
            ADJECTIVAL_NOUN_GENERAL => ["形状詞-一般"],
            BRACKET_OPEN => ["補助記号-括弧開"],
            NOUN_COMMON_SURU_CAPABLE => ["名詞-普通名詞-サ変可能"],
            SYMBOL_CHARACTER => ["記号-文字"],
            SUFFIX_VERBAL => ["接尾辞-動詞的"],
            ADJECTIVAL_NOUN_AUX_STEM => ["形状詞-助動詞語幹"],
            NOUN_COMMON_COUNTER_CAPABLE => ["名詞-普通名詞-助数詞可能"],
            NOUN_COMMON_GENERAL => ["名詞-普通名詞-一般"],
            NOUN_PROPER_PLACE => ["名詞-固有名詞-地名"],
            NOUN_AUX_STEM => ["名詞-助動詞語幹"],
            SUFFIX_NOMINAL_COUNTER => ["接尾辞-名詞的-助数詞"],
            VERB_GENERAL => ["動詞-一般"],
            SUPPLEMENTARY_SYMBOL_GENERAL => ["補助記号-一般"],
            SUFFIX_ADJECTIVAL_NOUN => ["接尾辞-形状詞的"],
            NOUN_COMMON_SURU_ADJECTIVAL_CAPABLE => ["名詞-普通名詞-サ変形状詞可能"],
            ADJECTIVAL_NOUN_TARI => ["形状詞-タリ"],
            NOUN_PROPER_GENERAL => ["名詞-固有名詞-一般"],
            BRACKET_CLOSE => ["補助記号-括弧閉"],
            BRACKET => ["補助記号-括弧"],
            SUFFIX_NOMINAL_GENERAL => ["接尾辞-名詞的-一般"],
            INTERJECTION_FILLER => ["感動詞-フィラー"],
            NOUN_PROPER_PERSON_SURNAME => ["名詞-固有名詞-人名-姓"],
            NOUN_PROPER_PERSON_GENERAL => ["名詞-固有名詞-人名-一般"],
            WHITESPACE => ["空白"],
            ADJECTIVE_GENERAL => ["形容詞-一般"],
            NOUN_PROPER_PLACE_COUNTRY => ["名詞-固有名詞-地名-国"],
            SUFFIX_NOMINAL_ADVERBIAL_CAPABLE => ["接尾辞-名詞的-副詞可能"],
            ADJECTIVAL_NOUN_LIKE => ["形状詞", "名詞-普通名詞-形状詞可能"],
            SUFFIX_NOMINAL_SURU_CAPABLE => ["接尾辞-名詞的-サ変可能"],
            SURU_CAPABLE => ["名詞-普通名詞-サ変可能", "名詞-普通名詞-サ変形状詞可能", "接尾辞-名詞的-サ変可能"],
            NOUN_SURU_CAPABLE => ["名詞-普通名詞-サ変可能", "名詞-普通名詞-サ変形状詞可能"],
            ADVERBIAL_CAPABLE => ["名詞-普通名詞-副詞可能", "接尾辞-名詞的-副詞可能"],
            ADJECTIVAL_CAPABLE => ["名詞-普通名詞-形状詞可能", "名詞-普通名詞-サ変形状詞可能"],
            ADVERBIAL_OR_ADJECTIVAL_CAPABLE => [
                "名詞-普通名詞-副詞可能",
                "接尾辞-名詞的-副詞可能",
                "名詞-普通名詞-形状詞可能",
                "名詞-普通名詞-サ変形状詞可能",
            ],
            COUNTER => ["名詞-普通名詞-助数詞可能", "接尾辞-名詞的-助数詞"],
            AUX_STEM => ["名詞-助動詞語幹", "形状詞-助動詞語幹"],
            FUNCTION_MEANING_BEARING => ["助詞", "助動詞", "接続詞", "形容詞", "連体詞"],
            PARTICLE_NI_HOST => [
                "名詞",
                "代名詞",
                "接尾辞",
                "助動詞",
                "形状詞",
                "副詞",
                "連体詞",
                "助詞-準体助詞",
                "助詞-終助詞",
                "助詞-格助詞",
                "助詞-副助詞",
            ],
        }
    };
}

macro_rules! define_pos_prefixes {
    ($($name:ident => [$($prefix:literal),+ $(,)?]),* $(,)?) => {
        const POS_CLASS_PREFIXES: &[&[&str]] = &[$(&[$($prefix),+]),*];
    };
}

with_pos_classes!(define_pos_prefixes);

pub fn names_one_pos_class(pos: &str) -> bool {
    POS_CLASS_PREFIXES.contains(&[pos].as_slice())
}
