//! Commitment of a selected callable's source arguments.
//!
//! Selection decides which callable won; this maps the call's named, default, vararg and
//! trailing-lambda arguments onto that winner's parameters and commits each argument against its
//! parameter slot, for every selected callable whatever its origin.

use super::*;
use crate::types::TyKind;

const SELECTED_INDEXED_ARGUMENT_MISMATCH: &str =
    "selected indexed operator's arguments do not match its parameters";

/// Argument slots and the declaration-owned default flags of the mapping that produced them.
///
/// The two travel together: a slot vector without its flags, or flags of a different length, is
/// not a commitment checked FIR can read.
#[derive(Clone, Debug, Default)]
pub struct SelectedArgumentCommitment {
    pub slots: Vec<Option<ExprId>>,
    pub declares_default: Vec<bool>,
    /// Every written source argument mapped to its selected declaration slot. Repeated entries for
    /// one slot are distinct vararg elements; `vararg_element` distinguishes those elements from a
    /// named/spread whole-array argument.
    pub argument_bindings: Vec<SelectedArgumentBinding>,
    /// Solutions of a frame this commitment reopened for its lambda and then closed. Every caller
    /// of the shared path reads them from here; the frame itself is gone before the call returns.
    pub(super) reopened_solutions: crate::symbol_resolver::GSigBinds,
}

#[derive(Clone, Debug)]
pub struct SelectedArgumentBinding {
    pub argument: ExprId,
    pub parameter: usize,
    pub vararg_element: bool,
    /// Declaration-owned occurrence read by this argument before contextual argument checking.
    /// A non-lexical expression instead uses its final checked type: its probe can be an erased
    /// provider upper face that is not the occurrence the selected call committed.
    pub(super) source_declared_type: Option<Ty>,
    /// Reified provenance of the same occurrence, captured while its lexical type-parameter scope
    /// is available. Diagnostics consume this semantic tree and never recover declaration facts
    /// from a source name.
    pub(super) source_provenance: super::intersection_inference::ReifiedArgumentProvenance,
    /// Complete source inference fact retained before contextual argument checking can replace the
    /// expression's selected-call commitment with its expected denotable result.
    pub(super) source_intersection: Option<super::intersection_inference::InferredIntersection>,
}

impl SelectedArgumentBinding {
    pub(super) fn reified_occurrence(&self, checked: Ty) -> Ty {
        self.source_declared_type.unwrap_or(checked)
    }

    /// Provenance of the element this binding contributes to a selected single-vararg call.
    /// Expanded elements contribute their occurrence directly; a named or spread whole array
    /// contributes the provenance nested under its array element.
    pub(super) fn single_vararg_element_reified_provenance(
        &self,
    ) -> &super::intersection_inference::ReifiedArgumentProvenance {
        if self.vararg_element {
            &self.source_provenance
        } else {
            self.source_provenance
                .argument(0)
                .unwrap_or(super::intersection_inference::ReifiedArgumentProvenance::NONE)
        }
    }
}

impl std::ops::Deref for SelectedArgumentCommitment {
    type Target = [Option<ExprId>];

    fn deref(&self) -> &Self::Target {
        &self.slots
    }
}

impl IntoIterator for SelectedArgumentCommitment {
    type Item = Option<ExprId>;
    type IntoIter = std::vec::IntoIter<Option<ExprId>>;

    fn into_iter(self) -> Self::IntoIter {
        self.slots.into_iter()
    }
}

/// The parameter types one selected call checks its source arguments against, each in the layout
/// of the call's source-visible parameters.
pub(super) struct SelectedParameters<'p> {
    /// The selection as published, over the callee's declared formals.
    pub(super) applied: &'p [Ty],
    /// The parameters as declared, before the call's own type arguments apply.
    pub(super) declared: &'p [Ty],
    /// Declaration before receiver application, with the selected source-to-declaration slots.
    pub(super) callback_declarations: Option<(&'p [Ty], &'p [usize])>,
    /// `applied` over the call's own variables, when selection solved the call over them: a
    /// variable it left unsolved is still the call's, distinct from any declared formal in scope.
    pub(super) call_site: Option<&'p [Ty]>,
    /// The declaration the call was selected against, which a mapping error quotes.
    pub(super) callee: CalleeDeclaration<'p>,
}

/// The declaration a selected call's argument mapping failed against, rendered only when a
/// mapping error needs to quote it.
#[derive(Clone, Copy)]
pub(super) enum CalleeDeclaration<'p> {
    Function(&'p crate::libraries::FunctionInfo),
    Member {
        name: &'p str,
        member: &'p crate::libraries::LibraryMember,
    },
    /// A constructor, whose display names its class through the generic signature's result.
    Constructor(&'p crate::libraries::LibraryMember),
    /// A callee known only by the signature its call was checked against.
    Signature(CalleeSignature<'p>),
}

impl<'p> CalleeDeclaration<'p> {
    /// The type variables the callee declares itself, when its generic signature is known.
    pub(super) fn own_formals(self) -> Option<&'p [crate::types::TyParamName]> {
        match self {
            Self::Function(function) => function
                .callable
                .generic_sig
                .as_ref()
                .map(|signature| signature.formals.as_slice()),
            Self::Member { member, .. } | Self::Constructor(member) => member
                .generic_sig
                .as_ref()
                .map(|signature| signature.formals.as_slice()),
            Self::Signature(_) => None,
        }
    }

    pub(super) fn member(name: &'p str, member: &'p crate::libraries::LibraryMember) -> Self {
        Self::Member { name, member }
    }
}

/// The signature facts a [`CalleeDeclaration::Signature`] renders as `fun name(a: T): R`.
#[derive(Clone, Copy)]
pub(super) struct CalleeSignature<'p> {
    pub(super) name: &'p str,
    pub(super) params: &'p [Ty],
    pub(super) call_sig: &'p CallSig,
    pub(super) context_count: usize,
    pub(super) ret: Ty,
}

