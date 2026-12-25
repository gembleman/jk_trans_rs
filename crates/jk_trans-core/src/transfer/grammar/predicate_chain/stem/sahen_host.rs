use jk_trans_text::kana_char::katakana_to_hiragana;

use super::*;

pub struct SahenHostTokens<'t> {
    prefixed: &'t [Token],
    bare: &'t [Token],
}

impl<'t> SahenHostTokens<'t> {
    pub fn split(before_verb: &'t [Token]) -> Self {
        let bare = match before_verb {
            [prefix, rest @ ..] if prefix.is_go_prefix() => rest,
            all => all,
        };
        Self { prefixed: before_verb, bare }
    }

    pub fn unsplit(content: &'t [Token]) -> Self {
        Self { prefixed: content, bare: content }
    }

    pub fn bare(&self) -> &'t [Token] {
        self.bare
    }

    pub fn listed_phrase(&self, dictionary: &Dictionary) -> Option<&'t [Token]> {
        if !self.strips_prefix() {
            return None;
        }
        let phrase = joined_surface(self.prefixed);
        let listed = !crate::suru_noun::is_suru_verb_noun(&joined_surface(self.bare))
            && crate::suru_noun::is_suru_verb_noun(&phrase)
            && dictionary.phrase(&phrase).is_some();
        listed.then_some(self.prefixed)
    }

    pub fn row_keys(&self, voice: VoiceTail) -> impl Iterator<Item = String> {
        let prefixed = (voice == VoiceTail::Absent && self.strips_prefix())
            .then(|| [row_key(self.prefixed), self.kana_prefixed_key()])
            .into_iter()
            .flatten()
            .flatten();
        prefixed.chain(row_key(self.bare))
    }

    fn kana_prefixed_key(&self) -> Option<String> {
        let prefix = self.prefixed.first()?;
        let kana: String = prefix.pron.chars().map(katakana_to_hiragana).collect();
        (kana != prefix.surface.as_ref()).then(|| row_key(self.bare).map(|key| kana + &key))?
    }

    fn strips_prefix(&self) -> bool {
        !self.bare.is_empty() && self.prefixed.len() > self.bare.len()
    }
}

fn row_key(tokens: &[Token]) -> Option<String> {
    let (last, leading) = tokens.split_last()?;
    Some(format!("{}{}する", joined_surface(leading), last.lemma_base()))
}
