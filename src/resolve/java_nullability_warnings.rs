//! What kotlinc only reports about nullability a Java declaration states at `warn` level: the types
//! stay flexible, so selection and inference are unaffected.
//!
//! An argument is noted where its selected call commits it and reported once the file is checked,
//! when the call's type arguments are final.

use std::collections::BTreeMap;

use super::selected_argument_commitment::CalleeDeclaration;
use super::Checker;
use crate::ast::ExprId;
use crate::fx_hash::HashMap;
use crate::types::{Ty, TyKind};

/// The noted arguments by argument expression; a later commitment of one replaces the earlier.
pub(super) type JavaNullableArguments = BTreeMap<u32, JavaNullableArgument>;

pub(super) struct JavaNullableArgument {
    call: ExprId,
    actual: Ty,
    expected: Ty,
    /// The callee's own type parameters, in the order the call's type arguments are recorded.
    formals: Vec<String>,
}

impl Checker<'_> {
    /// Note a value that may be `null` passed to a parameter whose Java declaration asks for a
    /// non-null one. `expected` is the selected parameter type and `actual` the argument's.
    pub(super) fn note_java_nullable_argument(
        &mut self,
        call: ExprId,
        argument: ExprId,
        callee: CalleeDeclaration<'_>,
        actual: Ty,
        expected: Ty,
    ) {
        if actual == Ty::Error || !crate::assignable::can_be_null(self, actual) {
            self.java_nullable_arguments.remove(&argument.0);
            return;
        }
        let signature = match callee {
            CalleeDeclaration::Function(function) => function.generic_sig.as_ref(),
            CalleeDeclaration::Member { member, .. } | CalleeDeclaration::Constructor(member) => {
                member.generic_sig.as_ref()
            }
            CalleeDeclaration::Signature(_) => None,
        };
        let formals = signature
            .map(|signature| {
                signature
                    .formals
                    .iter()
                    .map(|formal| formal.as_str().to_string())
                    .collect()
            })
            .unwrap_or_default();
        self.java_nullable_arguments.insert(
            argument.0,
            JavaNullableArgument {
                call,
                actual,
                expected,
                formals,
            },
        );
    }

    pub(super) fn report_java_nullable_arguments(&mut self) {
        for (argument, noted) in std::mem::take(&mut self.java_nullable_arguments) {
            let solutions: HashMap<String, Ty> = self
                .selected_generic_calls
                .get(&noted.call)
                .map(|selected| {
                    noted
                        .formals
                        .into_iter()
                        .zip(selected.arguments())
                        .filter_map(|(formal, solution)| Some((formal, (*solution)?)))
                        .collect()
                })
                .unwrap_or_default();
            // Only the solved formals are replaced; every other type parameter stays as written.
            let solved = solutions.keys().cloned().collect::<Vec<_>>();
            let expected =
                crate::types::ty_subst_formals(noted.expected, &solved, &solutions).non_null();
            let context = [noted.actual, expected];
            let actual_name = match noted.actual.kind() {
                TyKind::Null => "Nothing?".to_string(),
                _ => self.diagnostic_type_name(noted.actual, &context),
            };
            // The expected type is the parameter's with its own flexibility settled; a platform
            // spelling still shows the flexibility inside it (`(Mutable)List<String!>`).
            let flexible = self.diagnostic_type_name(Ty::platform_nullable(expected), &context);
            let expected_name = flexible.strip_suffix('!').unwrap_or(&flexible);
            self.diags.warning_named(
                self.file.expr_spans[argument as usize],
                crate::diag::names::TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS,
                format!(
                    "Java type mismatch: inferred type is '{actual_name}', but '{expected_name}' was expected."
                ),
            );
        }
    }
}
