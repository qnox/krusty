//! Diagnostic ownership for receiver calls whose candidates all rejected the source arguments.

use super::*;

mod argument_completion;
mod argument_mapping_rejections;
mod only_input_types;
mod rejection_plan;
mod top_level_rejections;

pub(super) use top_level_rejections::report_competing_missing_context;

use rejection_plan::{
    MappedRejectionCandidate, MappedRejectionPlan, RejectedArgumentInput, RejectedArgumentSite,
};

/// A receiver-less call whose every candidate rejected the source arguments.
pub(super) struct InapplicableTopLevelCall<'a> {
    pub(super) scope: &'a CheckerScope<'a>,
    pub(super) call: ExprId,
    pub(super) name: &'a str,
    pub(super) args: &'a [ExprId],
    pub(super) argument_names: Option<&'a [Option<String>]>,
    pub(super) trailing_lambda: bool,
    pub(super) mapping_error_reported: bool,
    pub(super) explicit_type_args: Vec<Ty>,
    /// The type the surrounding code expects of the call. It is evidence for the formals the
    /// result mentions.
    pub(super) expected_result: Option<Ty>,
}

/// The generic declaration and the formal whose contextual result constraints disagree.
pub(super) struct ContextualFormal<'a> {
    pub(super) signature: &'a crate::libraries::GenericSig,
    pub(super) formal: &'a String,
}

#[derive(Clone, Copy)]
enum ReceiverAdmissionPhase {
    BeforeArguments,
    AfterArguments,
}

/// The rejected candidate that owns a receiver call's failure.
pub(super) enum RejectedCallOwner {
    Member,
    Extension(Box<crate::libraries::FunctionInfo>),
    Joined(Vec<crate::libraries::FunctionInfo>),
}

/// The value-parameter types a rejected candidate's arguments map to, in argument order.
fn rejected_candidate_argument_shape(
    candidate: &crate::libraries::FunctionInfo,
    argument_count: usize,
    argument_names: Option<&[Option<String>]>,
    trailing_lambda: bool,
) -> Vec<Ty> {
    let context_count = candidate
        .context_count
        .min(candidate.semantic_params().len());
    let signature = candidate.call_sig.suffix(context_count);
    let parameters = candidate.value_params();
    (0..argument_count)
        .filter_map(|argument| {
            let parameter = match argument_names
                .and_then(|names| names.get(argument))
                .and_then(Option::as_deref)
            {
                Some(name) => signature.param_names.iter().position(|param| param == name),
                None if trailing_lambda && argument + 1 == argument_count => {
                    parameters.len().checked_sub(1)
                }
                None if argument < parameters.len() => Some(argument),
                None => signature.vararg_index,
            };
            parameter.and_then(|parameter| parameters.get(parameter).copied())
        })
        .collect()
}

fn type_mentions_formal(ty: Ty, formal: &str) -> bool {
    match ty.kind() {
        TyKind::TyParam(name, _) | TyKind::Var(name, _) => name.as_str() == formal,
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|argument| type_mentions_formal(*argument, formal)),
        TyKind::Nullable(inner)
        | TyKind::PlatformNullable(inner)
        | TyKind::MutabilityFlexible(inner)
        | TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner)
        | TyKind::RawProjection(inner)
        | TyKind::DefinitelyNotNull(inner) => type_mentions_formal(inner, formal),
        TyKind::Fun(signature) => signature
            .params
            .iter()
            .chain(std::iter::once(&signature.ret))
            .any(|part| type_mentions_formal(*part, formal)),
        TyKind::Intersection(parts) => parts.iter().any(|part| type_mentions_formal(*part, formal)),
        _ => false,
    }
}