impl<'p> SelectedParameters<'p> {
    /// Parameters of a call whose callbacks are declared where the selection published them.
    pub(super) fn new(
        callee: CalleeDeclaration<'p>,
        applied: &'p [Ty],
        declared: &'p [Ty],
        call_site: Option<&'p [Ty]>,
    ) -> Self {
        Self {
            applied,
            declared,
            callback_declarations: None,
            call_site,
            callee,
        }
    }

    /// A library member's own parameters, with no call-site instantiation.
    pub(super) fn of_member(name: &'p str, member: &'p crate::libraries::LibraryMember) -> Self {
        Self::new(
            CalleeDeclaration::member(name, member),
            &member.params,
            &member.params,
            None,
        )
    }

    pub(super) fn with_callback_declarations(
        mut self,
        callback_declarations: Option<(&'p [Ty], &'p [usize])>,
    ) -> Self {
        self.callback_declarations = callback_declarations;
        self
    }
}

/// Source facts frozen together for one selected argument: the declaration-owned occurrence, its
/// intersection fact, and the actual type provenance is read from.
struct SelectedArgumentSource {
    declared_type: Option<Ty>,
    intersection: Option<super::intersection_inference::InferredIntersection>,
    actual: Ty,
}

/// The value parameters of a selected subscript operator, as this call applied them, with the
/// signature that declares them.
pub(super) struct IndexedOperatorParameters<'a> {
    pub(super) params: &'a [Ty],
    pub(super) vararg: Option<usize>,
    pub(super) signature: Option<&'a crate::libraries::GenericSig>,
    pub(super) erased: crate::libraries::ParamFlags,
}

