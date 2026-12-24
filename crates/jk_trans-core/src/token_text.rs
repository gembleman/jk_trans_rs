use std::borrow::Borrow;
use std::ops::Deref;
use std::sync::Arc;

use crate::symbols::{SymbolId, symbol_of};

macro_rules! impl_text_newtype {
    ($type:ident) => {
        impl PartialEq for $type {
            fn eq(&self, other: &$type) -> bool {
                self.text == other.text
            }
        }

        impl Eq for $type {}

        impl PartialEq<::std::sync::Arc<str>> for $type {
            fn eq(&self, other: &::std::sync::Arc<str>) -> bool {
                self.text == *other
            }
        }

        impl PartialEq<$type> for ::std::sync::Arc<str> {
            fn eq(&self, other: &$type) -> bool {
                *self == other.text
            }
        }

        impl PartialOrd for $type {
            fn partial_cmp(&self, other: &$type) -> Option<::std::cmp::Ordering> {
                Some(self.cmp(other))
            }
        }

        impl Ord for $type {
            fn cmp(&self, other: &$type) -> ::std::cmp::Ordering {
                self.text.cmp(&other.text)
            }
        }

        impl ::std::hash::Hash for $type {
            fn hash<H: ::std::hash::Hasher>(&self, state: &mut H) {
                ::std::hash::Hash::hash(&self.text, state);
            }
        }

        impl ::std::fmt::Debug for $type {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                ::std::fmt::Debug::fmt(&self.text, formatter)
            }
        }

        impl ::std::fmt::Display for $type {
            fn fmt(&self, formatter: &mut ::std::fmt::Formatter<'_>) -> ::std::fmt::Result {
                ::std::fmt::Display::fmt(&self.text, formatter)
            }
        }

        impl From<&::std::sync::Arc<str>> for $type {
            fn from(text: &::std::sync::Arc<str>) -> Self {
                Self::from(::std::sync::Arc::clone(text))
            }
        }

        impl From<&str> for $type {
            fn from(text: &str) -> Self {
                Self::from(::std::sync::Arc::<str>::from(text))
            }
        }

        impl From<&String> for $type {
            fn from(text: &String) -> Self {
                Self::from(::std::sync::Arc::<str>::from(text.as_str()))
            }
        }

        impl From<String> for $type {
            fn from(text: String) -> Self {
                Self::from(::std::sync::Arc::<str>::from(text))
            }
        }

        impl From<Box<str>> for $type {
            fn from(text: Box<str>) -> Self {
                Self::from(::std::sync::Arc::<str>::from(text))
            }
        }

        impl From<::std::borrow::Cow<'_, str>> for $type {
            fn from(text: ::std::borrow::Cow<'_, str>) -> Self {
                Self::from(::std::sync::Arc::<str>::from(text))
            }
        }
    };
}

pub(crate) use impl_text_newtype;

#[derive(Clone)]
pub struct TokenText {
    text: Arc<str>,
    sym: SymbolId,
}

impl TokenText {
    fn indexed(text: Arc<str>) -> Self {
        Self::indexed_by(text, &symbol_of)
    }

    pub(crate) fn indexed_by(text: Arc<str>, lookup: &dyn Fn(&str) -> SymbolId) -> Self {
        let sym = lookup(&text);
        Self { text, sym }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn sym(&self) -> SymbolId {
        self.sym
    }

    pub fn arc(&self) -> Arc<str> {
        Arc::clone(&self.text)
    }

    pub fn same_allocation(&self, other: &TokenText) -> bool {
        Arc::ptr_eq(&self.text, &other.text)
    }
}

impl Default for TokenText {
    fn default() -> Self {
        Self::indexed(Arc::default())
    }
}

impl Deref for TokenText {
    type Target = str;

    #[inline(always)]
    fn deref(&self) -> &str {
        &self.text
    }
}

impl AsRef<str> for TokenText {
    #[inline(always)]
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl Borrow<str> for TokenText {
    #[inline(always)]
    fn borrow(&self) -> &str {
        &self.text
    }
}

impl From<Arc<str>> for TokenText {
    fn from(text: Arc<str>) -> Self {
        Self::indexed(text)
    }
}

impl_text_newtype!(TokenText);

impl From<TokenText> for Arc<str> {
    fn from(text: TokenText) -> Self {
        text.text
    }
}

impl From<&TokenText> for Arc<str> {
    fn from(text: &TokenText) -> Self {
        Arc::clone(&text.text)
    }
}