impl Checker<'_> {
    /// The report for `actual` where the position `ctx` expects `expected`. A position carries
    /// kotlinc's factory only where a kotlinc-compared case pins it
    /// (`tests/render_internal_diagnostic_names_e2e.rs`); the others keep krusty's unnamed wording
    /// until one does.
    pub(super) fn assignability_error_message(
        &self,
        expected: Ty,
        actual: Ty,
        ctx: &str,
    ) -> Option<crate::diag::Finding> {
        // A value argument, plain, bound to a generic parameter or of an annotation; a default
        // argument is its parameter's initializer, and a type argument violates a bound instead.
        if matches!(ctx, "argument" | "generic argument" | "annotation argument") {
            return self
                .argument_mismatch_message(expected, actual)
                .map(Into::into);
        }
        // An argument outside the bound of the formal it instantiates keeps kotlinc's wording but
        // no name: no kotlinc-compared case pins this position yet.
        if ctx == "bound argument" {
            return self
                .argument_mismatch_message(expected, actual)
                .map(|report| report.message.into());
        }
        let null = matches!(actual.kind(), TyKind::Null);
        let (expected, actual) = self.mismatch_type_names(expected, actual)?;
        use crate::diag::names;
        // A null literal where a value is returned, initialized or assigned is kotlinc's
        // `NULL_FOR_NONNULL_TYPE`; a condition and a delegation report their own factory.
        let (name, message) = match ctx {
            "function body" | "getter body" | "local function body" | "return" | "lambda return"
            | "initializer" | "property initializer" | "default argument" | "assignment"
                if null =>
            {
                return Some(null_for_nonnull_type(&expected).into());
            }
            "function body" | "getter body" | "local function body" | "return" | "lambda return" => (
                names::RETURN_TYPE_MISMATCH,
                format!("Return type mismatch: expected '{expected}', actual '{actual}'."),
            ),
            "initializer" | "property initializer" | "default argument" => (
                names::INITIALIZER_TYPE_MISMATCH,
                format!("Initializer type mismatch: expected '{expected}', actual '{actual}'."),
            ),
            "assignment" => (
                names::ASSIGNMENT_TYPE_MISMATCH,
                format!(
                    "Assignment type mismatch: actual type is '{actual}', but '{expected}' was expected."
                ),
            ),
            "if condition" | "while condition" | "do-while condition" | "when condition"
            | "logical condition" | "when guard" => (
                names::CONDITION_TYPE_MISMATCH,
                format!(
                    "Condition type mismatch: inferred type is '{actual}' but '{expected}' was expected."
                ),
            ),
            "interface delegation" | "loop variable" => (
                names::TYPE_MISMATCH,
                format!("Type mismatch: inferred type is '{actual}', but '{expected}' was expected."),
            ),
            _ if null => {
                return Some(
                    format!("null cannot be a value of a non-null type '{expected}'.").into(),
                );
            }
            _ => {
                return Some(
                    format!("type mismatch: inferred type is {actual} but {expected} was expected")
                        .into(),
                );
            }
        };
        Some(crate::diag::NamedMessage { name, message }.into())
    }

    /// kotlinc's `ARGUMENT_TYPE_MISMATCH` for an argument of type `actual` to a parameter of type
    /// `expected`, or `NULL_FOR_NONNULL_TYPE` when the argument is the null literal.
    pub(super) fn argument_mismatch_message(
        &self,
        expected: Ty,
        actual: Ty,
    ) -> Option<crate::diag::NamedMessage> {
        let null = matches!(actual.kind(), TyKind::Null);
        let (expected, actual) = self.mismatch_type_names(expected, actual)?;
        Some(if null {
            null_for_nonnull_type(&expected)
        } else {
            crate::diagnostic_wording::argument_type_mismatch(&actual, &expected)
        })
    }

    /// The rendered `expected` and `actual` types of a mismatch, or `None` when either still
    /// carries the not-determined marker: the declaration it came from has not been resolved yet,
    /// and the message would name `<not determined>`, a placeholder the source never wrote, for a
    /// program that may well be correct. Whatever could not be determined is reported at its own
    /// declaration.
    /// The null literal's type renders as kotlinc writes it, `Nothing?`.
    fn mismatch_type_names(&self, expected: Ty, actual: Ty) -> Option<(String, String)> {
        if expected.mentions_pending() || actual.mentions_pending() {
            return None;
        }
        // No value is typed by a bare projection: an expected type that is one stands for the
        // capture of the projected argument it was solved from.
        let expected = match expected.kind() {
            TyKind::InProjection(_) | TyKind::OutProjection(_) => Ty::captured(
                crate::types::CaptureId(u32::MAX),
                expected,
                Ty::nullable(Ty::obj("kotlin/Any")),
            ),
            _ => expected,
        };
        // The written value comes first in the message, so its captures are numbered first.
        let context = [actual, expected];
        let actual_name = match actual.kind() {
            TyKind::Null => "Nothing?".to_string(),
            _ => self.diagnostic_type_name(actual, &context),
        };
        Some((self.diagnostic_type_name(expected, &context), actual_name))
    }

    /// Remember the dependency candidate these diagnostics select, so a missing class in its
    /// declared signature is still reported. A none-applicable family selects nobody: the missing
    /// class check inspects only a resolved callee. Bounds stay out: `bounded(Any())` is an
    /// inference failure, not a missing class, even when the bound names a class that is absent.
    fn note_selected_dependency_signature(
        &mut self,
        call: ExprId,
        candidate: &crate::libraries::FunctionInfo,
    ) {
        if candidate.callable.external_identity.is_none() {
            return;
        }
        let (ret, params) = if let Some(signature) = candidate.generic_sig.as_ref() {
            (signature.ret, signature.params.as_slice())
        } else {
            (candidate.callable.ret, candidate.callable.params.as_slice())
        };
        let mut types = vec![ret];
        types.extend(params.iter().copied());
        self.rejected_dependency_signatures.insert(call, types);
    }

    /// A single static candidate that has more source arguments than value parameters. The extra
    /// argument does not map, so the mapped-candidate path reports nothing; the candidate still
    /// owns the unbound type parameter and the arity error.
    pub(super) fn report_single_candidate_excess_arguments(
        &mut self,
        call: ExprId,
        type_args: &[Ty],
        candidates: &[crate::libraries::FunctionInfo],
        args: &[ExprId],
    ) -> bool {
        let [candidate] = candidates else {
            return false;
        };
        if candidate.call_sig.vararg_index.is_some() {
            return false;
        }
        let value_count = candidate
            .callable
            .params
            .len()
            .saturating_sub(candidate.context_count);
        if args.len() <= value_count {
            return false;
        }
        if let Some(signature) = candidate.generic_sig.as_ref() {
            for formal in signature.formals.iter().skip(type_args.len()) {
                let constrained = signature
                    .params
                    .iter()
                    .take(value_count)
                    .any(|parameter| type_mentions_formal(*parameter, formal.as_str()));
                if constrained {
                    continue;
                }
                self.diags.report_error(
                    self.call_callee_name_span(call),
                    crate::diagnostic_wording::cannot_infer_parameter_type(
                        crate::types::type_parameter_source_name(formal),
                    ),
                );
            }
        }
        let display =
            super::declaration_rendering::declared_static_function(&self.fed_source(), candidate);
        self.report_function_arity(
            call,
            super::DiagnosticFunction {
                name: &candidate.callable.name,
                params: &candidate.callable.params,
                param_names: &candidate.call_sig.param_names,
                param_defaults: &candidate.call_sig.param_defaults,
                required: candidate.callable.params.len(),
                vararg_index: None,
                context_count: candidate.context_count,
                ret: candidate.callable.ret,
                source_display: Some(display),
            },
            args,
        );
        true
    }

    /// When overload selection rejects a family by type but exactly one declaration has a valid
    /// source-argument mapping, report that declaration's mapped argument errors. This diagnostic
    /// step is origin-neutral: top-level and extension candidates carry the same semantic shape and
    /// must not fall back to a generic inapplicable message merely because one came from a package
    /// receiver.
    pub(super) fn report_single_mapped_candidate_type_errors(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        constraints: CallConstraints<'_>,
        candidates: &[crate::libraries::FunctionInfo],
    ) -> Option<Ty> {
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        let type_args = constraints.type_args;
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let checkpoint = self.diags.diags.len();
        let MappedRejectionPlan {
            constraints,
            candidates: mapped,
            any_type_arity_matches,
        } = self.mapped_rejection_candidates(scope, call, args, constraints, candidates);
        if !any_type_arity_matches {
            if let [MappedRejectionCandidate { candidate, .. }] = mapped.as_slice() {
                if let Some(formal) = candidate
                    .generic_sig
                    .as_ref()
                    .and_then(|signature| signature.formals.get(type_args.len()))
                {
                    self.diags.report_error(
                        self.call_callee_name_span(call),
                        crate::diagnostic_wording::cannot_infer_parameter_type(
                            crate::types::type_parameter_source_name(formal),
                        ),
                    );
                }
            }
        }
        let reported_type_arity = if any_type_arity_matches {
            false
        } else {
            let candidates = mapped
                .iter()
                .map(|mapped| mapped.candidate.clone())
                .collect::<Vec<_>>();
            self.report_callable_type_argument_arity(call, name, type_args.len(), &candidates)
        };
        let [mapped_candidate] = mapped.as_slice() else {
            return reported_type_arity.then_some(Ty::Error);
        };
        self.note_selected_dependency_signature(call, mapped_candidate.candidate);
        let MappedRejectionCandidate {
            candidate,
            shape,
            parameters,
            missing_context,
            ..
        } = mapped_candidate;
        if let Some(missing) = missing_context {
            self.report_missing_context_parameter(
                call,
                missing.clone(),
                &candidate.call_sig.param_names,
            );
        }
        if self.report_dnn_null_inference(
            call,
            candidate,
            args,
            argument_names,
            trailing_lambda,
            type_args.len(),
        ) {
            self.diags.sort_source_order_from(checkpoint);
            return Some(Ty::Error);
        }
        if let Some(result) = self.report_only_input_types_violation(
            call,
            candidate,
            (Some(constraints.receiver), constraints.type_args),
            (arg_tys, parameters),
        ) {
            self.diags.sort_source_order_from(checkpoint);
            return Some(result);
        }
        if candidate.constructor_alias.is_some() {
            if let Some(result) = self.report_extension_receiver_type_mismatch(
                call,
                name,
                candidate,
                constraints,
                ReceiverAdmissionPhase::BeforeArguments,
            ) {
                if let Some(signature) = candidate.generic_sig.as_ref() {
                    let bindings = CallConstraints {
                        expected: None,
                        ..constraints
                    }
                    .bindings(&self.fed_source(), signature);
                    let mapping = parameters
                        .iter()
                        .map(|&parameter| shape.parameter_indices[parameter])
                        .collect::<Vec<_>>();
                    self.complete_rejected_lambda_inputs(
                        scope, call, args, candidate, &mapping, &bindings,
                    );
                }
                self.diags.sort_source_order_from(checkpoint);
                return Some(result);
            }
        }
        if let Some(signature) = candidate.generic_sig.as_ref() {
            let bindings = crate::symbol_resolver::infer_generic_call_bindings(
                signature,
                parameters.iter().enumerate().map(|(source, &parameter)| {
                    let argument = args[source];
                    let declaration_parameter = shape.parameter_indices[parameter];
                    let actual = self
                        .callable_reference_types
                        .get(&argument)
                        .copied()
                        .unwrap_or(arg_tys[source]);
                    (declaration_parameter, actual, false)
                }),
                candidate.call_sig.vararg_index,
            );
            for (formal_index, formal) in signature.formals.iter().enumerate() {
                let inferred_from_callable_reference =
                    parameters.iter().enumerate().any(|(source, &parameter)| {
                        let declaration_parameter = shape.parameter_indices[parameter];
                        matches!(self.file.expr(args[source]), Expr::CallableRef { .. })
                            && signature.params.get(declaration_parameter).is_some_and(
                                |parameter| {
                                    ty_mentions_param(*parameter, std::slice::from_ref(formal))
                                },
                            )
                    });
                if !inferred_from_callable_reference {
                    continue;
                }
                let satisfies_bounds = bindings.get(formal.as_str()).is_some_and(|&actual| {
                    signature
                        .formal_bounds
                        .get(formal_index)
                        .into_iter()
                        .flatten()
                        .all(|&bound| self.receiver_is_assignable(actual, bound))
                });
                if !satisfies_bounds {
                    self.diags.report_error(
                        self.span(call),
                        crate::diagnostic_wording::cannot_infer_parameter_type(
                            crate::types::type_parameter_source_name(formal),
                        ),
                    );
                    return Some(Ty::Error);
                }
            }
        }
        let formal_owners = candidate
            .constructor_alias
            .as_deref()
            .map(|alias| self.publish_constructor_alias_rigid_formals(alias))
            .unwrap_or_default();
        let signature = candidate.semantic_signature();
        let mut receiver_bindings = constraints.receiver_bindings(&self.fed_source(), &signature);
        if let Some(declaration) = candidate.source_inputs.as_deref() {
            receiver_bindings.extend(
                declaration
                    .receiver_bindings
                    .iter()
                    .map(|(formal, &actual)| (*formal, actual)),
            );
        }
        let whole_arrays = named_whole_array_varargs(parameters, argument_names, &shape.call_sig);
        let argument_site = RejectedArgumentSite {
            args,
            arg_tys,
            whole_arrays: &whole_arrays,
            signature: &signature,
            receiver_bindings: &receiver_bindings,
        };
        for (source, &parameter) in parameters.iter().enumerate() {
            let Some(RejectedArgumentInput {
                expected,
                actual,
                input,
                projection,
            }) = mapped_candidate.argument_input(self, source, argument_site)
            else {
                continue;
            };
            if let Some(projection) =
                projection.filter(|_| !self.receiver_is_assignable(actual, input))
            {
                // The null literal is checked against the parameter's own type before the
                // projection that prohibits the member is considered.
                if matches!(actual.kind(), TyKind::Null) {
                    self.report_assignability_error(
                        expected,
                        actual,
                        self.span(args[source]),
                        "argument",
                    );
                    continue;
                }
                let written_receiver = constraints.receiver.approximate_captures();
                let receiver = self.diagnostic_type_name(written_receiver, &[written_receiver]);
                let display = self.source_callable_display(candidate).unwrap_or_else(|| {
                    candidate.source_inputs.as_deref().map_or_else(
                        || Self::callable_candidate_display(name, candidate),
                        |declaration| {
                            Self::semantic_callable_display(
                                name,
                                &declaration.signature,
                                &candidate.call_sig,
                                candidate.context_count,
                                candidate.callable.suspend,
                                candidate.flags.reified,
                                declaration.signature.receiver,
                            )
                        },
                    )
                });
                let projection = match projection {
                    crate::symbol_resolver::InputProjection::Out => "out",
                    crate::symbol_resolver::InputProjection::Star => "star",
                };
                self.diags.error(self.span(args[source]), format!(
                    "receiver type '{receiver}' contains {projection} projection which prohibits the use of '{display}'."
                ));
                continue;
            }
            if !shape.call_sig.parameter_admits(parameter, expected, actual) {
                self.report_assignability_error(
                    expected,
                    actual,
                    self.span(args[source]),
                    "argument",
                );
            } else {
                self.expect_call_arg(scope, expected, args[source], actual);
            }
        }
        self.restore_type_parameter_owners(formal_owners);
        if self.diags.diags.len() > checkpoint {
            let signature = candidate.semantic_signature();
            let bindings = constraints.bindings(&self.fed_source(), &signature);
            self.report_explicit_type_argument_bound_errors(
                call, name, candidate, &signature, &bindings,
            );
            self.diags.sort_source_order_from(checkpoint);
            return Some(Ty::Error);
        }

        if let Some(result) = self.report_extension_receiver_type_mismatch(
            call,
            name,
            candidate,
            constraints,
            ReceiverAdmissionPhase::AfterArguments,
        ) {
            return Some(result);
        }

        let signature = candidate.semantic_signature();
        let bindings = constraints.bindings(&self.fed_source(), &signature);
        let bound_checkpoint = self.diags.diags.len();
        self.report_explicit_type_argument_bound_errors(
            call, name, candidate, &signature, &bindings,
        );
        if self.diags.diags.len() > bound_checkpoint {
            let mut display = self
                .source_callable_display(candidate)
                .unwrap_or_else(|| Self::callable_candidate_display(name, candidate));
            if candidate.classifier_static {
                display.insert_str(0, "static ");
            }
            self.diags.report_error(
                self.call_callee_name_span(call),
                crate::diagnostic_wording::inapplicable_candidate(&display),
            );
            self.diags.sort_source_order_from(checkpoint);
            return Some(Ty::Error);
        }
        self.rejected_dependency_signatures.remove(&call);
        None
    }

    /// Report the exact unavailable context parameter retained on a selected callable. Candidate
    /// selection already chose the declaration; diagnostics consume that identity and its applied
    /// semantic signature instead of falling back to a family-level context message.
    pub(super) fn report_selected_callable_missing_context(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        selected: &SelectedCallable,
    ) {
        let parameters = selected.applied_params();
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let missing = self
            .contextual_call_shape_result(
                scope,
                &parameters,
                &selected.call_sig,
                selected.context_count,
                argument_names,
            )
            .err();
        if let Some(missing) = missing {
            self.report_missing_context_parameter(call, missing, &selected.call_sig.param_names);
        } else {
            self.diags.error(
                self.call_callee_name_span(call),
                "no implicit value is available for the context parameters".to_string(),
            );
        }
    }

    /// Report a rejected sole candidate's explicitly written type arguments against its bounds,
    /// adding kotlinc's candidate diagnostic when the call also has value arguments.
    pub(super) fn report_rejected_explicit_type_argument_bounds(
        &mut self,
        call: ExprId,
        candidate: &crate::libraries::FunctionInfo,
        has_value_arguments: bool,
        explicit: &[Ty],
    ) -> bool {
        let Some(signature) = candidate.generic_sig.as_ref() else {
            return false;
        };
        let checkpoint = self.diags.diags.len();
        let bindings = crate::symbol_resolver::seeded_gsig_binds(signature, explicit);
        self.report_explicit_type_argument_bound_errors(
            call,
            &candidate.callable.name,
            candidate,
            signature,
            &bindings,
        );
        if self.diags.diags.len() == checkpoint {
            return false;
        }
        if has_value_arguments
            && !self.report_shaped_lambda_bound_mismatches(call, candidate, signature, &bindings)
        {
            let display = self.source_callable_display(candidate).unwrap_or_else(|| {
                Self::callable_candidate_display(&candidate.callable.name, candidate)
            });
            self.diags.report_error(
                self.call_callee_name_span(call),
                crate::diagnostic_wording::inapplicable_candidate(&display),
            );
        }
        true
    }

    /// A shaped lambda on the only overload is the call's argument diagnostic, not an
    /// inapplicable-candidate line: kotlinc reports the bound and `argument type mismatch` for
    /// the lambda even when both sides render as the explicit argument's function type.
    fn report_shaped_lambda_bound_mismatches(
        &mut self,
        call: ExprId,
        candidate: &crate::libraries::FunctionInfo,
        signature: &crate::libraries::GenericSig,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let Expr::Call { args, .. } = self.file.expr(call).clone() else {
            return false;
        };
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let context_count = candidate.context_count.min(signature.params.len());
        let Some(argument_parameters) = call_argument_parameter_indices(
            args.len(),
            signature.params.len().saturating_sub(context_count),
            argument_names,
            trailing_lambda,
            &candidate.call_sig.suffix(context_count),
        ) else {
            return false;
        };
        let mut reported = false;
        for (source, parameter) in argument_parameters.into_iter().enumerate() {
            let argument = args[source];
            if !matches!(self.file.expr(argument), Expr::Lambda { .. }) {
                continue;
            }
            let Some(expected) = signature
                .params
                .get(parameter + context_count)
                .copied()
                .map(|parameter| {
                    crate::types::ty_subst_formals(parameter, &signature.formals, bindings)
                })
                .filter(|expected| expected.non_null().is_fun())
            else {
                continue;
            };
            let actual = self.expr_types[argument.0 as usize];
            if !actual.non_null().is_fun() {
                continue;
            }
            if let Some(report) = self.argument_mismatch_message(expected, actual) {
                self.diags.report_error(self.span(argument), report);
                reported = true;
            }
        }
        reported
    }

    /// Retain upper-bound diagnostics when a rejected call still has one shape-matching candidate.
    /// Recovery uses the declaration's result so enclosing expressions remain typed, but an
    /// explicitly written invalid type argument remains an error owned by its source occurrence.
    pub(super) fn report_explicit_type_argument_bound_errors(
        &mut self,
        call: ExprId,
        name: &str,
        candidate: &crate::libraries::FunctionInfo,
        signature: &crate::libraries::GenericSig,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) {
        let Some(type_arguments) = self
            .file
            .call_type_args
            .get(&call.0)
            .map(|syntax| syntax.arguments.clone())
        else {
            return;
        };
        let declaration = Self::generic_callable_header(name, candidate);
        for (formal_index, type_argument) in type_arguments.iter().enumerate() {
            if type_argument.is_inference_placeholder() {
                continue;
            }
            let Some(formal) = signature.formals.get(formal_index) else {
                continue;
            };
            let Some(&actual) = bindings.get(formal.as_str()) else {
                continue;
            };
            for &bound in signature
                .formal_bounds
                .get(formal_index)
                .into_iter()
                .flatten()
            {
                let expected = crate::symbol_resolver::ty_subst_keep_unbound(bound, bindings);
                if self.generic_bound_admits(actual, expected) {
                    continue;
                }
                // A flexible Java bound exposes the written argument through that same platform
                // view in diagnostics (`T : Number!`, `String!`). This is declaration metadata,
                // not an origin branch: a non-flexible Kotlin bound keeps the written type exact.
                let diagnostic_actual = if expected.is_platform_nullable() {
                    expected.rewrap_nullability(actual.non_null())
                } else {
                    actual
                };
                let context = [expected, diagnostic_actual];
                let expected = self.diagnostic_type_name(expected, &context);
                let actual = self.diagnostic_type_name(diagnostic_actual, &context);
                let formal = crate::types::type_parameter_source_name(formal);
                self.diags.report_error(
                    type_argument.span,
                    crate::diagnostic_wording::upper_bound_violated(
                        crate::diagnostic_wording::BoundViolationSite::Application,
                        &format!("{formal} (of {declaration})"),
                        &expected,
                        &actual,
                    ),
                );
            }
        }
    }

    /// Report a generic call whose contextual result constraints disagree on a formal that also
    /// shapes a lambda argument. The call itself owns the inference failure, but each affected
    /// lambda remains a separately diagnosed source expression and its body must still be checked
    /// without the unavailable contextual input. This preserves the complete source-ordered
    /// diagnostic set instead of returning after the callee error and hiding body failures.
    pub(super) fn report_contextual_result_inference_failure(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        argument_parameters: Option<&[usize]>,
        inferred: ContextualFormal<'_>,
        implicit_lambda_label: Option<&str>,
    ) {
        let ContextualFormal { signature, formal } = inferred;
        let report = crate::diagnostic_wording::cannot_infer_parameter_type(
            crate::types::type_parameter_source_name(formal),
        );
        self.diags
            .report_error(self.call_callee_name_span(call), report.clone());

        for (source, &argument) in args.iter().enumerate() {
            let Some(parameter) = argument_parameters
                .and_then(|parameters| parameters.get(source))
                .and_then(|&parameter| signature.params.get(parameter))
            else {
                continue;
            };
            if !ty_mentions_param(*parameter, std::slice::from_ref(formal)) {
                continue;
            }
            let Expr::Lambda { params, body } = self.file.expr(argument).clone() else {
                continue;
            };
            self.diags.report_error(self.span(argument), report.clone());
            // The selected declaration still owns the lambda's shape, with its context, receiver
            // and value roles: `(T) -> String` gives it an implicit `it`. Only the formal that
            // could not be inferred is unavailable, and its uses read as `Any`.
            let erased =
                crate::fx_hash::HashMap::from_iter([(formal.clone(), Ty::obj("kotlin/Any"))]);
            let shape = crate::types::ty_subst(*parameter, &erased);
            self.omit_unshaped_any_receiver_type += 1;
            match shape.non_null().kind() {
                TyKind::Fun(function) => {
                    self.check_lambda_with_function_type_labeled(
                        scope,
                        argument,
                        function,
                        function.has_receiver,
                        implicit_lambda_label,
                    );
                }
                _ => {
                    self.expr_inner_lambda(
                        scope,
                        argument,
                        None,
                        params,
                        body,
                        implicit_lambda_label,
                    );
                }
            }
            self.omit_unshaped_any_receiver_type -= 1;
        }
    }

    /// Report the diagnostics owned by a lambda for which no callable supplied an expected
    /// function shape. This runs only after the scope tower is exhausted: probes remain silent,
    /// while the final rejected source form diagnoses every untyped written parameter and checks a
    /// lambda without a parameter list as declaring none, as the language does without a
    /// contextual function type.
    pub(super) fn report_unshaped_lambda_diagnostics(
        &mut self,
        scope: &CheckerScope<'_>,
        arguments: &[ExprId],
        implicit_label: Option<&str>,
    ) {
        for &argument in arguments {
            let Expr::Lambda { params, body } = self.file.expr(argument) else {
                continue;
            };
            if params.is_empty() {
                // No candidate gives the lambda a shape, so it declares no parameter: its body is
                // checked without one, and an `it` it reads resolves lexically or is unresolved.
                // kotlinc reports `{ length }` as `unresolved reference 'length'`.
                let (params, body) = (params.clone(), *body);
                self.omit_unshaped_any_receiver_type += 1;
                self.expr_inner_lambda(scope, argument, None, params, body, implicit_label);
                self.omit_unshaped_any_receiver_type -= 1;
                continue;
            }

            self.report_uninferrable_lambda_parameters(
                argument,
                true,
                unshaped_lambdas::LambdaShapeCoverage::Standalone,
            );
        }
    }

    /// Report a receiver call whose member and extension rungs all rejected the source arguments.
    pub(super) fn report_owned_member_failure(
        &mut self,
        call_args: CallArgs<'_>,
        name: &str,
        candidates: &[crate::libraries::FunctionInfo],
        failure: MemberMappingFailure,
    ) -> Option<Ty> {
        match self.rejected_call_owner(call_args.call, call_args.args, candidates) {
            RejectedCallOwner::Extension(_) => return None,
            RejectedCallOwner::Member => self.report_retained_member_mapping_failure(
                call_args.call,
                name,
                call_args.args,
                failure,
            ),
            RejectedCallOwner::Joined(contenders) => {
                self.report_joined_rejection(call_args.call, name, &contenders)
            }
        }
        Some(Ty::Error)
    }

    /// Choose the rejected candidate that owns the diagnostic.
    pub(super) fn rejected_call_owner(
        &self,
        call: ExprId,
        args: &[ExprId],
        candidates: &[crate::libraries::FunctionInfo],
    ) -> RejectedCallOwner {
        let contested = candidates.iter().any(|candidate| !candidate.is_extension())
            && candidates.iter().any(|candidate| candidate.is_extension());
        if !contested {
            return RejectedCallOwner::Member;
        }
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let mut contenders = candidates
            .iter()
            .map(|candidate| {
                let shape = rejected_candidate_argument_shape(
                    candidate,
                    args.len(),
                    argument_names,
                    trailing_lambda,
                );
                let generic = candidate
                    .generic_sig
                    .as_ref()
                    .is_some_and(|signature| !signature.formals.is_empty());
                (candidate, shape, generic)
            })
            .collect::<Vec<_>>();
        crate::symbol_resolver::retain_most_specific_declarations(
            &self.fed_source(),
            None,
            &mut contenders,
            |(candidate, shape, generic)| {
                let receiver = candidate
                    .is_extension()
                    .then(|| candidate.semantic_receiver())
                    .flatten();
                (receiver, shape.as_slice(), *generic, None)
            },
        );
        crate::trace_compiler!(
            "resolve",
            "rejected call owner call={call:?} candidates={} contenders={:?}",
            candidates.len(),
            contenders
                .iter()
                .map(|(candidate, shape, generic)| (candidate.is_extension(), shape, generic))
                .collect::<Vec<_>>(),
        );
        match contenders.as_slice() {
            [(only, _, _)] if only.is_extension() => {
                RejectedCallOwner::Extension(Box::new((*only).clone()))
            }
            [_] => RejectedCallOwner::Member,
            _ => RejectedCallOwner::Joined(
                contenders
                    .into_iter()
                    .map(|(candidate, _, _)| candidate.clone())
                    .collect(),
            ),
        }
    }

    /// Report a receiver call none of whose same-named `candidates` accepts the arguments: tied
    /// member and extension contenders, a mapping failure every candidate shares, the type
    /// mismatches of the one candidate the arguments map onto, or else NONE_APPLICABLE.
    pub(super) fn report_inapplicable_receiver_candidates(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        name: &str,
        constraints: CallConstraints<'_>,
        candidates: &[crate::libraries::FunctionInfo],
    ) {
        let CallArgs { call, args, .. } = call_args;
        let reported = self.report_member_and_extensions_inapplicable(call, name, args, candidates)
            || self.report_inapplicable_member_mapping_error(call, name, args, candidates)
            || self
                .report_single_mapped_candidate_type_errors(
                    scope,
                    call_args,
                    name,
                    constraints,
                    candidates,
                )
                .is_some();
        if !reported {
            self.diags.error(
                self.call_callee_name_span(call),
                self.inapplicable_member_candidates_message(name, candidates),
            );
        }
    }

    /// Report a receiver call that no member or extension of its receiver's type answers. The
    /// same-named extensions in scope are then kotlinc's candidates, each rejected by its receiver
    /// type alone, whatever the arguments; only when there are none is the reference unresolved.
    pub(super) fn report_unresolved_receiver_call(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        (receiver, name): (ExprId, &str),
        constraints: CallConstraints<'_>,
    ) {
        if self.report_declined_property_receiver(receiver, |checker, target| {
            checker
                .select_instance_member(target, name, call_args.arg_tys)
                .is_some()
        }) {
            return;
        }
        let extensions = self.resolver().receiver_mismatched_extensions(name);
        if !extensions.is_empty() {
            let message: crate::diag::Finding = match self.unique_most_specific_rejected(
                call_args.call,
                call_args.args,
                &extensions,
            ) {
                Some(candidate) => self
                    .wrong_receiver_diagnostic(
                        &self.receiver_mismatch_candidate_display(name, &candidate),
                        constraints.receiver,
                    )
                    .into(),
                None => self
                    .receiver_mismatch_candidates_message(name, &extensions, constraints.receiver)
                    .into(),
            };
            self.diags
                .report_finding(self.call_callee_name_span(call_args.call), message);
            return;
        }
        if self.report_receiver_function_value_type_arguments(
            scope,
            call_args.call,
            call_args.args,
            constraints.receiver,
            name,
        ) {
            return;
        }
        let message =
            self.unresolved_member_diagnostic(scope, Some(receiver), name, constraints.receiver);
        self.diags
            .report_error(self.call_callee_name_span(call_args.call), message);
        self.report_unshaped_lambda_diagnostics(scope, call_args.args, Some(name));
    }

    /// Report `receiver?.name(…)` when no member of that name exists on the receiver.
    pub(super) fn report_missing_safe_call_member(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        (receiver, receiver_ty): (ExprId, Ty),
        name: &str,
    ) {
        if self.report_receiver_function_value_type_arguments(scope, call, args, receiver_ty, name)
        {
            return;
        }
        let span = self.member_name_span(call, name);
        if self.defer_postponed_member_error(receiver_ty, Some(call), span, name) {
            return;
        }
        let message = self.unresolved_member_diagnostic(scope, Some(receiver), name, receiver_ty);
        self.diags.report_error(span, message);
    }

    /// The one candidate more specific than every other rejected one, a non-generic declaration
    /// breaking a tie with generic ones; kotlinc reports only that candidate when there is one.
    fn unique_most_specific_rejected(
        &self,
        call: ExprId,
        args: &[ExprId],
        candidates: &[crate::libraries::FunctionInfo],
    ) -> Option<crate::libraries::FunctionInfo> {
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        let mut contenders = candidates
            .iter()
            .map(|candidate| {
                let shape = rejected_candidate_argument_shape(
                    candidate,
                    args.len(),
                    argument_names,
                    trailing_lambda,
                );
                let generic = candidate
                    .generic_sig
                    .as_ref()
                    .is_some_and(|signature| !signature.formals.is_empty());
                (candidate, shape, generic)
            })
            .collect::<Vec<_>>();
        crate::symbol_resolver::retain_most_specific_declarations(
            &self.fed_source(),
            None,
            &mut contenders,
            |(candidate, shape, generic)| {
                (
                    candidate.semantic_receiver(),
                    shape.as_slice(),
                    *generic,
                    None,
                )
            },
        );
        match contenders.as_slice() {
            [(only, _, _)] => Some((*only).clone()),
            _ => None,
        }
    }

    /// kotlinc's NONE_APPLICABLE over candidates each rejected by its receiver type: every
    /// candidate, in declaration order, followed by its reason.
    fn receiver_mismatch_candidates_message(
        &self,
        name: &str,
        candidates: &[crate::libraries::FunctionInfo],
        receiver: Ty,
    ) -> String {
        let mut message = String::from("none of the following candidates is applicable:");
        for candidate in candidates {
            let display = self.receiver_mismatch_candidate_display(name, candidate);
            let reason = self.wrong_receiver_diagnostic(&display, receiver);
            message.push_str(&format!("\n\n{display}:\n  {}", reason.message));
        }
        message
    }

    /// A candidate a receiver type mismatch rejected, as kotlinc renders it.
    fn receiver_mismatch_candidate_display(
        &self,
        name: &str,
        candidate: &crate::libraries::FunctionInfo,
    ) -> String {
        self.source_callable_display(candidate).unwrap_or_else(|| {
            Self::callable_candidate_display_with_alias_constructor(
                name,
                candidate,
                |signature, member| {
                    Self::generic_constructor_display_with_type(signature, member, &|ty| {
                        self.declared_function_semantic_type(ty).source_name()
                    })
                },
            )
        })
    }

    /// A candidate as kotlinc renders it in a diagnostic: its source declaration when there is
    /// one, otherwise its signature.
    pub(super) fn member_candidate_display(
        &self,
        name: &str,
        candidate: &crate::libraries::FunctionInfo,
    ) -> String {
        self.source_callable_display(candidate).unwrap_or_else(|| {
            // An extension's `callable.params` prepends the receiver while `call_sig` does not;
            // skip it so names and types stay parallel.
            let (params, receiver) = match candidate.kind {
                crate::libraries::FnKind::Extension => (
                    &candidate.callable.params[1.min(candidate.callable.params.len())..],
                    candidate.receiver,
                ),
                _ => (candidate.callable.params.as_slice(), None),
            };
            let parameters = Self::callable_ref_parameters(params, &candidate.call_sig.param_names);
            let suspend = if candidate.callable.suspend {
                "suspend "
            } else {
                ""
            };
            match receiver {
                Some(receiver) => format!(
                    "{suspend}fun {}.{name}({parameters}): {}",
                    receiver.source_name(),
                    candidate.callable.ret.source_name()
                ),
                None => format!(
                    "{suspend}fun {name}({parameters}): {}",
                    candidate.callable.ret.source_name()
                ),
            }
        })
    }

    /// Report NONE_APPLICABLE over tied rejected candidates.
    pub(super) fn report_member_and_extensions_inapplicable(
        &mut self,
        call: ExprId,
        name: &str,
        args: &[ExprId],
        candidates: &[crate::libraries::FunctionInfo],
    ) -> bool {
        match self.rejected_call_owner(call, args, candidates) {
            RejectedCallOwner::Joined(contenders) => {
                self.report_joined_rejection(call, name, &contenders);
                true
            }
            RejectedCallOwner::Member | RejectedCallOwner::Extension(_) => false,
        }
    }

    pub(super) fn report_joined_rejection(
        &mut self,
        call: ExprId,
        name: &str,
        contenders: &[crate::libraries::FunctionInfo],
    ) {
        self.diags.error(
            self.call_callee_name_span(call),
            self.inapplicable_member_candidates_message(name, contenders),
        );
    }

    pub(super) fn report_retained_member_mapping_failure(
        &mut self,
        call: ExprId,
        name: &str,
        args: &[ExprId],
        retained: MemberMappingFailure,
    ) {
        let candidate = retained.candidate;
        self.report_callable_arg_mapping_error(
            call,
            args,
            DiagnosticFunction {
                name,
                params: &candidate.semantic_params(),
                param_names: &candidate.call_sig.param_names,
                param_defaults: &candidate.call_sig.param_defaults,
                required: candidate.call_sig.required,
                vararg_index: candidate.call_sig.vararg_index,
                context_count: candidate.context_count,
                ret: candidate.callable.ret,
                // Retained mapping failures can name an inherited declaration whose SourceMember
                // ordinal belongs to a different bounded parse. The selected FunctionInfo already
                // carries the complete stable generic/default/context shape; render that record
                // directly instead of indexing the current transient AST.
                source_display: Some(Self::generic_callable_display(name, &candidate)),
            },
            retained.failure,
        );
    }

    pub(super) fn same_argument_mapping_shape(
        first: &crate::libraries::FunctionInfo,
        candidate: &crate::libraries::FunctionInfo,
    ) -> bool {
        candidate.semantic_receiver() == first.semantic_receiver()
            && candidate.semantic_params() == first.semantic_params()
            && candidate.context_count == first.context_count
            && candidate.call_sig.param_names == first.call_sig.param_names
            && candidate.call_sig.param_defaults == first.call_sig.param_defaults
            && candidate.call_sig.required == first.call_sig.required
            && candidate.call_sig.vararg == first.call_sig.vararg
            && candidate.call_sig.vararg_index == first.call_sig.vararg_index
    }

    /// Report a mapped extension rejected only by its declaration receiver or receiver bounds.
    fn report_extension_receiver_type_mismatch(
        &mut self,
        call: ExprId,
        name: &str,
        candidate: &crate::libraries::FunctionInfo,
        constraints: CallConstraints<'_>,
        phase: ReceiverAdmissionPhase,
    ) -> Option<Ty> {
        // A single extension candidate whose arguments map cleanly can still be rejected by its
        // declaration receiver or by a bound on a type variable contributed by that receiver. Keep
        // this declaration-aware: the same normalized candidate shape covers source, module and
        // dependency callables, and no spelling or provider-origin branch participates.
        let signature = candidate.semantic_signature();
        let bindings = constraints.bindings(&self.fed_source(), &signature);
        let declared_receiver = signature
            .receiver
            .or_else(|| candidate.semantic_receiver())
            .map(|receiver| crate::symbol_resolver::ty_subst_keep_unbound(receiver, &bindings));
        let receiver_type_mismatch = candidate.is_extension()
            && declared_receiver.is_some_and(|declared| {
                !self.receiver_is_assignable(constraints.receiver, declared)
                    && !self.numeric_class_receiver_converts(constraints.receiver, declared)
            });
        let receiver_bound_mismatch = matches!(phase, ReceiverAdmissionPhase::AfterArguments)
            && candidate.is_extension()
            && signature.receiver.is_some_and(|receiver| {
                signature
                    .formals
                    .iter()
                    .enumerate()
                    .filter(|(_, formal)| {
                        candidate.constructor_alias.is_some()
                            || ty_mentions_param(receiver, std::slice::from_ref(*formal))
                    })
                    .any(|(index, formal)| {
                        let Some(&actual) = bindings.get(formal.as_str()) else {
                            return false;
                        };
                        signature
                            .formal_bounds
                            .get(index)
                            .into_iter()
                            .flatten()
                            .copied()
                            .map(|bound| {
                                crate::symbol_resolver::ty_subst_keep_unbound(bound, &bindings)
                            })
                            .any(|bound| !self.generic_bound_admits(actual, bound))
                    })
            });
        if !receiver_type_mismatch && !receiver_bound_mismatch {
            return None;
        }

        if receiver_type_mismatch
            && candidate.constructor_alias.is_some()
            && constraints.type_args.is_empty()
        {
            // An inadmissible alias receiver does not open argument/result inference for its
            // constructor. Preserve formals already bound by the receiver itself, but report each
            // remaining alias formal even when an argument or expected result would have solved it.
            let receiver_bindings = CallConstraints {
                expected: None,
                ..constraints
            }
            .bindings(&self.fed_source(), &signature);
            for formal in &signature.formals {
                if !receiver_bindings.contains_key(formal.as_str()) {
                    self.diags.report_error(
                        self.call_callee_name_span(call),
                        crate::diagnostic_wording::cannot_infer_parameter_type(
                            crate::types::type_parameter_source_name(formal),
                        ),
                    );
                }
            }
        }

        let display = self.receiver_mismatch_candidate_display(name, candidate);
        self.diags.report_error(
            self.call_callee_name_span(call),
            self.wrong_receiver_diagnostic(&display, constraints.receiver),
        );

        // Although the candidate is inapplicable, kotlinc retains its inferred result for the
        // enclosing expression's own type check. Returning that provisional type lets the existing
        // initializer/return/assignment boundary emit its context-specific mismatch without
        // committing a selected call or inventing that diagnostic here.
        // A projection is a constraint on a classifier argument, not a value type. Materialize the
        // provisional result through the same position-aware specialization as a selected call:
        // `List<*>` constraining `T` makes `fun <T> ...: List<T>` read as `List<Any?>`, not as the
        // non-denotable recovery type `List<*>`.
        let inferred = crate::symbol_resolver::specialize_signature_output_type(
            &self.fed_source(),
            signature.ret,
            &bindings,
        );
        Some(
            candidate
                .ret
                .apply(signature.apply_return_policy(self.libraries, inferred)),
        )
    }
}

/// kotlinc's `NULL_FOR_NONNULL_TYPE`: the null literal where a non-null `expected` value goes.
fn null_for_nonnull_type(expected: &str) -> crate::diag::NamedMessage {
    crate::diag::NamedMessage {
        name: crate::diag::names::NULL_FOR_NONNULL_TYPE,
        message: format!("Null cannot be a value of a non-null type '{expected}'."),
    }
}
