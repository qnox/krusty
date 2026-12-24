//! The `@OnlyInputTypes` policy of a rejected candidate: kotlinc reports an otherwise applicable
//! call whose solution for such a type parameter is no input of the call as
//! `TYPE_INFERENCE_ONLY_INPUT_TYPES_ERROR` on its callee, not as a mismatch of one argument.

use super::super::*;

impl Checker<'_> {
    /// Report the policy violation of `candidate` at its callee and return the call's provisional
    /// result, or `None` when the candidate is rejected for another reason. Only a call whose
    /// source arguments map to the declaration's value parameters in order is classified.
    pub(in crate::resolve) fn report_only_input_types_violation(
        &mut self,
        call: ExprId,
        candidate: &crate::libraries::FunctionInfo,
        (receiver, type_args): (Option<Ty>, &[Ty]),
        (arg_tys, parameters): (&[Ty], &[usize]),
    ) -> Option<Ty> {
        if candidate.call_sig.only_input_type_formals.is_empty()
            || arg_tys.len() != parameters.len()
            || parameters
                .iter()
                .enumerate()
                .any(|(source, &parameter)| parameter != source)
        {
            return None;
        }
        let arguments = arg_tys
            .iter()
            .map(|&actual| crate::symbol_resolver::CallArgKind::Typed(actual))
            .collect::<Vec<_>>();
        let enclosing = self.active_postponed_type_variables();
        let crate::symbol_resolver::CallAdmission::OnlyInputTypes(formal) =
            crate::symbol_resolver::generic_call_admission(
                &self.fed_source(),
                candidate,
                receiver,
                &arguments,
                type_args,
                &enclosing,
            )
        else {
            return None;
        };
        self.diags.report_error(
            self.call_callee_name_span(call),
            crate::diagnostic_wording::type_inference_only_input_types(
                crate::types::type_parameter_source_name(formal.as_str()),
            ),
        );
        Some(Ty::Error)
    }
}
