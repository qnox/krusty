//! The shared text of a symbolic operand.

use std::borrow::Borrow;
use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

/// A class, member name or descriptor an instruction names. Its clones share one spelling, so
/// copying a method copies none. It reads and compares as the string it is.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Operand(Arc<str>);

impl Operand {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Deref for Operand {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Operand {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl Borrow<str> for Operand {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.0, f)
    }
}

impl fmt::Display for Operand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&*self.0, f)
    }
}

impl From<&str> for Operand {
    fn from(text: &str) -> Operand {
        Operand(text.into())
    }
}

impl From<&String> for Operand {
    fn from(text: &String) -> Operand {
        Operand(text.as_str().into())
    }
}

impl From<String> for Operand {
    fn from(text: String) -> Operand {
        Operand(text.into())
    }
}

impl From<Operand> for String {
    fn from(operand: Operand) -> String {
        operand.0.as_ref().to_owned()
    }
}

macro_rules! compares_as_text {
    ($($other:ty),*) => {$(
        impl PartialEq<$other> for Operand {
            fn eq(&self, other: &$other) -> bool {
                *self.0 == other[..]
            }
        }

        impl PartialEq<Operand> for $other {
            fn eq(&self, other: &Operand) -> bool {
                self[..] == *other.0
            }
        }
    )*};
}

compares_as_text!(str, &str, String);
