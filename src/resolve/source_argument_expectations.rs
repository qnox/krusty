//! The argument types a selected source callable's generic parameters expect.

use super::*;

impl Checker<'_> {
    pub(super) fn source_generic_argument_expectations(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        selected: &crate::libraries::FunctionInfo,
        selected_bindings: &crate::symbol_resolver::GSigBinds,
        args: &[ExprId],
        argument_names: Option<&[Option<String>]>,
    ) -> HashMap<ExprId, Ty> {
        let explicit_refs = self
            .file
            .call_type_args
            .get(&call.0)
            .map(|syntax| syntax.arguments.clone());
        if self.report_dnn_null_inference(
            call,
            selected,
            args,
            argument_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            explicit_refs.as_ref().map_or(0, Vec::len),
        ) {
            return HashMap::default();
        }
        let Some(function) = self.source_function_decl(selected) else {
            return HashMap::default();
        };
        if function.type_params.is_empty() {
            return HashMap::default();
        }
        let context_count = selected.context_count.min(selected.callable.params.len());
        let value_signature = selected.call_sig.suffix(context_count);
        let Some(argument_parameters) = call_argument_parameter_indices(
            args.len(),
            function.params.len(),
            argument_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            &value_signature,
        ) else {
            return HashMap::default();
        };
        let mapped = argument_parameters
            .into_iter()
            .zip(args.iter().copied())
            .collect::<Vec<_>>();

        let signature = selected.semantic_signature();
        let semantic_formal = |source: &str| {
            function
                .type_params
                .iter()
                .position(|parameter| parameter == source)
                .and_then(|index| signature.formals.get(index))
        };
        let mut bindings = selected_bindings.clone();
        let mut explicitly_bound = crate::fx_hash::HashSet::default();
        if let Some(refs) = &explicit_refs {
            for (index, type_ref) in refs.iter().enumerate() {
                let Some(formal) = signature.formals.get(index) else {
                    break;
                };
                if type_ref.is_inference_placeholder() {
                    continue;
                }
                bindings.insert(
                    crate::types::TyParamName::new(formal),
                    self.type_ref_ty_silent(scope, type_ref),
                );
                explicitly_bound.insert(*formal);
            }
        }
        // `selected_bindings` is the ordinary resolver's completed constraint solution. Do not
        // independently re-infer simple source formals here: this function only projects that
        // selected solution back onto AST arguments for expected-type checking. Re-merging each
        // vararg element with an already solved `T = Number` widened it back to `Any` and made the
        // diagnostic/checking path disagree with the selected callable.
        for (index, name) in function.type_params.iter().enumerate() {
            let Some(formal) = signature.formals.get(index) else {
                continue;
            };
            let null_only = bindings
                .get(formal.as_str())
                .is_some_and(|binding| Self::null_only_type(*binding));
            if explicitly_bound.contains(formal) || !null_only {
                continue;
            }
            let required_dnn = mapped.iter().any(|&(parameter, _)| {
                function.params.get(parameter).is_some_and(|parameter| {
                    parameter.ty.name == *name && parameter.ty.definitely_non_null()
                })
            });
            if required_dnn {
                self.diags.report_error(
                    self.span(call),
                    crate::diagnostic_wording::cannot_infer_parameter_type(name),
                );
                bindings.insert(crate::types::TyParamName::new(formal), Ty::Error);
            }
        }

        let mut expectations = HashMap::default();
        for (parameter, argument) in mapped {
            let Some(declared) = function
                .params
                .get(parameter)
                .map(|parameter| &parameter.ty)
            else {
                continue;
            };
            if !declared.fun_params.is_empty()
                || !declared.targs.is_empty()
                || declared.arg.is_some()
            {
                continue;
            }
            let Some(formal) = semantic_formal(&declared.name) else {
                continue;
            };
            let Some(mut expected) = bindings.get(formal.as_str()).copied() else {
                continue;
            };
            if declared.definitely_non_null() {
                expected = definitely_non_null_binding(expected);
            } else if declared.nullable() {
                expected = Ty::nullable(expected);
            }
            expectations.insert(argument, expected);
        }
        expectations
    }
}
