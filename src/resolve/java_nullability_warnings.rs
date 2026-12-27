//! What kotlinc only reports about nullability a Java declaration states at `warn` level: the types
//! stay flexible, so selection and inference are unaffected.
//!
//! An argument is noted where its selected call commits it and reported once the file is checked,
//! when the call's type arguments are final.

use std::collections::BTreeMap;

use super::selected_argument_commitment::{
    indexed_operator_argument_parameters, CalleeDeclaration,
};
use super::Checker;
use crate::ast::ExprId;
use crate::diag::Span;
use crate::fx_hash::HashMap;
use crate::libraries::FunctionInfo;
use crate::types::{Ty, TyKind};

/// The noted arguments by argument expression; a later commitment of one replaces the earlier.
pub(super) type JavaNullableArguments = BTreeMap<u32, JavaNullableArgument>;

pub(super) struct JavaNullableArgument {
    call: ExprId,
    span: Span,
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
                span: self.java_operand_span(call, argument),
                actual,
                expected,
                formals,
            },
        );
    }

    /// [`Self::note_java_nullable_argument`] for the operands of a selected operator convention,
    /// whose argument `i` fills `parameters[i]`. A vararg element is not reported.
    pub(super) fn note_java_nullable_operands(
        &mut self,
        expression: ExprId,
        selected: &FunctionInfo,
        operands: &[ExprId],
        parameters: impl IntoIterator<Item = (usize, Ty)>,
    ) {
        let context_count = selected.context_count;
        for (&operand, (parameter, expected)) in operands.iter().zip(parameters) {
            let declared = parameter + context_count;
            if selected.call_sig.vararg_index != Some(declared)
                && selected.call_sig.java_warning_nonnull_params.get(declared) == Some(&true)
            {
                let actual = self.expr_types[operand.0 as usize];
                self.note_java_nullable_argument(
                    expression,
                    operand,
                    CalleeDeclaration::Function(selected),
                    actual,
                    expected,
                );
            }
        }
    }

    /// Where an operand is reported: at itself, or at the call when it is written before it, as
    /// the subject of a `when` is for an `in` condition.
    fn java_operand_span(&self, call: ExprId, argument: ExprId) -> Span {
        let argument = self.file.expr_spans[argument.0 as usize];
        let call = self.file.expr_spans[call.0 as usize];
        if argument.hi <= call.lo {
            call
        } else {
            argument
        }
    }

    /// [`Self::note_java_nullable_operands`] for `a[i]`, or `a[i] = value` when `set`, whose
    /// value fills the last parameter.
    pub(super) fn note_java_nullable_indexed(
        &mut self,
        expression: ExprId,
        selected: &FunctionInfo,
        params: &[Ty],
        vararg: Option<usize>,
        operands: &[ExprId],
        set: bool,
    ) {
        if let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg, operands.len(), set)
        {
            let parameters = parameters.into_iter().map(|index| (index, params[index]));
            self.note_java_nullable_operands(expression, selected, operands, parameters);
        }
    }

    pub(super) fn report_java_nullable_arguments(&mut self) {
        for noted in std::mem::take(&mut self.java_nullable_arguments).into_values() {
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
                noted.span,
                crate::diag::names::TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS,
                format!(
                    "Java type mismatch: inferred type is '{actual_name}', but '{expected_name}' was expected."
                ),
            );
        }
    }
}
