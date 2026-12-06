//! Provider-boundary classification of the `kotlin.text` string functions kotlinc's constant
//! evaluator knows by name.
//!
//! With `IntrinsicConstEvaluation`, enabled by default from Kotlin 2.5, kotlinc evaluates a call to `uppercase`,
//! `lowercase`, `trim`, `trimStart`, `trimEnd`, `trimIndent` or `trimMargin` once its receiver and
//! argument are constants, though the stdlib declarations carry no marker. This module names the
//! operation from the complete declaration: the `kotlin.text` package, the `String` receiver, every
//! parameter, and the result. A same-named declaration of any other shape stays unclassified.

use crate::libraries::builtin_declaration::BuiltinFunctionDeclaration;
use crate::libraries::FnKind;
use crate::types::{ConstStringOperation, Ty};

/// The operation of a `kotlin.text` extension on `String` that kotlinc's evaluator folds.
pub(crate) fn function_operation(
    declaration: &BuiltinFunctionDeclaration<'_>,
) -> Option<ConstStringOperation> {
    if !declaration.package.matches("kotlin/text")
        || declaration.kind != FnKind::Extension
        || declaration.context_count != 0
        || declaration.type_parameter_count != 0
        || declaration.vararg.is_some()
        || declaration.is_suspend
        || declaration.is_operator
        || declaration.is_infix
        || declaration.receiver != Some(Ty::String)
        || declaration.ret != Ty::String
    {
        return None;
    }
    match (declaration.name, declaration.params) {
        ("uppercase", []) => Some(ConstStringOperation::Uppercase),
        ("lowercase", []) => Some(ConstStringOperation::Lowercase),
        ("trim", []) => Some(ConstStringOperation::Trim),
        ("trimStart", []) => Some(ConstStringOperation::TrimStart),
        ("trimEnd", []) => Some(ConstStringOperation::TrimEnd),
        ("trimIndent", []) => Some(ConstStringOperation::TrimIndent),
        ("trimMargin", [Ty::String]) => Some(ConstStringOperation::TrimMargin),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classify(name: &str, params: &[Ty], receiver: Ty, ret: Ty) -> Option<ConstStringOperation> {
        function_operation(&BuiltinFunctionDeclaration {
            package: crate::types::type_name("kotlin/text"),
            name,
            kind: FnKind::Extension,
            receiver: Some(receiver),
            params,
            ret,
            context_count: 0,
            type_parameter_count: 0,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix: false,
        })
    }

    #[test]
    fn a_string_extension_needs_its_complete_shape() {
        assert_eq!(
            classify("uppercase", &[], Ty::String, Ty::String),
            Some(ConstStringOperation::Uppercase)
        );
        assert_eq!(
            classify("trimMargin", &[Ty::String], Ty::String, Ty::String),
            Some(ConstStringOperation::TrimMargin)
        );
        // `Char.uppercase()`, a `CharSequence` receiver and a wrong arity are other declarations.
        assert_eq!(classify("uppercase", &[], Ty::Char, Ty::Char), None);
        assert_eq!(
            classify(
                "trim",
                &[],
                Ty::obj_name(crate::types::wk::char_sequence()),
                Ty::obj_name(crate::types::wk::char_sequence())
            ),
            None
        );
        assert_eq!(classify("trimMargin", &[], Ty::String, Ty::String), None);
        assert_eq!(classify("repeat", &[Ty::Int], Ty::String, Ty::String), None);
    }
}
