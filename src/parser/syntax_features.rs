//! The language features that change what the grammar accepts.

use crate::features::LangFeatures;

/// The language features the parser consults while it reads tokens, projected once from the
/// compilation's feature set.
#[derive(Clone, Copy)]
pub(super) struct SyntaxFeatures {
    /// `NameBasedDestructuring`: allow square-bracket destructuring (`[a, b]`).
    pub(super) name_based_destructuring: bool,
    /// `EnableNameBasedDestructuringShortForm`: a plain paren entry `(a, b)` binds each variable
    /// to the RECEIVER PROPERTY of the same name (not `componentN`). An explicit `(a = prop)`
    /// still renames. Bracket `[a, b]` stays positional.
    pub(super) short_form_destructuring: bool,
    /// `UnnamedLocalVariables`: a local `val _ = …` is a language feature of 2.5.
    pub(super) unnamed_local_variables: bool,
    pub(super) explicit_backing_fields: bool,
    pub(super) multi_dollar_interpolation: bool,
    pub(super) context_parameters: bool,
    pub(super) context_receivers: bool,
    pub(super) when_guards: bool,
}

impl SyntaxFeatures {
    pub(super) fn new(features: &LangFeatures) -> Self {
        Self {
            name_based_destructuring: features.has("NameBasedDestructuring"),
            short_form_destructuring: features.has("EnableNameBasedDestructuringShortForm"),
            unnamed_local_variables: features.has("UnnamedLocalVariables"),
            explicit_backing_fields: features.has("ExplicitBackingFields"),
            multi_dollar_interpolation: features.has("MultiDollarInterpolation"),
            context_parameters: features.has("ContextParameters"),
            context_receivers: features.has("ContextReceivers"),
            when_guards: features.has("WhenGuards"),
        }
    }
}
