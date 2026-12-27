//! The language features that change what the grammar accepts.

use crate::diag::{unsupported_feature, NamedMessage};
use crate::features::LangFeatures;

/// The language features the parser consults while it reads tokens, projected once from the
/// compilation's feature set.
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
    pub(super) unsupported_multi_dollar: Option<NamedMessage>,
    pub(super) unsupported_context_parameters: Option<NamedMessage>,
    pub(super) context_receivers: bool,
    /// `ContextParameters` is on, so a class cannot carry a context clause.
    pub(super) context_parameters: bool,
    pub(super) when_guards: bool,
    /// `ParseLambdaWithSuspendModifier`: `suspend { … }` is a suspend lambda literal. Off, it is a
    /// call to the function `suspend` with a trailing lambda.
    pub(super) suspend_lambda_modifier: bool,
}

impl SyntaxFeatures {
    pub(super) fn new(features: &LangFeatures) -> Self {
        Self {
            name_based_destructuring: features.has("NameBasedDestructuring"),
            short_form_destructuring: features.has("EnableNameBasedDestructuringShortForm"),
            unnamed_local_variables: features.has("UnnamedLocalVariables"),
            explicit_backing_fields: features.has("ExplicitBackingFields"),
            unsupported_multi_dollar: unsupported_feature(features, "MultiDollarInterpolation"),
            unsupported_context_parameters: unsupported_feature(features, "ContextParameters"),
            context_receivers: features.has("ContextReceivers"),
            context_parameters: features.has("ContextParameters"),
            when_guards: features.has("WhenGuards"),
            suspend_lambda_modifier: features.has("ParseLambdaWithSuspendModifier"),
        }
    }
}