impl Checker<'_> {
    /// The declaration a mapping error quotes for `callee`.
    pub(super) fn callee_declaration_display(
        &self,
        callee: CalleeDeclaration<'_>,
    ) -> Option<String> {
        match callee {
            CalleeDeclaration::Function(function) => {
                Some(self.mapping_candidate_display(&function.callable.name, function))
            }
            CalleeDeclaration::Member { name, member } => {
                Some(Self::library_member_candidate_display(name, member))
            }
            CalleeDeclaration::Constructor(member) => member
                .generic_sig
                .as_ref()
                .map(|signature| Self::generic_constructor_display(signature, member)),
            CalleeDeclaration::Signature(signature) => DiagnosticFunction {
                name: signature.name,
                params: signature.params,
                param_names: &signature.call_sig.param_names,
                param_defaults: &signature.call_sig.param_defaults,
                required: signature.call_sig.required,
                vararg_index: signature.call_sig.vararg_index,
                context_count: signature.context_count,
                ret: signature.ret,
                source_display: None,
            }
            .declaration(),
        }
    }

    /// Freeze one selected argument only after its contextual check has committed the nested
    /// winner. A pre-check snapshot can retain a discarded probe or miss an intersection that the
    /// selected expectation finalizes.
    fn finalized_selected_argument_binding(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        parameter: usize,
        vararg_element: bool,
        mut source: SelectedArgumentSource,
    ) -> SelectedArgumentBinding {
        let source_provenance = self.finalized_selected_argument_reified_provenance(
            scope,
            argument,
            source.declared_type.unwrap_or(source.actual),
        );
        if let Some(intersection) = &mut source.intersection {
            intersection.through_flexible |= source_provenance.crossed_flexible_boundary();
        }
        SelectedArgumentBinding {
            argument,
            parameter,
            vararg_element,
            source_declared_type: source.declared_type,
            source_provenance,
            source_intersection: source.intersection,
        }
    }

    /// Capture the source facts of an already-selected argument mapping before a later contextual
    /// check can replace an expression's committed type or intersection. Constructors use this
    /// seam because their generic class inference and concrete-parameter recheck are separate.
    pub(super) fn capture_prechecked_argument_bindings(
        &self,
        scope: &CheckerScope<'_>,
        arguments: &[ExprId],
        actuals: &[Ty],
        parameters: &[usize],
        vararg: Option<usize>,
        argument_names: Option<&[Option<String>]>,
    ) -> Vec<SelectedArgumentBinding> {
        arguments
            .iter()
            .zip(parameters)
            .enumerate()
            .map(|(source, (&argument, &parameter))| {
                let whole_array = vararg == Some(parameter)
                    && (self.file.is_spread_arg(argument)
                        || argument_names
                            .and_then(|names| names.get(source))
                            .is_some_and(Option::is_some));
                let source_declared_type = self.local_variable_read(scope, argument);
                let source_provenance = self.finalized_selected_argument_reified_provenance(
                    scope,
                    argument,
                    source_declared_type.unwrap_or(actuals[source]),
                );
                let mut source_intersection = self.inferred_expression_intersection_fact(argument);
                if let Some(intersection) = &mut source_intersection {
                    intersection.through_flexible |= source_provenance.crossed_flexible_boundary();
                }
                SelectedArgumentBinding {
                    argument,
                    parameter,
                    vararg_element: vararg == Some(parameter) && !whole_array,
                    source_declared_type,
                    source_provenance,
                    source_intersection,
                }
            })
            .collect()
    }

    /// Commit an already-checked call whose semantic declaration is one vararg parameter. Compiler
    /// supplied array creators use this after checking their operands so their reified element
    /// diagnostics consume the same stable source facts as ordinary selected callables.
    pub(super) fn commit_checked_single_vararg_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        arguments: &[ExprId],
        actuals: &[Ty],
        whole_arrays: &[bool],
    ) {
        if arguments.len() != actuals.len() || arguments.len() != whole_arrays.len() {
            debug_assert!(false, "checked vararg arguments must retain source arity");
            return;
        }
        let argument_bindings = arguments
            .iter()
            .zip(actuals)
            .zip(whole_arrays)
            .map(|((&argument, &actual), &whole_array)| {
                let source_declared_type = self.local_variable_read(scope, argument);
                let source_provenance = self.finalized_selected_argument_reified_provenance(
                    scope,
                    argument,
                    source_declared_type.unwrap_or(actual),
                );
                let mut source_intersection = self.inferred_expression_intersection_fact(argument);
                if let Some(intersection) = &mut source_intersection {
                    intersection.through_flexible |= source_provenance.crossed_flexible_boundary();
                }
                SelectedArgumentBinding {
                    argument,
                    parameter: 0,
                    vararg_element: !whole_array,
                    source_declared_type,
                    source_provenance,
                    source_intersection,
                }
            })
            .collect::<Vec<_>>();
        self.commit_selected_argument_mapping(call, 1, &argument_bindings, &[]);
    }

    /// Publish an exact source-to-parameter mapping through the checked commitment consumed by
    /// every selected call. The first expanded vararg element occupies the parameter slot
    /// (matching [`map_call_args`]); every element remains distinct in `argument_bindings`.
    pub(super) fn commit_selected_argument_mapping(
        &mut self,
        call: ExprId,
        parameter_count: usize,
        argument_bindings: &[SelectedArgumentBinding],
        omitted: &[usize],
    ) {
        let mut slots = vec![None; parameter_count];
        for binding in argument_bindings {
            if let Some(slot) = slots.get_mut(binding.parameter) {
                slot.get_or_insert(binding.argument);
            }
        }
        let mut declares_default = vec![false; parameter_count];
        for &parameter in omitted {
            if let Some(declared) = declares_default.get_mut(parameter) {
                *declared = true;
            }
        }
        self.resolved_call_arg_slots.insert(
            call,
            SelectedArgumentCommitment {
                slots,
                declares_default,
                argument_bindings: argument_bindings.to_vec(),
                reopened_solutions: crate::symbol_resolver::GSigBinds::default(),
            },
        );
    }

    /// Validate the source arguments of one already-selected callable and commit their semantic
    /// parameter slots. Selection owns WHICH callable won; this origin-neutral seam owns Kotlin's
    /// named/default/vararg/trailing-lambda mapping for every selected callable.
    ///
    pub(super) fn expect_selected_call_args(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        parameters: SelectedParameters<'_>,
        call_sig: &CallSig,
        argument_expectations: Option<&HashMap<ExprId, Ty>>,
    ) -> bool {
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        // Selection has already chosen this callable. An inapplicable member extension yielded
        // earlier must not suppress the report-mode diagnostics of the argument re-check.
        self.clear_retained_member_extension_rejection(call);
        let SelectedParameters {
            applied: params,
            declared: declared_params,
            callback_declarations,
            call_site: call_site_params,
            callee,
        } = parameters;
        let arg_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let trailing_lambda = self.file.call_has_trailing_lambda.contains(&call.0);
        // Candidate probing and selected-call commitment must expose the same implicit label.
        // Rechecking a postponed/SAM lambda against the winner otherwise drops `return@callee`
        // even though the call syntax—and therefore the label—has not changed.
        let implicit_lambda_label = call_implicit_lambda_label(self.file, call).map(str::to_string);
        let slots = match map_call_args(
            args,
            arg_names,
            crate::libraries::ParameterSlots::of(call_sig, params.len()),
            trailing_lambda,
        ) {
            Ok(slots) => slots,
            Err(error) => {
                let declaration = self.callee_declaration_display(callee);
                self.report_call_arg_mapping_error(call, args, error, declaration.as_deref());
                return false;
            }
        };
        let Some(argument_parameters) = call_argument_parameter_indices(
            args.len(),
            params.len(),
            arg_names,
            trailing_lambda,
            call_sig,
        ) else {
            debug_assert!(false, "successful argument mapping must be invertible");
            return false;
        };
        let site = self.call_site(call);
        let mut argument_bindings = Vec::with_capacity(args.len());
        let mut reopened_lambdas = Vec::new();
        for (source, (&argument, &parameter)) in args.iter().zip(&argument_parameters).enumerate() {
            let Some((&array_or_parameter, &probed_actual)) =
                params.get(parameter).zip(arg_tys.get(source))
            else {
                debug_assert!(false, "selected call argument lies outside its signature");
                return false;
            };
            // The probe was checked under this call's variables; the selection it commits to is
            // published over the callee's own formals.
            let probed_actual = crate::types::ty_declared_at_call(probed_actual, site);
            let named = arg_names
                .and_then(|names| names.get(source))
                .is_some_and(Option::is_some);
            let whole_array = call_sig.vararg_index == Some(parameter)
                && (named || self.file.is_spread_arg(argument));
            let source_declared_type = self.local_variable_read(scope, argument);
            // The selected parameter check may replace a non-denotable source join with its
            // denotable expected type. Retain that source fact now, then add flexible-boundary
            // provenance only after the contextual check has finalized the value sidecar.
            let source_intersection = self.inferred_expression_intersection_fact(argument);
            let inferred = argument_expectations
                .and_then(|expectations| expectations.get(&argument))
                .copied();
            let expected = if call_sig.vararg_index == Some(parameter) {
                self.vararg_argument_expected(
                    array_or_parameter,
                    probed_actual,
                    whole_array,
                    inferred,
                )
            } else {
                inferred.unwrap_or(array_or_parameter)
            };
            let vararg_element = call_sig.vararg_index == Some(parameter) && !whole_array;
            let declared_parameter = declared_params[parameter];
            let declared = if vararg_element {
                declared_parameter
                    .array_read_elem()
                    .unwrap_or(declared_parameter)
            } else {
                declared_parameter
            };
            // A nested generic call is completed against its parameter only once that parameter
            // is a type of this site. Until the enclosing call solves the selected call's open
            // variables, the nested call keeps its own and joins that enclosing system instead.
            let parameter_is_inferred = crate::types::ty_names_call_formal(declared, site);
            let open_at_call = call_site_params
                .and_then(|call_site| call_site.get(parameter))
                .is_some_and(|&call_site| {
                    let call_site = if vararg_element {
                        call_site.array_read_elem().unwrap_or(call_site)
                    } else {
                        call_site
                    };
                    crate::types::ty_mentions_call_variable(call_site, site)
                        && crate::types::ty_declared_at_call(call_site, site) == expected
                });
            if open_at_call && self.unbound_contextual_result_signature(argument).is_some() {
                crate::trace_compiler!(
                    "lambda_apply",
                    "defer selected argument={argument:?} expected={expected:?}",
                );
                self.record_committed_lambda_argument(call, argument, declared);
                argument_bindings.push(self.finalized_selected_argument_binding(
                    scope,
                    argument,
                    parameter,
                    vararg_element,
                    SelectedArgumentSource {
                        declared_type: source_declared_type,
                        intersection: source_intersection,
                        actual: probed_actual,
                    },
                ));
                continue;
            }
            // A lambda whose written parameter names no type, bound to a bare type variable that
            // only its own arity-probe gave a shape, is still unshaped: the selection took the
            // probe's function type for the variable, which would hide the missing inference.
            let expected = self
                .lambda_bound_only_the_callee_variable(&unshaped_lambdas::LambdaParameterBinding {
                    call,
                    argument,
                    probed_actual,
                    expected,
                    declared,
                })
                .unwrap_or(expected);
            // A lambda whose call-site type still names this call's variables is rechecked inside
            // that call's frame. The declared parameter (`MutableSet<E>`) is the same type with
            // the variable erased back to the formal, and checking the body against it reports a
            // mismatch the frame would have kept as a constraint.
            let reopened = (open_at_call
                && matches!(self.file.expr(argument), Expr::Lambda { .. }))
            .then(|| self.reopen_call_lambda(call, argument, call_site_params, parameter))
            .flatten();
            let expected = reopened.unwrap_or(expected);
            let has_receiver = call_sig
                .lambda_receiver_params
                .get(parameter)
                .copied()
                .unwrap_or(false);
            self.record_inferred_lambda_result(argument, declared);
            let actual = if reopened.is_some() {
                self.check_expected_operand(
                    scope,
                    argument,
                    expected,
                    has_receiver,
                    implicit_lambda_label.as_deref(),
                )
            } else {
                self.selected_argument_type(
                    scope,
                    argument,
                    probed_actual,
                    expected,
                    SelectedFormal {
                        signature: call_sig,
                        index: parameter,
                    },
                    implicit_lambda_label.as_deref(),
                )
            };
            self.record_committed_lambda_argument(call, argument, declared);
            if whole_array {
                self.expect_whole_array_vararg_arg(
                    Some(scope),
                    argument,
                    actual,
                    array_or_parameter,
                );
                argument_bindings.push(self.finalized_selected_argument_binding(
                    scope,
                    argument,
                    parameter,
                    vararg_element,
                    SelectedArgumentSource {
                        declared_type: source_declared_type,
                        intersection: source_intersection,
                        actual,
                    },
                ));
                continue;
            }
            if self.commit_implicit_integer_coercion(
                argument,
                expected,
                call_sig
                    .implicit_integer_coercion
                    .get(parameter)
                    .copied()
                    .unwrap_or(false),
            ) {
                argument_bindings.push(self.finalized_selected_argument_binding(
                    scope,
                    argument,
                    parameter,
                    vararg_element,
                    SelectedArgumentSource {
                        declared_type: source_declared_type,
                        intersection: source_intersection,
                        actual,
                    },
                ));
                continue;
            }
            let callback_declaration = callback_declaration_at(
                self.file,
                callback_declarations,
                argument,
                parameter,
                vararg_element,
            );
            argument_bindings.push(self.commit_non_vararg_argument(NonVarargExpectation {
                scope,
                call_sig,
                call,
                callee,
                argument,
                parameter,
                vararg_element,
                expected,
                declared,
                callback_declaration,
                actual,
                parameter_is_inferred,
                has_receiver,
                implicit_lambda_label: implicit_lambda_label.as_deref(),
                source_declared_type,
                source_intersection: source_intersection.clone(),
            }));
            if let Some(site_expected) = reopened
                .is_some()
                .then(|| call_site_params.and_then(|params| params.get(parameter).copied()))
                .flatten()
            {
                reopened_lambdas.push((
                    argument_bindings.len() - 1,
                    argument,
                    parameter,
                    vararg_element,
                    site_expected,
                    declared,
                    parameter_is_inferred,
                    has_receiver,
                    source_declared_type,
                    source_intersection,
                ));
            }
        }
        // `reopen_call_lambda` pushes this call's frame from the shared path. Close it before
        // returning so a nested extension cannot leave it above the enclosing lambda: that
        // lambda's probe pops one frame, and it must be its own.
        let reopened_solutions = self.absorb_reopened_call_frame(call);
        if !reopened_solutions.is_empty() {
            for (
                binding_index,
                argument,
                parameter,
                vararg_element,
                site_expected,
                declared,
                parameter_is_inferred,
                has_receiver,
                source_declared_type,
                source_intersection,
            ) in reopened_lambdas
            {
                let resolved_expected =
                    substitute_site_variables(site_expected, site, &reopened_solutions);
                if resolved_expected == site_expected
                    || crate::types::ty_mentions_call_variable(resolved_expected, site)
                {
                    continue;
                }
                let actual = self.check_expected_operand(
                    scope,
                    argument,
                    resolved_expected,
                    has_receiver,
                    implicit_lambda_label.as_deref(),
                );
                argument_bindings[binding_index] =
                    self.commit_non_vararg_argument(NonVarargExpectation {
                        scope,
                        call_sig,
                        call,
                        callee,
                        argument,
                        parameter,
                        vararg_element,
                        expected: resolved_expected,
                        declared,
                        callback_declaration: callback_declaration_at(
                            self.file,
                            callback_declarations,
                            argument,
                            parameter,
                            vararg_element,
                        ),
                        actual,
                        parameter_is_inferred,
                        has_receiver,
                        implicit_lambda_label: implicit_lambda_label.as_deref(),
                        source_declared_type,
                        source_intersection,
                    });
            }
        }
        if !self.commit_selected_argument_slots(call, slots, &call_sig.param_defaults) {
            return false;
        }
        let commitment = self
            .resolved_call_arg_slots
            .get_mut(&call)
            .expect("the selected argument commitment was just inserted");
        commitment.argument_bindings = argument_bindings;
        commitment.reopened_solutions = reopened_solutions;
        true
    }

    /// Record expectation and finalized binding for one non-whole-array selected call argument.
    fn commit_non_vararg_argument(
        &mut self,
        input: NonVarargExpectation<'_, '_>,
    ) -> SelectedArgumentBinding {
        let NonVarargExpectation {
            scope,
            call_sig,
            call,
            callee,
            argument,
            parameter,
            vararg_element,
            expected,
            declared,
            callback_declaration,
            actual,
            parameter_is_inferred,
            has_receiver,
            implicit_lambda_label,
            source_declared_type,
            source_intersection,
        } = input;
        if let Some(formals) = callee.own_formals() {
            self.record_reference_own_formals(argument, formals);
        }
        self.expect_call_arg_labeled(
            scope,
            ParameterTypeExpectation {
                expected,
                declared,
                enhanced: !vararg_element
                    && (call_sig
                        .java_declared_nonnull_params
                        .get(parameter)
                        .copied()
                        .unwrap_or(false)
                        || call_sig
                            .enhanced_params
                            .get(parameter)
                            .copied()
                            .unwrap_or(false)
                        || call_sig
                            .erased_params
                            .get(parameter)
                            .copied()
                            .unwrap_or(false)
                        || call_sig
                            .java_marked_type_variable_params
                            .get(parameter)
                            .copied()
                            .unwrap_or(false)
                        || matches!(callee, CalleeDeclaration::Member { member, .. }
                            if self.parameter_expectation_is_enhanced(call, member, parameter))),
                callback_declaration,
            },
            argument,
            self.captured_call_argument(
                scope,
                argument,
                actual,
                super::receiver_capture::InferredParameter {
                    expected,
                    inferred: parameter_is_inferred,
                },
            ),
            has_receiver,
            implicit_lambda_label,
        );
        if !vararg_element && call_sig.java_warning_nonnull_params.get(parameter) == Some(&true) {
            self.note_java_nullable_argument(call, argument, callee, actual, expected);
        } else if !vararg_element {
            self.note_java_nullable_function_value(call, argument, actual, expected);
        }
        self.finalized_selected_argument_binding(
            scope,
            argument,
            parameter,
            vararg_element,
            SelectedArgumentSource {
                declared_type: source_declared_type,
                intersection: source_intersection,
                actual,
            },
        )
    }

    /// Pop the frame [`Self::reopen_call_lambda`] opened for `call` and keep its concrete solutions.
    fn absorb_reopened_call_frame(&mut self, call: ExprId) -> crate::symbol_resolver::GSigBinds {
        let mut solved = crate::symbol_resolver::GSigBinds::default();
        self.absorb_open_call_frame(call, &mut solved);
        solved
    }

    /// Move solutions recorded by [`Self::absorb_reopened_call_frame`] into the selected bindings.
    pub(super) fn apply_reopened_call_solutions(
        &mut self,
        call: ExprId,
        bindings: &mut crate::symbol_resolver::GSigBinds,
    ) -> bool {
        let Some(solved) = self
            .resolved_call_arg_slots
            .get(&call)
            .map(|commitment| commitment.reopened_solutions.clone())
        else {
            return false;
        };
        if solved.is_empty() {
            return false;
        }
        for (formal, solution) in solved {
            bindings.insert(formal, solution);
        }
        true
    }

    pub(super) fn require_value_parameter_defaults<'a>(
        &mut self,
        call: ExprId,
        param_defaults: &'a [bool],
        context_count: usize,
        value_parameter_count: usize,
    ) -> Option<&'a [bool]> {
        let defaults =
            value_parameter_defaults(param_defaults, context_count, value_parameter_count);
        if defaults.is_none() {
            self.report_inconsistent_parameter_defaults(call);
        }
        defaults
    }

    pub(super) fn report_inconsistent_parameter_defaults(&mut self, call: ExprId) {
        self.diags.internal_error(
            self.span(call),
            "selected callable's default-value flags do not match its parameters".to_string(),
        );
    }

    /// Record one selected call's slots and the default flags of the same parameter mapping.
    /// Checked FIR reads this one record. A table whose length is not the slot count is not
    /// recorded.
    #[must_use]
    pub(super) fn commit_selected_argument_slots(
        &mut self,
        call: ExprId,
        slots: Vec<Option<ExprId>>,
        param_defaults: &[bool],
    ) -> bool {
        let Some(declares_default) = declares_default_for_slots(param_defaults, slots.len()) else {
            self.report_inconsistent_parameter_defaults(call);
            return false;
        };
        self.resolved_call_arg_slots.insert(
            call,
            SelectedArgumentCommitment {
                slots,
                declares_default,
                argument_bindings: Vec::new(),
                reopened_solutions: crate::symbol_resolver::GSigBinds::default(),
            },
        );
        true
    }

    /// Check the operands of a selected indexed operator against its declared parameter shape and
    /// return its value-parameter `vararg` index on success.
    pub(super) fn expect_selected_indexed_operator_params(
        &mut self,
        scope: &CheckerScope<'_>,
        selected: &crate::libraries::FunctionInfo,
        params: &[Ty],
        set: bool,
        args: &[ExprId],
        arg_tys: &[Ty],
    ) -> Option<Option<usize>> {
        let vararg = selected
            .call_sig
            .vararg_index
            .and_then(|index| index.checked_sub(selected.context_count));
        let signature = selected.semantic_signature();
        let parameters = IndexedOperatorParameters {
            params,
            vararg,
            signature: Some(&*signature),
            erased: selected.call_sig.erased_params,
        };
        self.expect_indexed_operator_params(scope, parameters, set, args, arg_tys)
            .then_some(vararg)
    }

    pub(super) fn expect_indexed_operator_params(
        &mut self,
        scope: &CheckerScope<'_>,
        parameters: IndexedOperatorParameters<'_>,
        set: bool,
        args: &[ExprId],
        arg_tys: &[Ty],
    ) -> bool {
        let IndexedOperatorParameters {
            params,
            vararg: vararg_index,
            signature,
            erased,
        } = parameters;
        let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg_index, arg_tys.len(), set)
        else {
            return false;
        };
        for (source, parameter) in parameters.into_iter().enumerate() {
            let element = |ty: Ty| match vararg_index == Some(parameter) {
                true => ty.array_read_elem().unwrap_or(ty),
                false => ty,
            };
            let expected = element(params[parameter]);
            let declared = super::platform_value_narrowing::declared_operator_parameter(
                signature,
                params.len(),
                parameter,
            )
            .map_or(expected, element);
            let expectation = ParameterTypeExpectation {
                enhanced: erased.get(parameter).copied().unwrap_or(false),
                ..ParameterTypeExpectation::new(expected, declared)
            };
            let (argument, actual) = (args[source], arg_tys[source]);
            self.expect_call_arg_labeled(scope, expectation, argument, actual, false, None);
        }
        true
    }

    /// Publish every operand of a checked indexed write, including repeated vararg indices and
    /// the trailing value. FIR can consume the winning declaration's mapping directly.
    pub(super) fn commit_indexed_write_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        call: CallArgs<'_>,
        params: &[Ty],
        vararg: Option<usize>,
        defaults: &[bool],
    ) -> bool {
        let Some(parameters) =
            indexed_operator_argument_parameters(params, vararg, call.args.len(), true)
        else {
            return false;
        };
        let mut slots = vec![None; params.len()];
        for (&argument, &parameter) in call.args.iter().zip(&parameters) {
            slots[parameter].get_or_insert(argument);
        }
        let bindings = self.capture_prechecked_argument_bindings(
            scope,
            call.args,
            call.arg_tys,
            &parameters,
            vararg,
            None,
        );
        if !self.commit_selected_argument_slots(call.call, slots, defaults) {
            return false;
        }
        self.resolved_call_arg_slots
            .get_mut(&call.call)
            .expect("indexed argument slots were committed")
            .argument_bindings = bindings;
        true
    }

    /// Commit a selected subscript operator: its value-parameter slots and, for a generic
    /// operator, the type arguments its selection solved (as every other generic call publishes
    /// them). The selected signature's default flags are its full table; the flags used are its
    /// value-parameter suffix, and a missing suffix does not fall back to that full table.
    pub(super) fn commit_indexed_operator_arguments(
        &mut self,
        expression: ExprId,
        selected: &crate::libraries::FunctionInfo,
        bindings: &crate::symbol_resolver::GSigBinds,
        params: &[Ty],
        vararg: Option<usize>,
        indices: &[ExprId],
    ) -> bool {
        let slots = match required_indexed_operator_argument_slots(params, vararg, indices) {
            Ok(slots) => slots,
            Err(message) => {
                self.diags.error(self.span(expression), message.to_string());
                return false;
            }
        };
        let Some(defaults) = value_parameter_defaults(
            &selected.call_sig.param_defaults,
            selected.context_count,
            slots.len(),
        ) else {
            self.report_inconsistent_parameter_defaults(expression);
            return false;
        };
        if let Some(signature) = selected.generic_sig.as_ref() {
            let resolved = signature
                .formals
                .iter()
                .map(|formal| bindings.get(formal.as_str()).copied())
                .collect::<Vec<_>>();
            self.replace_selected_generic_call(expression, signature, &selected.call_sig, resolved);
        } else {
            self.clear_selected_generic_call(expression);
        }
        self.note_java_nullable_indexed(expression, selected, params, vararg, indices, false);
        self.commit_selected_argument_slots(expression, slots, defaults)
    }

    pub(super) fn record_zero_arg_operator_slots(
        &mut self,
        site: Option<IncDecSite>,
        name: &str,
        count: usize,
        param_defaults: &[bool],
        context_count: usize,
    ) -> bool {
        if count == 0 {
            return true;
        }
        let Some(defaults) = value_parameter_defaults(param_defaults, context_count, count) else {
            let span = match site {
                Some(IncDecSite::Expression(expression)) => self.span(expression),
                Some(IncDecSite::Statement(statement)) => {
                    self.file.stmt_spans[statement.0 as usize]
                }
                None => return false,
            };
            self.diags.internal_error(
                span,
                "selected callable's default-value flags do not match its parameters".to_string(),
            );
            return false;
        };
        let slots = vec![None; count];
        match site {
            Some(IncDecSite::Expression(expression)) => {
                self.commit_selected_argument_slots(expression, slots, defaults)
            }
            Some(IncDecSite::Statement(statement)) => {
                self.resolved_stmt_operator_arg_slots.insert(
                    (
                        statement,
                        SyntheticOperatorCall::from_name(name)
                            .expect("zero-argument convention has a synthetic-call key"),
                    ),
                    slots,
                );
                true
            }
            None => true,
        }
    }

    /// Project one declared vararg array onto the representation currently carried by its source
    /// argument. A spread can be probed either as the array expression (`*xs: Array<T>`) or as the
    /// contributed element (`*xs: T`); selection and final checking must accept both without losing
    /// the full `Array<T>` expectation needed to contextually type an array-producing generic call.
    fn vararg_argument_expected(
        &self,
        declared_array: Ty,
        _actual: Ty,
        whole_array_syntax: bool,
        inferred_element: Option<Ty>,
    ) -> Ty {
        let declared_element = declared_array.array_read_elem().unwrap_or(declared_array);
        let element = inferred_element.unwrap_or(declared_element);
        if !whole_array_syntax {
            return element;
        }
        match declared_array.non_null().kind() {
            TyKind::Obj(owner, _) if owner.matches("kotlin/Array") => {
                Ty::obj_args_name(owner, &[element])
            }
            _ => declared_array,
        }
    }
}

