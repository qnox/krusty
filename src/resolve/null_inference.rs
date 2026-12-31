//! A `null` argument that is the only evidence for a definitely-non-null type variable: nothing
//! can fix the variable, so the call reports that it cannot be inferred.

use super::*;
use crate::types::TyParamName;

impl Checker<'_> {
    pub(super) fn dnn_null_inference_formal(
        &self,
        selected: &crate::libraries::FunctionInfo,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        trailing_lambda: bool,
        explicit_type_argument_count: usize,
    ) -> Option<String> {
        let signature = selected.generic_sig.as_ref()?;
        let mapped = unshaped_lambdas::argument_signature_parameters(
            selected,
            args,
            argument_names,
            trailing_lambda,
        )?;
        // Another argument that is more than `null` fixes the variable, and then the `null` is
        // checked against what it was fixed to.
        let evidenced = |formal: &TyParamName| {
            mapped.iter().any(|&(parameter, argument)| {
                !Self::null_only_type(self.expr_types[argument.0 as usize])
                    && signature.params.get(parameter).is_some_and(|&declared| {
                        ty_mentions_param(declared, std::slice::from_ref(formal))
                    })
            })
        };
        mapped.iter().find_map(|&(parameter, argument)| {
            if !Self::null_only_type(self.expr_types[argument.0 as usize]) {
                return None;
            }
            Self::dnn_inference_formal_for_parameter(signature, parameter, |formal_index| {
                formal_index < explicit_type_argument_count
                    || evidenced(&signature.formals[formal_index])
            })
        })
    }

    /// A selected call whose only evidence for some `T` is a possibly-null value passed as
    /// `T & Any` cannot infer `T`, and kotlinc rejects the argument against the uninferred
    /// parameter. Reports both and returns whether the call was rejected.
    ///
    /// The expected result is evidence too. Selection binds `T` from it, and then only the
    /// argument is wrong.
    pub(super) fn report_nullable_only_evidence(
        &mut self,
        call: ExprId,
        selected: &crate::libraries::FunctionInfo,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        selected_bindings: &crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let Some(signature) = selected.generic_sig.as_ref() else {
            return false;
        };
        let explicit_type_args = self
            .file
            .call_type_args
            .get(&call.0)
            .map_or(0, |syntax| syntax.arguments.len());
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let Some(mapped) = unshaped_lambdas::argument_signature_parameters(
            selected,
            args,
            argument_names,
            trailing_lambda,
        ) else {
            return false;
        };
        // A bare `null` is the null check's to report.
        let passes_nullable_value = mapped.iter().any(|&(parameter, argument)| {
            let actual = self.expr_types[argument.0 as usize];
            !Self::null_only_type(actual)
                && signature.params.get(parameter).is_some_and(|declared| {
                    matches!(declared.kind(), TyKind::DefinitelyNotNull(formal)
                    if formal.ty_param_name().is_some_and(|formal| {
                        !selected_bindings.contains_key(formal)
                    }))
                })
                && !self.receiver_is_assignable(actual, Ty::obj("kotlin/Any"))
        });
        if explicit_type_args != 0 || !passes_nullable_value {
            return false;
        }
        let actuals = mapped
            .iter()
            .enumerate()
            .map(|(source, &(parameter, argument))| {
                let actual = self.expr_types[argument.0 as usize];
                (source, parameter, actual, self.file.is_spread_arg(argument))
            })
            .collect::<Vec<_>>();
        let sources = mapped
            .iter()
            .map(|&(_, argument)| argument)
            .collect::<Vec<_>>();
        let Some(contradictions) = self.argument_contradictions(
            signature,
            &actuals,
            &[],
            selected.call_sig.vararg_index,
            &sources,
            Self::generic_callable_header(&selected.callable.name, selected),
        ) else {
            return false;
        };
        self.report_argument_contradictions(call, contradictions);
        true
    }

    /// The formals the type expected of a call infers. A result that mentions a formal constrains
    /// it, and a result that is the formal itself infers it as the expected type, even `Any`.
    pub(super) fn expected_result_evidence(
        &self,
        signature: &crate::libraries::GenericSig,
        expected: Ty,
    ) -> crate::symbol_resolver::GSigBinds {
        // A star or `out` projection is no type argument, so it infers no formal.
        let expected = crate::symbol_resolver::without_projected_arguments(expected);
        // A conflicting expectation infers nothing; the call reports that on its own.
        let mut evidence = self
            .contextual_lambda_result_bindings(signature, expected)
            .unwrap_or_default();
        let result = match signature.ret.kind() {
            TyKind::DefinitelyNotNull(inner) => inner,
            _ => signature.ret.non_null(),
        };
        if let Some(formal) = signature
            .formals
            .iter()
            .find(|formal| result.ty_param_name() == Some(formal.as_str()))
        {
            evidence
                .entry(*formal)
                .or_insert_with(|| expected.non_null());
        }
        evidence
    }

    pub(super) fn dnn_inference_formal_for_parameter(
        signature: &crate::libraries::GenericSig,
        parameter: usize,
        fixed: impl FnOnce(usize) -> bool,
    ) -> Option<String> {
        let declared = *signature.params.get(parameter)?;
        let (occurrence, intersected) = match declared.kind() {
            TyKind::DefinitelyNotNull(inner) => (inner, true),
            _ => (declared, false),
        };
        let (TyKind::TyParam(formal, bound) | TyKind::Var(formal, bound)) = occurrence.kind()
        else {
            return None;
        };
        let formal_index = signature
            .formals
            .iter()
            .position(|candidate| candidate == formal)?;
        let declared_bounds = signature.formal_bounds.get(formal_index)?;
        (!fixed(formal_index)
            && (intersected || !bound.admits_null())
            && declared_bounds.iter().all(|bound| bound.admits_null()))
        .then(|| crate::types::type_parameter_source_name(formal.as_str()).to_string())
    }

    pub(super) fn null_only_type(ty: Ty) -> bool {
        ty == Ty::Null || matches!(ty.kind(), TyKind::Nullable(inner) if inner == Ty::Nothing)
    }

    pub(super) fn report_dnn_null_inference(
        &mut self,
        call: ExprId,
        selected: &crate::libraries::FunctionInfo,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
        trailing_lambda: bool,
        explicit_type_argument_count: usize,
    ) -> bool {
        let Some(formal) = self.dnn_null_inference_formal(
            selected,
            args,
            argument_names,
            trailing_lambda,
            explicit_type_argument_count,
        ) else {
            return false;
        };
        self.diags.report_error(
            self.call_callee_name_span(call),
            crate::diagnostic_wording::cannot_infer_parameter_type(&formal),
        );
        true
    }
}
