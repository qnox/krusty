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