/// The value-parameter default flags of one selected signature.
///
/// An empty table is the provider's "no parameter declares a default" fact, including after a
/// context prefix is removed. A non-empty table contributes exactly the suffix after
/// `context_count`, and that suffix must be one flag per value parameter. A slice that does not
/// exist is a miss: callers do not substitute an all-false table or the unsliced flags.
fn value_parameter_defaults(
    param_defaults: &[bool],
    context_count: usize,
    value_parameter_count: usize,
) -> Option<&[bool]> {
    if param_defaults.is_empty() {
        return Some(param_defaults);
    }
    let declared = param_defaults.get(context_count..)?;
    (declared.len() == value_parameter_count).then_some(declared)
}

/// An empty table means no parameter declares a default. Any other table is one flag per slot.
fn declares_default_for_slots(param_defaults: &[bool], slot_count: usize) -> Option<Vec<bool>> {
    if param_defaults.is_empty() {
        Some(vec![false; slot_count])
    } else if param_defaults.len() == slot_count {
        Some(param_defaults.to_vec())
    } else {
        None
    }
}

/// Map the written operands of an indexed operator to its declared value-parameter slots.
///
/// Indexed syntax is the one Kotlin call form where positional operands may surround a vararg:
/// `a[i, j] = value` calls `set(vararg indices, value)`. Ordinary call mapping deliberately cannot
/// admit that shape, because positional arguments after a vararg are otherwise forbidden. Keeping
/// this mapping explicit lets selection, checking, and lowering agree without weakening normal calls.
pub(super) fn indexed_operator_argument_parameters(
    params: &[Ty],
    vararg_index: Option<usize>,
    argument_count: usize,
    set: bool,
) -> Option<Vec<usize>> {
    let Some(vararg) = vararg_index else {
        if argument_count > params.len() {
            return None;
        }
        if !set {
            return Some((0..argument_count).collect());
        }
        let index_count = argument_count.checked_sub(1)?;
        if index_count >= params.len() {
            return None;
        }
        let mut parameters = (0..index_count).collect::<Vec<_>>();
        parameters.push(params.len() - 1);
        return Some(parameters);
    };
    let trailing = usize::from(set);
    if params.len() != vararg + 1 + trailing {
        return None;
    }
    let packed = argument_count.checked_sub(vararg + trailing)?;
    let mut parameters = Vec::with_capacity(argument_count);
    parameters.extend(0..vararg);
    parameters.extend(std::iter::repeat_n(vararg, packed));
    if set {
        parameters.push(params.len() - 1);
    }
    Some(parameters)
}

