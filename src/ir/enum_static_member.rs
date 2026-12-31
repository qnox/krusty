//! The members of an enum class that answer its constants.

use super::IrExpr;
use crate::types::TypeName;

/// One of the members of an enum class that answer its constants and that another file calls
/// through the declaring file's entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StaticMember {
    /// `values()`: a fresh array of the constants.
    Values,
    /// `valueOf(name)`: the constant of that name, or the target's failure.
    ValueOf,
    /// `entries`: the enum's one list of its constants.
    Entries,
}

impl StaticMember {
    /// How Kotlin source spells the member, for a diagnostic.
    pub fn source_name(self) -> &'static str {
        match self {
            Self::Values => "`values()`",
            Self::ValueOf => "`valueOf`",
            Self::Entries => "`entries`",
        }
    }

    /// The member another file reads through the declaring file's entry, when `expression` names
    /// one of an enum: `values()`, `valueOf` and `entries` (`E.entries`, and `enumEntries<E>()`
    /// once [`crate::backend::enums::realize`] has named the enum).
    pub fn of(expression: &IrExpr) -> Option<(TypeName, Self)> {
        match expression {
            IrExpr::EnumValues { classifier } => Some((*classifier, Self::Values)),
            IrExpr::EnumValueOf { classifier, .. } => Some((*classifier, Self::ValueOf)),
            IrExpr::EnumEntries { classifier } => Some((*classifier, Self::Entries)),
            _ => None,
        }
    }
}