pub(super) fn indexed_operator_argument_slots(
    params: &[Ty],
    vararg_index: Option<usize>,
    arguments: &[ExprId],
    set: bool,
) -> Option<Vec<Option<ExprId>>> {
    let parameters =
        indexed_operator_argument_parameters(params, vararg_index, arguments.len(), set)?;
    let mut slots = vec![None; params.len()];
    for (&argument, parameter) in arguments.iter().zip(parameters) {
        if slots[parameter].is_none() {
            slots[parameter] = Some(argument);
        }
    }
    Some(slots)
}

fn required_indexed_operator_argument_slots(
    params: &[Ty],
    vararg_index: Option<usize>,
    arguments: &[ExprId],
) -> Result<Vec<Option<ExprId>>, &'static str> {
    indexed_operator_argument_slots(params, vararg_index, arguments, false)
        .ok_or(SELECTED_INDEXED_ARGUMENT_MISMATCH)
}

struct NonVarargExpectation<'a, 'scope> {
    scope: &'a CheckerScope<'scope>,
    call_sig: &'a CallSig,
    call: ExprId,
    callee: CalleeDeclaration<'a>,
    argument: ExprId,
    parameter: usize,
    vararg_element: bool,
    expected: Ty,
    declared: Ty,
    callback_declaration: Option<Ty>,
    actual: Ty,
    parameter_is_inferred: bool,
    has_receiver: bool,
    implicit_lambda_label: Option<&'a str>,
    source_declared_type: Option<Ty>,
    source_intersection: Option<super::intersection_inference::InferredIntersection>,
}

impl Checker<'_> {
    /// Commit a call argument that adapts to a selected SAM interface, returning `true` when
    /// SAM commitment handled the argument completely.
    pub(super) fn commit_selected_sam_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
        actual: Ty,
        sam: crate::symbol_resolver::SamSignature,
        implicit_lambda_label: Option<&str>,
    ) -> bool {
        self.record_java_variable_result_lambda(argument, sam.java_result_variable_enhanced);
        let sam_function = Ty::fun_with_shape(
            sam.params.clone(),
            sam.ret,
            sam.context_count,
            sam.has_receiver,
            sam.suspend,
        );
        if self.callable_reference_types.get(&argument).copied() == Some(sam_function) {
            if let Some(conversion) = self.sam_conversion_record(scope, argument, actual, sam) {
                self.resolved_sam_conversions.insert(argument, conversion);
            }
            return true;
        }
        if self.callable_reference_adapts_to(scope, argument, sam_function) {
            let recorded = self.sam_conversion_record(scope, argument, actual, sam);
            self.expr_expected(scope, argument, sam_function);
            if let Some(recorded) = recorded {
                self.resolved_sam_conversions.insert(argument, recorded);
            }
            return true;
        }
        let function = self
            .expression_function_type_for_sam(
                scope,
                argument,
                actual.non_null(),
                sam.params.len(),
                sam.suspend,
            )
            .unwrap_or(actual.non_null());
        if matches!(self.file.expr(argument), Expr::Lambda { .. }) {
            if self.report_written_lambda_parameter_mismatch(scope, argument, sam_function) {
                return true;
            }
            // Recheck the body if it has not been bound to the selected SAM inputs.
            let parameters = sam.argument_parameters();
            let checked = self.expr_types[argument.0 as usize].non_null();
            let has_selected_inputs = matches!(checked.kind(), TyKind::Fun(signature)
                if signature.params == parameters
                    && signature.context_count == sam.context_count
                    && signature.has_receiver == sam.has_receiver
                    && signature.suspend == sam.suspend);
            let accepts_shape = matches!(sam_function.kind(), TyKind::Fun(signature)
                if self.contextual_lambda_accepts_function_shape(argument, signature));
            if !has_selected_inputs && accepts_shape {
                self.check_lambda_with_sam_signature_labeled(
                    scope,
                    argument,
                    &sam,
                    implicit_lambda_label,
                );
                if let Some(conversion) = self.sam_conversion_record(scope, argument, actual, sam) {
                    self.resolved_sam_conversions.insert(argument, conversion);
                }
                return true;
            }
            let return_matches = function.fun_ret().is_some_and(|actual_return| {
                crate::symbol_resolver::sam_return_matches(
                    &self.fed_source(),
                    sam.ret,
                    actual_return,
                    true,
                )
            });
            if return_matches {
                if let Some(conversion) = self.sam_conversion_record(scope, argument, actual, sam) {
                    self.resolved_sam_conversions.insert(argument, conversion);
                }
                return true;
            }
            if self.report_open_sam_lambda_result_mismatch(scope, argument, function, &sam) {
                return true;
            }
        } else if (!actual.is_nullable() || expected.admits_null())
            && self.function_value_fits_selected_sam(argument, function, sam_function)
            && !self.sam_argument_already_implements(argument, actual, expected)
        {
            if let Some(conversion) = self.sam_conversion_record(scope, argument, actual, sam) {
                self.resolved_sam_conversions.insert(argument, conversion);
            }
            return true;
        }
        false
    }
}

fn callback_declaration_at(
    file: &crate::ast::File,
    callback_declarations: Option<(&[Ty], &[usize])>,
    argument: ExprId,
    parameter: usize,
    vararg_element: bool,
) -> Option<Ty> {
    callback_declarations
        .filter(|_| matches!(file.expr(argument), Expr::Lambda { .. }))
        .and_then(|(declarations, indices)| {
            let ty = *declarations.get(*indices.get(parameter)?)?;
            Some(if vararg_element {
                ty.array_read_elem().unwrap_or(ty)
            } else {
                ty
            })
        })
}

/// Substitute only call `site`'s own inference variables using `solutions`, leaving outer
/// declarations' formals and other calls' variables untouched.
fn substitute_site_variables(
    ty: Ty,
    site: crate::types::CallSiteIdentity,
    solutions: &crate::symbol_resolver::GSigBinds,
) -> Ty {
    crate::types::ty_map_symbols(ty, &|symbol, bound| match symbol.kind() {
        crate::types::TyKind::Var(name, _) => match crate::types::call_site_variable(name) {
            Some(variable) if variable.site == site => solutions
                .get(variable.formal)
                .copied()
                .unwrap_or_else(|| symbol.with_symbol_bound(bound)),
            _ => symbol.with_symbol_bound(bound),
        },
        _ => symbol.with_symbol_bound(bound),
    })
}

#[cfg(test)]
mod tests {
    use super::{
        required_indexed_operator_argument_slots, value_parameter_defaults,
        SelectedArgumentBinding, Ty,
    };
    use crate::ast::ExprId;

    #[test]
    fn a_short_default_table_is_not_reread_as_value_parameter_flags() {
        assert_eq!(value_parameter_defaults(&[], 0, 3), Some(&[][..]));
        assert_eq!(value_parameter_defaults(&[], 1, 2), Some(&[][..]));
        assert!(value_parameter_defaults(&[true, false], 3, 2).is_none());
        assert!(value_parameter_defaults(&[true], 0, 2).is_none());
        assert_eq!(
            value_parameter_defaults(&[false, true], 1, 1),
            Some(&[true][..])
        );
    }

    #[test]
    fn an_impossible_indexed_shape_fails_with_the_commitment_diagnostic() {
        assert_eq!(
            required_indexed_operator_argument_slots(&[Ty::Int], None, &[ExprId(1), ExprId(2)],),
            Err("selected indexed operator's arguments do not match its parameters")
        );
    }

    #[test]
    fn only_a_lexical_occurrence_replaces_the_committed_argument_type() {
        let declared = Ty::ty_param("owner:T", Ty::nullable(Ty::obj("kotlin/Any")));
        let occurrence = Ty::ty_param("owner:T", Ty::obj("kotlin/Any"));
        let binding = |source_declared_type| SelectedArgumentBinding {
            argument: ExprId(1),
            parameter: 0,
            vararg_element: false,
            source_declared_type,
            source_provenance: Default::default(),
            source_intersection: None,
        };

        assert_eq!(
            binding(Some(occurrence)).reified_occurrence(declared),
            occurrence
        );
        assert_eq!(binding(None).reified_occurrence(declared), declared);
    }
}
