//! The Kotlin `invoke` convention: `receiver(args)` resolved as a call to `operator fun invoke`.
//!
//! One entry point answers every spelling — a function-value receiver, a member `operator fun
//! invoke`, a member EXTENSION one reached through an implicit dispatch receiver, and a companion's
//! factory `invoke` — so a caller never has to know which of them answered. Lambda shaping for the
//! companion spelling lives here too, because it reads the same overload family the selection does.
//!
//! Every one of these paths takes the call's EXPECTED type as a constraint. A formal that appears
//! only in a lambda's parameter, or in no parameter at all, has no other source, and the expectation
//! must reach the selection BEFORE the lambda body is typed or the body resolves against nothing. A
//! safe call lifts one nullable layer first: `a?.invoke(…)` has type `R?` where `R` is the invoke's
//! own result, so an expected `R?` constrains `R`.

use super::classifier_associated::CalleeProperty;
use super::*;
use crate::types::TyKind;

/// One property read and the exact `invoke` declaration selected for its value before contextual
/// lambda checking. The call keeps this object until commitment, so completed lambda types cannot
/// reopen the overload family and replace the declaration that supplied their expectations.
/// Source arguments of an `invoke`, with the types known before postponed lambdas are checked.
#[derive(Clone, Copy)]
pub(super) struct InvokeArguments<'a> {
    pub(super) expressions: &'a [ExprId],
    pub(super) partial_types: &'a [Option<Ty>],
}

/// The receiver expression an `invoke` plan records, and the type that plan selected it at.
/// Whether `receiver` declares a member `invoke`. A property call whose value has none is not
/// an unresolved `invoke`: the body checker reports that the property cannot be called.
pub(super) fn receiver_declares_invoke_function(
    resolver: &crate::symbol_resolver::SymbolResolver<'_>,
    receiver: Ty,
) -> bool {
    !resolver
        .receiver_callables(receiver, "invoke")
        .functions()
        .is_empty()
}

pub(super) struct InvokeReceiver {
    pub(super) expression: ExprId,
    pub(super) ty: Ty,
}

pub(super) struct PropertyInvokePlan {
    pub(super) property: PropertyReadSelection,
    pub(super) invoke: SelectedInvokePlan,
}

pub(super) struct SelectedInvokePlan {
    target: SelectedInvokeTarget,
    /// Declaration parameter for each source argument, after named/default/trailing-lambda mapping.
    argument_parameters: Vec<usize>,
    /// Exact permission for each source argument, from the selected declaration and its mapping.
    /// A missing modifier remains unknown rather than granting a non-local return.
    argument_inlining: Vec<Option<bool>>,
    pub(super) lambda_shape: crate::symbol_resolver::LambdaCallShape,
}

enum SelectedInvokeTarget {
    Callable {
        declaration: Box<crate::libraries::FunctionInfo>,
        /// `None` selects a member; `Some` is the semantic receiver of a top-level extension.
        extension_receiver: Option<Ty>,
    },
    MemberExtension(Box<MemberExtensionFunctionShape>),
}

struct SelectedInvokePlanRequest<'a> {
    call: ExprId,
    args: &'a [ExprId],
    partial: &'a [Option<Ty>],
    receiver_ty: Ty,
    extension_receiver: Option<Ty>,
    result_constraint: CallResultConstraint,
    declaration: crate::libraries::FunctionInfo,
}

impl SelectedInvokePlan {
    /// Exact permission attached to the mapped selected parameter. Missing modifier metadata stays
    /// unknown: an inline call never turns absence into the permissive `None` modifier.
    pub(super) fn inlines_argument(&self, argument: usize) -> Option<bool> {
        self.argument_inlining.get(argument).copied().flatten()
    }
}

impl Checker<'_> {
    pub(super) fn record_implicit_callable_property_read(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        name: &str,
        receiver: ImplicitReceiver,
    ) -> Result<Option<Ty>, ()> {
        if let Some(binding) = self.lookup(scope, name) {
            if let ReceiverFnValueOrigin::DispatchProperty {
                owner,
                receiver_identity,
                enum_entry_property: Some(property),
                ..
            } = binding.origin
            {
                if receiver_identity == receiver.identity {
                    if !self.value_type_claims_call(scope, binding.ty) {
                        return Ok(None);
                    }
                    if !self.publish_enum_entry_property_read(
                        scope,
                        expression,
                        owner,
                        property,
                        receiver_identity,
                    ) {
                        self.diags.internal_error(
                            self.span(expression),
                            "selected enum-entry property has no declaring receiver",
                        );
                        return Err(());
                    }
                    return Ok(Some(self.set(expression, binding.ty)));
                }
            }
        }
        let selection = match self.implicit_callable_property(scope, receiver.ty, name) {
            Ok(Some(selection)) => selection,
            Ok(None) => return Ok(None),
            Err(ambiguity) => {
                self.report_property_read_ambiguity(self.span(expression), name, ambiguity);
                return Err(());
            }
        };
        let ty = self.record_property_read(scope, Some(expression), selection);
        self.set(expression, ty);
        self.mark_implicit_receiver_selection(expression, receiver);
        Ok(Some(ty))
    }

    /// The property a bare call `name(...)` reads on `receiver` and then invokes: one whose value
    /// claims the call, a function type or a value with an `invoke` operator. A property whose
    /// value cannot be called contributes no candidate. An ambiguous read is an error at this
    /// receiver, never a reason to look at a farther one.
    pub(super) fn implicit_callable_property(
        &self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
    ) -> Result<Option<PropertyReadSelection>, PropertyReadAmbiguity> {
        let Some(selection) = self.invoke_callee_property_read(scope, receiver, name)? else {
            return Ok(None);
        };
        Ok(self
            .value_type_claims_call(scope, selection.ty())
            .then_some(selection))
    }

    /// Whether a receiver nearer than the dispatch receiver `owner` has a property `name` whose
    /// value claims a call: that receiver's level outranks the dispatch property's.
    pub(super) fn nearer_receiver_property_claims_call(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        owner: (usize, usize),
    ) -> bool {
        self.implicit_receivers(scope)
            .into_iter()
            .take_while(|receiver| receiver.identity != owner)
            .any(|receiver| {
                !matches!(
                    self.implicit_callable_property(scope, receiver.ty, name),
                    Ok(None)
                )
            })
    }

    pub(super) fn invoke_operator_candidates(
        &self,
        receiver_ty: Ty,
    ) -> Vec<crate::libraries::FunctionInfo> {
        let value_class = self.ty_is_value_class(receiver_ty) && !receiver_ty.is_nullable();
        // `override fun invoke` inherits the operator convention from the function supertype
        // even when the source omits `operator`; hierarchy normalization records that fact.
        // A same-owner `invoke` that is not that override, and is not itself `operator`, is
        // not a candidate. An inherited `FunctionN.invoke` stays out too, or the call would
        // box and dispatch through the interface.
        let own_function_implementation = value_class
            && !self
                .stable_classifier_callable_signatures(receiver_ty)
                .is_empty();
        self.resolver()
            .resolve_symbol(
                crate::symbol_resolver::SymRecv::Value(receiver_ty),
                CALLABLE_INVOKE_OPERATOR,
                &[],
                &[],
            )
            .map(crate::symbol_resolver::Symbol::overloads)
            .unwrap_or_default()
            .into_iter()
            .filter(|candidate| {
                candidate.flags.operator
                    && (!own_function_implementation || candidate.receiver_rank == 0)
            })
            .collect()
    }

    /// The function types a value of `nominal` type can be invoked as: the function supertypes of
    /// its classifier, and for a type parameter those of every bound, followed through bounds that
    /// are themselves type parameters (`T : (Int) -> Int` and `<U : (Int) -> Int, T : U>` both make
    /// a `T` value callable exactly like a `(Int) -> Int` one). These are the callable views of a
    /// non-null value: whether the value itself may be null is [`Self::invoke_receiver_admits_null`].
    pub(super) fn nominal_function_types(&self, scope: &CheckerScope<'_>, nominal: Ty) -> Vec<Ty> {
        let mut functions = self.stable_classifier_callable_signatures(nominal);
        let mut visited = crate::fx_hash::HashSet::default();
        self.collect_bound_function_types(scope, nominal.non_null(), &mut visited, &mut functions);
        functions
    }

    fn collect_bound_function_types(
        &self,
        scope: &CheckerScope<'_>,
        parameter: Ty,
        visited: &mut crate::fx_hash::HashSet<&'static str>,
        functions: &mut Vec<Ty>,
    ) {
        let Some(name) = parameter.ty_param_name() else {
            return;
        };
        if !visited.insert(name) {
            return;
        }
        for bound in parameter
            .ty_param_bound()
            .into_iter()
            .chain(self.semantic_tparam_extra_bounds(scope, parameter))
        {
            let bound = bound.non_null();
            let callable_bounds = match bound.kind() {
                TyKind::Fun(_) => vec![bound],
                TyKind::TyParam(..) | TyKind::Var(..) => {
                    self.collect_bound_function_types(scope, bound, visited, functions);
                    Vec::new()
                }
                _ => self.stable_classifier_callable_signatures(bound),
            };
            for callable in callable_bounds {
                if !functions.contains(&callable) {
                    functions.push(callable);
                }
            }
        }
    }

    /// The function type an invoked value is called as, if it is called as a function value at all.
    /// A value of a classifier type that implements a function type (`class F : (Int) -> Int`) is
    /// not: its `invoke` member, declared or inherited, is the call target, as in kotlinc, which
    /// calls `F.invoke` rather than `Function1.invoke`. The builtin function classifiers
    /// (`KFunction0`, `KSuspendFunction1`) are function types of a reflective kind, so a value of
    /// one is still invoked as its function type.
    fn is_nominal_callable_object(ty: Ty) -> bool {
        matches!(
            ty.non_null().kind(),
            TyKind::Obj(classifier, _)
                if crate::libraries::function_classifiers::classifier(classifier).is_none()
        )
    }

    pub(super) fn invoke_function_view(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        receiver_ty: Ty,
    ) -> Option<Ty> {
        if Self::is_nominal_callable_object(receiver_ty) {
            // Only a callable reference carries an exact function shape beside its nominal
            // reflection type; any other classifier value is invoked through its member.
            return self
                .callable_reference_types
                .get(&receiver)
                .or_else(|| self.read_callable_reference_types.get(&receiver))
                .copied();
        }
        // This is the callable signature selected for invocation, not the receiver's nullability.
        // `record_invoke` checks the separately narrowed receiver value immediately afterwards, so
        // a nullable value still errors while a stable property proved non-null remains callable.
        self.expression_function_type(scope, receiver, receiver_ty)
            .map(Ty::non_null)
    }

    /// Whether invoking a type-parameter value selects a function constituent other than the one its
    /// first bound (followed through bounds that are type parameters) already denotes. The value is
    /// then viewed as that constituent, as a member declared only on a later bound is
    /// (`where T : Base, T : (Int) -> Int` invokes `t` as its `(Int) -> Int` bound).
    fn invoke_projects_type_parameter(&self, receiver: Ty, function: Ty) -> bool {
        let mut first_bound = receiver.non_null();
        let mut visited = crate::fx_hash::HashSet::default();
        while let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = first_bound.kind() {
            if !visited.insert(name) {
                return false;
            }
            first_bound = bound.non_null();
        }
        !visited.is_empty() && first_bound != function
    }

    /// The flow type of an invoked property value. A property read keeps its declared type as the
    /// receiver, so a smart cast reaches the nullability check here: a proof on its access path
    /// (`if (func != null) func()`), or the narrowing shadow a class-body property's lexical
    /// binding carries for this very dispatch receiver (`func = {}; func()` in `init`), as a bare
    /// read of the same property sees it.
    fn invoke_receiver_flow_ty(&self, scope: &CheckerScope<'_>, receiver: ExprId, ty: Ty) -> Ty {
        if let (Expr::Name(name), Some(identity)) = (
            self.file.expr(receiver),
            self.implicit_receiver_identities.get(&receiver),
        ) {
            if let Some(local) = self.lookup(scope, name) {
                if let ReceiverFnValueOrigin::DispatchProperty {
                    receiver_identity,
                    declared_ty,
                    ..
                } = local.origin
                {
                    if receiver_identity == *identity && local.ty != declared_ty {
                        return local.ty;
                    }
                }
            }
        }
        self.path_narrowed_read_ty(scope, receiver, receiver, ty)
    }

    /// Whether a value of type `ty` may be null, so the invoke convention cannot be applied to it
    /// directly: a nullable type, or a type parameter whose every bound admits null, followed
    /// through bounds that are type parameters (`<U : (() -> Unit)?, T : U>`). A flexible platform
    /// type stays callable, as kotlinc allows.
    pub(super) fn invoke_receiver_admits_null(&self, scope: &CheckerScope<'_>, ty: Ty) -> bool {
        self.receiver_admits_null_through_bounds(scope, ty, &mut crate::fx_hash::HashSet::default())
    }

    fn receiver_admits_null_through_bounds(
        &self,
        scope: &CheckerScope<'_>,
        ty: Ty,
        visited: &mut crate::fx_hash::HashSet<&'static str>,
    ) -> bool {
        match ty.kind() {
            TyKind::Nullable(_) | TyKind::Null => true,
            TyKind::TyParam(name, bound) | TyKind::Var(name, bound) => {
                visited.insert(name.as_str())
                    && std::iter::once(bound)
                        .chain(self.semantic_tparam_extra_bounds(scope, ty))
                        .all(|bound| {
                            self.receiver_admits_null_through_bounds(scope, bound, visited)
                        })
            }
            _ => false,
        }
    }

    /// Argument types for `receiver(args)` — the invoke-operator convention. A lambda argument is
    /// CONTEXTUAL: `b { it + 1 }` on a `class Box { operator fun invoke(f: (Int) -> Int) }` types `it`
    /// from the operator's parameter. Typing the arguments with no expectation left `it` as the erased
    /// upper bound and reported "operator cannot be applied to 'Any' and 'Int'" before the operator was
    /// ever consulted, so the expectation has to be supplied here, not after selection. A FUNCTION-VALUE
    /// receiver supplies its own parameters the same way — it goes through the identical convention.
    /// Only the arity-free lookup is available: this runs BEFORE the arguments are typed, so there are
    /// no argument types yet to select an overload with.
    pub(super) fn object_invoke_operator_parameter_shape(
        &self,
        receiver_ty: Ty,
        arity: usize,
    ) -> Option<Vec<Ty>> {
        let source = self.fed_source();
        let mut parameter_shapes = Vec::new();
        for shape in crate::symbol_resolver::members_in_hierarchy(
            &source,
            receiver_ty,
            CALLABLE_INVOKE_OPERATOR,
        )
        .functions()
        .iter()
        .filter(|function| function.flags.operator)
        .filter_map(|function| {
            function
                .semantic_params()
                .get(function.context_count..)
                .filter(|parameters| parameters.len() == arity)
                .map(|parameters| parameters.to_vec())
        }) {
            if !parameter_shapes.contains(&shape) {
                parameter_shapes.push(shape);
            }
        }
        match parameter_shapes.as_slice() {
            [parameters] => Some(parameters.clone()),
            _ => None,
        }
    }

    pub(super) fn invoke_operator_arg_tys(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        receiver_ty: Ty,
        args: &[ExprId],
    ) -> Vec<Ty> {
        let receiver_ty = self.declared_function_semantic_type(receiver_ty);
        // A callable OBJECT's generic `invoke` parameter must be shaped from the semantic candidate,
        // not from the receiver's erased method signature. In particular `invoke<T>(() -> T): T`
        // keeps `T` postponed while the lambda body is checked: `{ return value }` then has result
        // `Nothing`, making the selected call itself diverge. Erasing the expectation to `() -> Any`
        // before checking the lambda both loses that inference and produces a false missing-return
        // diagnostic in the enclosing function.
        if !receiver_ty.non_null().is_fun()
            && args
                .iter()
                .any(|argument| matches!(self.file.expr(*argument), Expr::Lambda { .. }))
        {
            return self
                .provider_member_lambda_arg_kinds(
                    scope,
                    call,
                    ProviderMemberFamily {
                        result_constraint: CallResultConstraint::None,
                        receiver: receiver_ty,
                        members: self
                            .resolver()
                            .member_overloads(receiver_ty, CALLABLE_INVOKE_OPERATOR),
                    },
                    CALLABLE_INVOKE_OPERATOR,
                    args,
                    &[],
                )
                .iter()
                .map(CallArgKind::ty)
                .collect();
        }
        let params = match receiver_ty.kind() {
            TyKind::Fun(signature) if signature.has_receiver => {
                // An extension-function value has two source invocation forms. `block(value)`
                // supplies the receiver as its first explicit argument, while `block()` inside a
                // matching receiver scope obtains it implicitly. Prefer the complete explicit
                // shape when its arity matches; otherwise remove the receiver only after proving
                // that the scope supplies it. The former is what lets `block(factory())`
                // contextually infer `factory()` from the receiver type.
                (signature.params.len() == args.len())
                    .then(|| signature.params.clone())
                    .or_else(|| {
                        Self::receiver_function_parts(signature).and_then(|parts| {
                            self.receiver_function_implicit_receiver(
                                scope,
                                parts.receiver,
                                parts.values.len(),
                                args.len(),
                            )
                            .map(|_| parts.values.to_vec())
                        })
                    })
            }
            TyKind::Fun(signature) => Some(signature.params.clone()),
            _ => self.object_invoke_operator_parameter_shape(receiver_ty, args.len()),
        }
        .filter(|params| params.len() == args.len());
        let Some(params) = params else {
            return self.arg_tys(scope, args);
        };
        args.iter()
            .zip(params)
            .map(|(&a, param)| self.expr_result(scope, a, Some(param), true))
            .collect()
    }

    /// Select the property and its value's invoke operator once, while non-contextual arguments are
    /// already typed and lambda slots are still postponed. Only an exact overload produces a plan;
    /// ambiguity or incomplete declaration facts remain non-permissive and are diagnosed by the
    /// ordinary final call path.
    pub(super) fn plan_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        receiver: Ty,
        name: &str,
        arguments: InvokeArguments<'_>,
        result_constraint: CallResultConstraint,
    ) -> Option<PropertyInvokePlan> {
        let InvokeArguments {
            expressions: args,
            partial_types: partial,
        } = arguments;
        if !args
            .iter()
            .any(|argument| matches!(self.file.expr(*argument), Expr::Lambda { .. }))
        {
            return None;
        }
        let property = self
            .invoke_callee_property_read(scope, receiver, name)
            .ok()??;
        let value = self.declared_function_semantic_type(property.ty());
        if value.non_null().is_fun() {
            return None;
        }
        let invoke =
            self.plan_selected_invoke(scope, call, args, partial, value, result_constraint)?;
        Some(PropertyInvokePlan { property, invoke })
    }

    fn plan_selected_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        args: &[ExprId],
        partial: &[Option<Ty>],
        receiver_ty: Ty,
        result_constraint: CallResultConstraint,
    ) -> Option<SelectedInvokePlan> {
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        let provisional = args
            .iter()
            .copied()
            .zip(partial.iter().copied())
            .map(|(argument, ty)| {
                ty.unwrap_or_else(|| self.invoke_plan_argument_probe(scope, argument))
            })
            .collect::<Vec<_>>();
        let candidates = self.invoke_operator_candidates(receiver_ty);
        let members = candidates
            .iter()
            .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
            .cloned()
            .collect::<Vec<_>>();
        if let Some(selection) = self.select_callable_candidate(
            scope,
            CallArgs {
                call,
                args,
                arg_tys: &provisional,
            },
            &explicit_type_args,
            None,
            result_constraint,
            members.clone(),
        ) {
            return match selection {
                CallableCandidateSelection::Selected(selected) => self.selected_invoke_plan(
                    scope,
                    SelectedInvokePlanRequest {
                        call,
                        args,
                        partial,
                        receiver_ty,
                        extension_receiver: None,
                        result_constraint,
                        declaration: members.get(selected.candidate_index?)?.clone(),
                    },
                ),
                CallableCandidateSelection::MissingContext(_)
                | CallableCandidateSelection::Ambiguous(..) => None,
            };
        }

        let partial_provisional = provisional.iter().copied().map(Some).collect::<Vec<_>>();
        let mut member_extensions = self
            .member_extension_function_shapes(scope, receiver_ty, CALLABLE_INVOKE_OPERATOR)
            .into_iter()
            .filter(|shape| shape.is_operator)
            .filter_map(|shape| {
                let instantiated = self.instantiate_member_extension_constrained(
                    scope,
                    &shape,
                    MemberExtensionCall {
                        extension_receiver: receiver_ty,
                        name: CALLABLE_INVOKE_OPERATOR,
                        args,
                        partial_arg_tys: &partial_provisional,
                        arg_names: self.file.call_arg_names.get(&call.0).map(Vec::as_slice),
                        explicit_type_args: &explicit_type_args,
                        trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
                    },
                    result_constraint,
                )?;
                Some((shape, instantiated))
            })
            .collect::<Vec<_>>();
        if !member_extensions.is_empty() {
            super::member_extension_instantiation::ResultPreference::retain_preferred(
                &mut member_extensions,
                |candidate| candidate.1.result_preference,
            );
            let mut maximal = member_extension_selection::maximal_member_extensions(
                self,
                &member_extensions,
                |candidate| candidate.0.priority,
            );
            let best = maximal
                .iter()
                .map(|index| member_extensions[*index].1.score)
                .max()
                .unwrap_or_default();
            maximal.retain(|index| member_extensions[*index].1.score == best);
            let [selected] = maximal.as_slice() else {
                return None;
            };
            let (shape, instantiated) = member_extensions.swap_remove(*selected);
            return self.selected_member_extension_invoke_plan(args, shape, instantiated);
        }

        let extensions = candidates
            .into_iter()
            .filter(crate::libraries::FunctionInfo::is_extension)
            .collect::<Vec<_>>();
        let selected = self
            .select_callable_candidate(
                scope,
                CallArgs {
                    call,
                    args,
                    arg_tys: &provisional,
                },
                &explicit_type_args,
                Some(receiver_ty),
                result_constraint,
                extensions.clone(),
            )?
            .available()?;
        self.selected_invoke_plan(
            scope,
            SelectedInvokePlanRequest {
                call,
                args,
                partial,
                receiver_ty,
                extension_receiver: Some(receiver_ty),
                result_constraint,
                declaration: extensions.get(selected.candidate_index?)?.clone(),
            },
        )
    }

    fn selected_member_extension_invoke_plan(
        &self,
        args: &[ExprId],
        shape: MemberExtensionFunctionShape,
        instantiated: InstantiatedMemberExtension,
    ) -> Option<SelectedInvokePlan> {
        let mut mapped = vec![None; args.len()];
        for &(parameter, source) in &instantiated.argument_parameters {
            *mapped.get_mut(source)? = Some(parameter);
        }
        let argument_parameters = mapped.into_iter().collect::<Option<Vec<_>>>()?;
        let inline = InlineKind::from_flags(
            shape.function.signature.is_inline(),
            shape.function.signature.requires_splice(),
        );
        let argument_inlining = argument_parameters
            .iter()
            .map(|&parameter| {
                if !inline.can_inline() {
                    Some(false)
                } else {
                    instantiated
                        .call_sig
                        .inline_modifiers
                        .get(parameter)
                        .map(|modifier| modifier.runs_in_caller_frame())
                }
            })
            .collect::<Vec<_>>();
        let argument_types = argument_parameters
            .iter()
            .map(|&parameter| instantiated.visible_params.get(parameter).copied())
            .collect::<Option<Vec<_>>>()?;
        let mut param_types = vec![Vec::new(); args.len()];
        let mut expected_types = vec![None; args.len()];
        let mut receivers = vec![None; args.len()];
        let mut context_counts = vec![0; args.len()];
        for (source, (&parameter, &expected)) in
            argument_parameters.iter().zip(&argument_types).enumerate()
        {
            let TyKind::Fun(signature) = expected.non_null().kind() else {
                continue;
            };
            param_types[source] = signature.params.clone();
            expected_types[source] = Some(expected);
            context_counts[source] = signature.context_count;
            if instantiated
                .call_sig
                .lambda_receiver_params
                .get(parameter)
                .copied()
                .unwrap_or(false)
            {
                receivers[source] = signature.params.get(signature.context_count).copied();
            }
        }
        let boxes_captures = argument_parameters
            .iter()
            .map(|&parameter| {
                instantiated
                    .call_sig
                    .inline_modifiers
                    .get(parameter)
                    .map(|modifier| modifier.boxes_captures())
            })
            .collect::<Vec<_>>();
        Some(SelectedInvokePlan {
            target: SelectedInvokeTarget::MemberExtension(Box::new(shape)),
            argument_parameters,
            argument_inlining,
            lambda_shape: crate::symbol_resolver::LambdaCallShape {
                argument_parameters: argument_types,
                param_types: Some(param_types),
                expected_types: expected_types
                    .iter()
                    .any(Option::is_some)
                    .then_some(expected_types),
                receivers: receivers.iter().any(Option::is_some).then_some(receivers),
                context_counts: context_counts
                    .iter()
                    .any(|count| *count > 0)
                    .then_some(context_counts),
                boxes_captures: Some(boxes_captures),
                inline: inline.can_inline(),
                ..crate::symbol_resolver::LambdaCallShape::default()
            },
        })
    }

    /// Declaration-site lambda parameter annotations are candidate evidence before the body is
    /// checked. Keep the result postponed while exposing only those written inputs; an unannotated
    /// slot remains `Error` and cannot manufacture an overload preference.
    fn invoke_plan_argument_probe(&mut self, scope: &CheckerScope<'_>, argument: ExprId) -> Ty {
        let Some(declared) = self.file.lambda_param_types.get(&argument.0).cloned() else {
            return Ty::Error;
        };
        if declared.is_empty() || declared.iter().any(Option::is_none) {
            return Ty::Error;
        }
        let parameters = declared
            .into_iter()
            .flatten()
            .map(|reference| self.type_ref_ty(scope, &reference))
            .collect::<Vec<_>>();
        Ty::fun(parameters, Ty::Error)
    }

    fn selected_invoke_plan(
        &mut self,
        scope: &CheckerScope<'_>,
        request: SelectedInvokePlanRequest<'_>,
    ) -> Option<SelectedInvokePlan> {
        let SelectedInvokePlanRequest {
            call,
            args,
            partial,
            receiver_ty,
            extension_receiver,
            result_constraint,
            declaration,
        } = request;
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let contextual = self.contextual_call_shape(
            scope,
            &declaration.semantic_params(),
            &declaration.call_sig,
            declaration.context_count,
            argument_names,
        )?;
        let visible_parameters = call_argument_parameter_indices(
            args.len(),
            contextual.params.len(),
            argument_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            &contextual.call_sig,
        )?;
        let argument_parameters = visible_parameters
            .into_iter()
            .map(|parameter| contextual.parameter_indices[parameter])
            .collect::<Vec<_>>();
        let whole_arrays =
            named_whole_array_varargs(&argument_parameters, argument_names, &declaration.call_sig);
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        let lambda_shape = self.lambda_shape_for_overload(
            &declaration,
            extension_receiver,
            (args, partial),
            (&argument_parameters, &whole_arrays),
            &explicit_type_args,
            result_constraint,
        )?;
        crate::trace_compiler!(
            "resolve",
            "planned property invoke call={call:?} receiver={receiver_ty:?} owner={} descriptor={} argument_parameters={argument_parameters:?}",
            declaration.callable.owner,
            declaration.callable.descriptor,
        );
        let argument_inlining = argument_parameters
            .iter()
            .map(|&parameter| {
                if !declaration.flags.inline.can_inline() {
                    Some(false)
                } else {
                    declaration
                        .call_sig
                        .inline_modifiers
                        .get(parameter)
                        .map(|modifier| modifier.runs_in_caller_frame())
                }
            })
            .collect();
        Some(SelectedInvokePlan {
            target: SelectedInvokeTarget::Callable {
                declaration: Box::new(declaration),
                extension_receiver,
            },
            argument_parameters,
            argument_inlining,
            lambda_shape,
        })
    }

    /// Complete generic bindings and record the target chosen by `plan`. Only that declaration is
    /// instantiated here; completed lambda results may refine its type arguments, but cannot reopen
    /// the overload family or change the argument mapping that supplied their return permission.
    pub(super) fn record_planned_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        receiver: ExprId,
        receiver_ty: Ty,
        plan: SelectedInvokePlan,
        result_constraint: CallResultConstraint,
    ) -> InvokeResolution {
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        let SelectedInvokePlan {
            target,
            argument_parameters,
            ..
        } = plan;
        let (declaration, extension_receiver) = match target {
            SelectedInvokeTarget::Callable {
                declaration,
                extension_receiver,
            } => (*declaration, extension_receiver),
            SelectedInvokeTarget::MemberExtension(shape) => {
                return self.record_planned_member_extension_invoke(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys,
                    },
                    (receiver, receiver_ty),
                    *shape,
                    &argument_parameters,
                    result_constraint,
                );
            }
        };
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        let diagnostic_declaration = declaration.clone();
        let selection = self.select_callable_candidate(
            scope,
            CallArgs {
                call,
                args,
                arg_tys,
            },
            &explicit_type_args,
            extension_receiver,
            result_constraint,
            vec![declaration],
        );
        let mut selected = match selection {
            Some(CallableCandidateSelection::Selected(selected)) => *selected,
            Some(CallableCandidateSelection::MissingContext(_)) | None => {
                return InvokeResolution::Inapplicable(vec![diagnostic_declaration]);
            }
            Some(CallableCandidateSelection::Ambiguous(..)) => {
                unreachable!("one planned invoke declaration cannot become ambiguous")
            }
        };
        let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
        let Some(shape) = self.contextual_call_shape(
            scope,
            &selected.applied_params(),
            &selected.call_sig,
            selected.context_count,
            argument_names,
        ) else {
            return InvokeResolution::Inapplicable(vec![diagnostic_declaration]);
        };
        let final_argument_parameters = call_argument_parameter_indices(
            args.len(),
            shape.params.len(),
            argument_names,
            self.file.call_has_trailing_lambda.contains(&call.0),
            &shape.call_sig,
        )
        .map(|parameters| {
            parameters
                .into_iter()
                .map(|parameter| shape.parameter_indices[parameter])
                .collect::<Vec<_>>()
        });
        if final_argument_parameters.as_deref() != Some(argument_parameters.as_slice()) {
            return InvokeResolution::Inapplicable(vec![diagnostic_declaration]);
        }
        if !self.expect_selected_call_args(
            scope,
            CallArgs {
                call,
                args,
                arg_tys,
            },
            SelectedParameters::new(
                CalleeDeclaration::Function(&selected.info),
                &shape.params,
                &shape.params,
                None,
            ),
            &shape.call_sig,
            None,
        ) {
            return InvokeResolution::Selected(Ty::Error);
        }
        let context_args = shape.context_sources.clone();
        let implicit_context_args = context_args.iter().flatten().cloned().collect::<Vec<_>>();
        if !implicit_context_args.is_empty() {
            self.context_args
                .insert(call, implicit_context_args.clone());
            self.mark_context_extension_receiver_used(scope, call, &implicit_context_args);
        }
        let mut ret = selected.callable.ret;
        if let Some(signature) = selected.generic_sig.clone() {
            let selected_ret = selected.ret;
            ret = self.commit_selected_call_intersections(
                call,
                super::intersection_inference::GenericCallCommitment {
                    signature: &signature,
                    explicit_type_args: &explicit_type_args,
                    parameter_indices: &shape.parameter_indices,
                    call_sig: &shape.call_sig,
                },
                &mut selected.bindings,
                &mut selected.intersection_bindings,
                selected_ret,
                ret,
            );
        } else {
            self.clear_selected_generic_call(call);
        }
        let target = if extension_receiver.is_none() {
            let member = selected.member_with_return(ret);
            let access_probe = crate::symbol_resolver::ResolvedMember {
                actualized_expect_member: false,
                receiver: receiver_ty,
                declaring_receiver: None,
                physical_params: selected.callable.physical_params.clone(),
                context_args: shape.context_sources.clone(),
                ret,
                projected_return_hazard: selected.projected_return_hazard,
                suspend: selected.flags.suspend,
                origin: selected.callable.origin.clone(),
                member: member.clone(),
            };
            let owner = member
                .owner
                .expect("a planned member invoke has a declaring classifier");
            if !self.selected_member_accessible(&access_probe, owner) {
                self.reject_callable_if_inaccessible(
                    member.visibility,
                    &member.name,
                    owner,
                    member.external_identity,
                    self.call_callee_name_span(call),
                );
                return InvokeResolution::Selected(Ty::Error);
            }
            ResolvedCall::Member(access_probe)
        } else if selected.stable_declaration.is_some() || selected.source_key.is_some() {
            self.resolved_source_extension_call(
                &selected,
                receiver_ty,
                ret,
                context_args,
                selected.default_values.clone(),
            )
        } else {
            ResolvedCall::library_extension(selected.callable.clone())
        };
        self.expr_lowers.insert(
            call,
            ExprLowering::Invoke {
                receiver,
                params: shape.params,
                kind: InvokeKind::Operator {
                    receiver_ty,
                    target: Box::new(target),
                    param_default_values: selected.default_values.clone(),
                },
            },
        );
        InvokeResolution::Selected(ret)
    }

    fn record_planned_member_extension_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        receiver: (ExprId, Ty),
        shape: MemberExtensionFunctionShape,
        argument_parameters: &[usize],
        result_constraint: CallResultConstraint,
    ) -> InvokeResolution {
        let (receiver, receiver_ty) = receiver;
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        let explicit_type_args = self.resolved_explicit_type_args(scope, call);
        let final_types = arg_tys.iter().copied().map(Some).collect::<Vec<_>>();
        let Some(instantiated) = self.instantiate_member_extension_constrained(
            scope,
            &shape,
            MemberExtensionCall {
                extension_receiver: receiver_ty,
                name: CALLABLE_INVOKE_OPERATOR,
                args,
                partial_arg_tys: &final_types,
                arg_names: self.file.call_arg_names.get(&call.0).map(Vec::as_slice),
                explicit_type_args: &explicit_type_args,
                trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
            },
            result_constraint,
        ) else {
            self.diags.internal_error(
                self.call_callee_name_span(call),
                "the selected invoke operator is not applicable to the completed arguments"
                    .to_string(),
            );
            return InvokeResolution::Selected(Ty::Error);
        };
        let mut candidate = member_extension_selection::candidate(&shape, instantiated);
        let mut final_mapping = vec![None; args.len()];
        for &(parameter, source) in &candidate.argument_parameters {
            let Some(slot) = final_mapping.get_mut(source) else {
                return InvokeResolution::Selected(Ty::Error);
            };
            *slot = Some(parameter);
        }
        if final_mapping
            .into_iter()
            .collect::<Option<Vec<_>>>()
            .as_deref()
            != Some(argument_parameters)
        {
            self.diags.internal_error(
                self.call_callee_name_span(call),
                "the selected invoke operator changed its argument mapping".to_string(),
            );
            return InvokeResolution::Selected(Ty::Error);
        }
        for &(parameter, source) in &candidate.argument_parameters {
            let (Some(&expected), Some(&actual)) =
                (candidate.visible_params.get(parameter), arg_tys.get(source))
            else {
                continue;
            };
            if let Some(coerced) = self.unit_coerced_lambda_type(args[source], expected, actual) {
                self.set(args[source], coerced);
            }
        }
        if candidate.visibility != Visibility::Public
            && self.reject_callable_if_inaccessible(
                candidate.visibility,
                CALLABLE_INVOKE_OPERATOR,
                candidate.owner,
                candidate.external_identity,
                self.call_callee_name_span(call),
            )
        {
            return InvokeResolution::Selected(Ty::Error);
        }
        let mut validation_params = candidate.visible_params.clone();
        if let Some(vararg) = candidate.call_sig.vararg_index {
            if let Some(element) = validation_params.get_mut(vararg) {
                *element = Ty::array(*element);
            }
        }
        if !self.expect_selected_call_args(
            scope,
            CallArgs {
                call,
                args,
                arg_tys,
            },
            SelectedParameters::new(
                CalleeDeclaration::Signature(CalleeSignature {
                    name: "invoke",
                    params: &validation_params,
                    call_sig: &candidate.call_sig,
                    context_count: 0,
                    ret: candidate.ret,
                }),
                &validation_params,
                &validation_params,
                None,
            ),
            &candidate.call_sig,
            None,
        ) {
            return InvokeResolution::Selected(Ty::Error);
        }
        let ret =
            self.commit_member_extension_type_arguments(call, &explicit_type_args, &mut candidate);
        let interface = self
            .resolver()
            .classifier(candidate.owner)
            .is_some_and(|classifier| classifier.is_interface());
        let dispatch_receiver = self.implicit_receiver_selection(candidate.dispatch_receiver);
        let target = candidate.resolved_call(dispatch_receiver, interface);
        self.resolved_calls.insert(call, target.clone());
        self.mark_extension_receiver_used(call, candidate.dispatch_receiver);
        let params = candidate
            .params
            .get(candidate.context_args.len()..)
            .unwrap_or_default()
            .to_vec();
        self.expr_lowers.insert(
            call,
            ExprLowering::Invoke {
                receiver,
                params,
                kind: InvokeKind::Operator {
                    receiver_ty,
                    target: Box::new(target),
                    param_default_values: Vec::new(),
                },
            },
        );
        InvokeResolution::Selected(ret)
    }

    pub(super) fn record_planned_invoke_or_report(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        receiver: InvokeReceiver,
        span: Span,
        plan: SelectedInvokePlan,
        result_constraint: CallResultConstraint,
    ) -> Ty {
        let InvokeReceiver {
            expression: receiver,
            ty: receiver_ty,
        } = receiver;
        match self.record_planned_invoke(
            scope,
            call_args,
            receiver,
            receiver_ty,
            plan,
            result_constraint,
        ) {
            InvokeResolution::Selected(ret) => ret,
            InvokeResolution::Inapplicable(candidates) => {
                let applicability = self.callable_rung_applicability(
                    scope,
                    call_args.call,
                    call_args.args,
                    &[],
                    &candidates,
                );
                if self.settle_deferred_constructor_failure(
                    scope,
                    call_args.call,
                    call_args.args,
                    applicability,
                ) {
                    return Ty::Error;
                }
                self.diags.error(
                    span,
                    self.inapplicable_member_candidates_message(
                        CALLABLE_INVOKE_OPERATOR,
                        &candidates,
                    ),
                );
                Ty::Error
            }
            InvokeResolution::Ambiguous(_) | InvokeResolution::Absent => {
                unreachable!("a stable invoke plan has exactly one declaration")
            }
        }
    }

    /// Lambda shape for a `Type(args) { … }` factory call answered by a semantic companion's
    /// `operator fun invoke`. The companion's callable metadata enters the same mapping,
    /// applicability, binding, and shape operations as every other provider overload.
    pub(super) fn companion_invoke_lambda_shape(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
        args_and_partial: (&[ExprId], &[Option<Ty>]),
        // How the arguments were WRITTEN: their labels, and whether the last one is a trailing
        // lambda. Both feed the same parameter mapping, so they travel together.
        written_arguments: (Option<&[Option<String>]>, bool),
        type_args: &[Ty],
        result_constraint: CallResultConstraint,
    ) -> Option<crate::symbol_resolver::LambdaCallShape> {
        let (args, arg_tys) = args_and_partial;
        let (arg_names, trailing_lambda) = written_arguments;
        let overloads = self.companion_invoke_overloads(scope, name);
        for overload in &overloads {
            if overload.is_extension() {
                continue;
            }
            let Some(argument_map) = call_argument_parameter_indices(
                arg_tys.len(),
                overload.semantic_params().len(),
                arg_names,
                trailing_lambda,
                &overload.call_sig,
            ) else {
                continue;
            };
            if !overload
                .semantic_signature()
                .admits_explicit_type_arguments(type_args.len())
            {
                continue;
            }
            if !self.lambda_overload_partially_applicable(
                scope,
                overload,
                None,
                (args, arg_tys),
                (
                    &argument_map,
                    &named_whole_array_varargs(&argument_map, arg_names, &overload.call_sig),
                ),
                ExplicitTypeArgumentProbe {
                    arguments: type_args,
                    bounds: ExplicitTypeArgumentBounds::Enforced,
                },
            ) {
                continue;
            }
            if let Some(shape) = self.lambda_shape_for_overload(
                overload,
                None,
                (args, arg_tys),
                (
                    &argument_map,
                    &named_whole_array_varargs(&argument_map, arg_names, &overload.call_sig),
                ),
                type_args,
                result_constraint,
            ) {
                return Some(shape);
            }
        }
        None
    }

    /// Select the Kotlin invoke-operator convention for `receiver(args)`. One entry point covers both
    /// a function-value receiver (`Ty::Fun`) and a non-function receiver with a member `operator fun
    /// invoke`, recording a single [`ExprLowering::Invoke`] and returning the call's result type.
    /// Candidate discovery and overload selection remain explicit in the result: callers that are
    /// still walking a callable tower can retain a rejected level without resolving it again.
    pub(super) fn record_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        receiver: ExprId,
        receiver_ty: Ty,
        span: Span,
        result_constraint: CallResultConstraint,
    ) -> InvokeResolution {
        let CallArgs {
            call,
            args,
            arg_tys,
        } = call_args;
        // A non-null value class keeps its own type. Its `invoke` members, including the
        // override of a function supertype, are ordinary declarations; collapsing the receiver
        // to that supertype would drop which declaration the call selected. An explicit
        // `receiver.invoke(...)` may already have been handed that supertype; the receiver
        // expression is still the value class. Every other receiver keeps the type this call
        // was given, including a smart cast to a function type.
        let value_class_receiver = self
            .expr_types
            .get(receiver.0 as usize)
            .copied()
            .filter(|ty| self.ty_is_value_class(*ty) && !ty.is_nullable())
            .or_else(|| {
                (self.ty_is_value_class(receiver_ty) && !receiver_ty.is_nullable())
                    .then_some(receiver_ty)
            });
        let semantic_receiver_ty = if let Some(value_class) = value_class_receiver {
            value_class
        } else {
            self.invoke_function_view(scope, receiver, receiver_ty)
                .unwrap_or(receiver_ty)
        };
        // A function value whose type keeps a star (a `Function1<*, *>`, or an alias expanded with
        // one) is invoked through its projection: a star parameter admits no argument and a star
        // result reads as its bound.
        let semantic_receiver_ty = if semantic_receiver_ty.non_null().is_fun() {
            semantic_receiver_ty.rewrap_nullability(
                super::lambda_call_shapes::projected_function_shape(
                    semantic_receiver_ty.non_null(),
                ),
            )
        } else {
            semantic_receiver_ty
        };
        crate::trace_compiler!(
            "resolve",
            "invoke selection call={call:?} receiver={receiver:?} nominal={receiver_ty:?} semantic={semantic_receiver_ty:?} args={arg_tys:?}",
        );
        let (params, ret, kind, arguments_already_mapped) = match semantic_receiver_ty.kind() {
            TyKind::Fun(_)
                if self.invoke_receiver_admits_null(
                    scope,
                    self.invoke_receiver_flow_ty(scope, receiver, receiver_ty),
                ) =>
            {
                let receiver = self.diagnostic_type_name(receiver_ty, &[receiver_ty]);
                let message = if self
                    .file
                    .language
                    .reference
                    .at_least(crate::kotlin_version::KotlinVersion::V2_5_0)
                {
                    format!(
                        "Unsafe implicit 'invoke' call on receiver of nullable type '{receiver}'. \
                         Consider using a safe call '?.invoke' or non-null asserted call '!!()'."
                    )
                } else {
                    format!(
                        "Reference has a nullable type '{receiver}'. Use explicit '?.invoke' to make a \
                         function-like call instead."
                    )
                };
                self.diags.error_named(
                    span,
                    crate::diag::names::UNSAFE_IMPLICIT_INVOKE_CALL,
                    message,
                );
                return InvokeResolution::Selected(Ty::Error);
            }
            TyKind::Fun(sig) => {
                if self.report_function_value_type_arguments(call, sig) {
                    return InvokeResolution::Selected(sig.ret);
                }
                if self.invoke_projects_type_parameter(receiver_ty, semantic_receiver_ty) {
                    self.set(receiver, semantic_receiver_ty);
                }
                let context_count = sig.context_count.min(sig.params.len());
                // Context-function values support both invocation forms: callers may pass the
                // context slots explicitly (`f(context, value)`), or omit the leading slots and let
                // ordinary context lookup supply them (`with(context) { f(value) }`).
                let explicit_context = context_count > 0 && arg_tys.len() == sig.params.len();
                if context_count > 0 && !explicit_context {
                    let Some(sources) =
                        self.select_context_arguments(scope, &sig.params[..context_count])
                    else {
                        self.diags.error(
                            span,
                            "no implicit value is available for the context parameters".to_string(),
                        );
                        return InvokeResolution::Selected(Ty::Error);
                    };
                    self.context_args.insert(call, sources);
                }
                (
                    if explicit_context {
                        sig.params.clone()
                    } else {
                        sig.params[context_count..].to_vec()
                    },
                    sig.ret,
                    InvokeKind::Function {
                        context_params: if explicit_context {
                            Vec::new()
                        } else {
                            sig.params[..context_count].to_vec()
                        },
                        ret: sig.ret,
                        suspend: sig.suspend,
                    },
                    false,
                )
            }
            _ => {
                let receiver_ty = semantic_receiver_ty;
                let explicit_type_args = self.resolved_explicit_type_args(scope, call);
                let invoke_candidates = self.invoke_operator_candidates(receiver_ty);
                let overloads = invoke_candidates
                    .iter()
                    .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
                    .cloned()
                    .collect::<Vec<_>>();
                let member_selection = self.select_callable_candidate(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys,
                    },
                    &explicit_type_args,
                    None,
                    result_constraint,
                    overloads.clone(),
                );
                if let Some(CallableCandidateSelection::Ambiguous(candidates, _)) =
                    &member_selection
                {
                    return InvokeResolution::Ambiguous(candidates.clone());
                }
                if let Some(mut selected) =
                    member_selection.and_then(CallableCandidateSelection::available)
                {
                    // Generic invoke selection owns the same substitution handoff as every other
                    // generic call. Checked FIR needs these bindings both to specialize the stable
                    // target signature and to prevent a callee-owned `T` from leaking into a
                    // non-generic caller (`invoke<T>(() -> T)` with a `Nothing` lambda).
                    let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
                    let Some(shape) = self.contextual_call_shape(
                        scope,
                        &selected.applied_params(),
                        &selected.call_sig,
                        selected.context_count,
                        argument_names,
                    ) else {
                        return InvokeResolution::Inapplicable(overloads);
                    };
                    if !self.expect_selected_call_args(
                        scope,
                        CallArgs {
                            call,
                            args,
                            arg_tys,
                        },
                        SelectedParameters::new(
                            CalleeDeclaration::Function(&selected.info),
                            &shape.params,
                            &shape.params,
                            None,
                        ),
                        &shape.call_sig,
                        None,
                    ) {
                        return InvokeResolution::Selected(Ty::Error);
                    }
                    let context_sources = shape
                        .context_sources
                        .iter()
                        .flatten()
                        .cloned()
                        .collect::<Vec<_>>();
                    if !context_sources.is_empty() {
                        self.context_args.insert(call, context_sources.clone());
                        self.mark_context_extension_receiver_used(scope, call, &context_sources);
                    }
                    let mut ret = selected.callable.ret;
                    if let Some(signature) = selected.generic_sig.clone() {
                        let selected_ret = selected.ret;
                        ret = self.commit_selected_call_intersections(
                            call,
                            super::intersection_inference::GenericCallCommitment {
                                signature: &signature,
                                explicit_type_args: &explicit_type_args,
                                parameter_indices: &shape.parameter_indices,
                                call_sig: &shape.call_sig,
                            },
                            &mut selected.bindings,
                            &mut selected.intersection_bindings,
                            selected_ret,
                            ret,
                        );
                    } else {
                        self.clear_selected_generic_call(call);
                    }
                    let origin = selected.callable.origin.clone();
                    let physical_params = selected.callable.physical_params.clone();
                    let member = selected.member_with_return(ret);
                    let access_probe = crate::symbol_resolver::ResolvedMember {
                        actualized_expect_member: false,
                        receiver: receiver_ty,
                        declaring_receiver: None,
                        member: member.clone(),
                        physical_params: physical_params.clone(),
                        context_args: shape.context_sources.clone(),
                        ret,
                        projected_return_hazard: selected.projected_return_hazard,
                        suspend: selected.flags.suspend,
                        origin: origin.clone(),
                    };
                    let owner = member
                        .owner
                        .expect("a selected member invoke has a declaring classifier");
                    if !self.selected_member_accessible(&access_probe, owner) {
                        self.reject_callable_if_inaccessible(
                            member.visibility,
                            &member.name,
                            owner,
                            member.external_identity,
                            self.call_callee_name_span(call),
                        );
                        return InvokeResolution::Selected(Ty::Error);
                    }
                    let defaults = selected.default_values.clone();
                    let target = ResolvedCall::Member(access_probe);
                    (
                        shape.params,
                        ret,
                        InvokeKind::Operator {
                            receiver_ty,
                            target: Box::new(target),
                            param_default_values: defaults,
                        },
                        true,
                    )
                } else if let Some(ret) = self.check_member_extension_function_call_mode(
                    scope,
                    CallArgs {
                        call,
                        args,
                        arg_tys,
                    },
                    receiver_ty,
                    CALLABLE_INVOKE_OPERATOR,
                    MemberExtensionSearch {
                        kinds: MemberExtensionSelection::Operators,
                        receivers: None,
                        rejections: RejectedMemberExtensions::Report,
                        result: result_constraint,
                        inference_bindings: None,
                    },
                ) {
                    // A member EXTENSION `operator fun Recv.invoke(...)` on an implicit receiver
                    // (`"case" { … }` inside a receiver-DSL lambda). Keep the selected member-
                    // extension target and publish the same invoke handoff every other invoke
                    // convention uses; lowering must not rediscover this call from its name shape.
                    // A rejected candidate has been reported and records no target.
                    let Some(target) = self.resolved_calls.get(&call).cloned() else {
                        return InvokeResolution::Selected(Ty::Error);
                    };
                    let params = match &target {
                        ResolvedCall::MemberExtension {
                            params,
                            context_args,
                            ..
                        } => params
                            .get(context_args.len()..)
                            .unwrap_or_default()
                            .to_vec(),
                        _ => unreachable!("member-extension invoke recorded a different target"),
                    };
                    (
                        params,
                        ret,
                        InvokeKind::Operator {
                            receiver_ty,
                            target: Box::new(target),
                            param_default_values: Vec::new(),
                        },
                        true,
                    )
                } else {
                    let extensions = invoke_candidates
                        .into_iter()
                        // The call convention is semantic: a same-named non-operator extension remains
                        // callable explicitly as `receiver.invoke(...)`, but never as `receiver(...)`.
                        // `FnFlags::operator` is populated uniformly from source and classpath metadata.
                        // Keep compatible supertypes too: `operator fun Interface.invoke()` applies
                        // to a value whose nominal type implements `Interface`. Receiver rank still
                        // participates in ordinary overload selection and chooses the nearest
                        // applicable extension; requiring rank zero incorrectly meant exact-type only.
                        .filter(|o| o.is_extension())
                        .collect::<Vec<_>>();
                    let extension_selection = self.select_callable_candidate(
                        scope,
                        CallArgs {
                            call,
                            args,
                            arg_tys,
                        },
                        &explicit_type_args,
                        Some(receiver_ty),
                        result_constraint,
                        extensions.clone(),
                    );
                    if let Some(CallableCandidateSelection::Ambiguous(candidates, _)) =
                        &extension_selection
                    {
                        return InvokeResolution::Ambiguous(candidates.clone());
                    }
                    let Some(selected) =
                        extension_selection.and_then(CallableCandidateSelection::available)
                    else {
                        // A same-owner `invoke` can match the arguments without being an
                        // operator. That is the modifier diagnostic, not an empty candidate list.
                        if self.report_required_operator_modifier(
                            scope,
                            receiver_ty,
                            CALLABLE_INVOKE_OPERATOR,
                            arg_tys,
                            span,
                        ) {
                            return InvokeResolution::Selected(Ty::Error);
                        }
                        return if overloads.is_empty() {
                            if extensions.is_empty() {
                                InvokeResolution::Absent
                            } else {
                                InvokeResolution::Inapplicable(extensions)
                            }
                        } else {
                            let mut rejected = overloads;
                            rejected.extend(extensions);
                            InvokeResolution::Inapplicable(rejected)
                        };
                    };
                    let argument_names = self.file.call_arg_names.get(&call.0).map(Vec::as_slice);
                    let Some(shape) = self.contextual_call_shape(
                        scope,
                        &selected.applied_params(),
                        &selected.call_sig,
                        selected.context_count,
                        argument_names,
                    ) else {
                        return InvokeResolution::Inapplicable(extensions);
                    };
                    if !self.expect_selected_call_args(
                        scope,
                        CallArgs {
                            call,
                            args,
                            arg_tys,
                        },
                        SelectedParameters::new(
                            CalleeDeclaration::Function(&selected.info),
                            &shape.params,
                            &shape.params,
                            None,
                        ),
                        &shape.call_sig,
                        None,
                    ) {
                        return InvokeResolution::Selected(Ty::Error);
                    }
                    let context_args = shape.context_sources.clone();
                    let implicit_context_args =
                        context_args.iter().flatten().cloned().collect::<Vec<_>>();
                    if !implicit_context_args.is_empty() {
                        self.context_args
                            .insert(call, implicit_context_args.clone());
                        self.mark_context_extension_receiver_used(
                            scope,
                            call,
                            &implicit_context_args,
                        );
                    }
                    // Publish the inferred type arguments under the call, as an explicit
                    // `receiver.invoke(args)` does: a generic vararg's array is created for its
                    // inferred element type.
                    let ret = match selected.generic_sig.clone() {
                        Some(signature) => {
                            let (mut bindings, mut intersections) = (
                                selected.bindings.clone(),
                                selected.intersection_bindings.clone(),
                            );
                            self.commit_selected_call_intersections(
                                call,
                                super::intersection_inference::GenericCallCommitment {
                                    signature: &signature,
                                    explicit_type_args: &explicit_type_args,
                                    parameter_indices: &shape.parameter_indices,
                                    call_sig: &shape.call_sig,
                                },
                                &mut bindings,
                                &mut intersections,
                                selected.ret,
                                selected.callable.ret,
                            )
                        }
                        None => {
                            self.clear_selected_generic_call(call);
                            selected.callable.ret
                        }
                    };
                    let target =
                        if selected.stable_declaration.is_some() || selected.source_key.is_some() {
                            self.resolved_source_extension_call(
                                &selected,
                                receiver_ty,
                                ret,
                                context_args,
                                selected.default_values.clone(),
                            )
                        } else {
                            ResolvedCall::library_extension(selected.callable.clone())
                        };
                    (
                        shape.params,
                        ret,
                        InvokeKind::Operator {
                            receiver_ty,
                            target: Box::new(target),
                            param_default_values: selected.default_values.clone(),
                        },
                        true,
                    )
                }
            }
        };
        // A function value named after an inapplicable nested constructor (`C.Name(args)` with a
        // companion `val Name: (P) -> R`) joins that constructor's failure group when it rejects.
        if !arguments_already_mapped && self.has_deferred_constructor_failure(call) {
            let applicability = if params.len() != arg_tys.len() {
                Some(
                    super::candidate_applicability::ApplicabilityLevel::ArgumentsMappingError
                        .into(),
                )
            } else {
                // The function value's positional shape through the shared applicability check,
                // so argument conversions (an integer literal for a `Long`) apply as for any call.
                let partial_arg_tys = args
                    .iter()
                    .zip(arg_tys)
                    .map(|(&argument, &actual)| match self.file.expr(argument) {
                        Expr::Lambda { .. } | Expr::CallableRef { .. } => None,
                        _ => Some(actual),
                    })
                    .collect::<Vec<_>>();
                super::call_applicability::score(
                    self,
                    scope,
                    &params,
                    &CallSig::metadata_plain(params.len()),
                    super::call_applicability::ArgSlots {
                        args,
                        partial_arg_tys: &partial_arg_tys,
                        arg_names: self.file.call_arg_names.get(&call.0).map(Vec::as_slice),
                        trailing_lambda: self.file.call_has_trailing_lambda.contains(&call.0),
                    },
                )
                .is_none()
                .then_some(super::candidate_applicability::ApplicabilityLevel::Inapplicable.into())
            };
            if let Some(applicability) = applicability {
                if self.settle_deferred_constructor_failure(scope, call, args, applicability) {
                    return InvokeResolution::Selected(Ty::Error);
                }
            }
        }
        // `expect_selected_call_args` has already validated and recorded a selected callable's
        // named/default/vararg mapping. Function values still use exact positional validation.
        if !arguments_already_mapped && params.len() != arg_tys.len() {
            self.diags.error(
                span,
                format!(
                    "invoke operator expects {} args, got {}",
                    params.len(),
                    arg_tys.len()
                ),
            );
            return InvokeResolution::Selected(ret);
        }
        if !arguments_already_mapped {
            let positional_signature = CallSig::default();
            let implicit_lambda_label =
                call_implicit_lambda_label(self.file, call).map(str::to_string);
            for (i, (p, a)) in params.iter().zip(arg_tys).enumerate() {
                let actual = self.selected_argument_type(
                    scope,
                    args[i],
                    *a,
                    *p,
                    SelectedFormal {
                        signature: &positional_signature,
                        index: i,
                    },
                    implicit_lambda_label.as_deref(),
                );
                self.expect_call_arg(scope, *p, args[i], actual);
            }
        }
        // A bare local call selects the receiver value and its function signature together. Publish
        // that committed semantic type on the callee expression; checked FIR consumes the same
        // decision instead of recovering from an earlier placeholder or re-reading storage type.
        // A safe-call receiver (`receiver?.invoke(...)`) stays nullable before the guard so lowerers
        // do not emit a non-null declaration-result cast ahead of the null check.
        // Nominal callable objects (`KProperty0`, etc.) keep their reflection type on the receiver
        // so checked FIR retains the interface owner for bytecode dispatch.
        if semantic_receiver_ty.is_fun()
            && !Self::is_nominal_callable_object(receiver_ty)
            && matches!(self.file.expr(receiver), Expr::Name(_))
        {
            let published = if matches!(self.file.expr(call), Expr::SafeCall { .. })
                && self.expr_types[receiver.0 as usize].is_nullable()
            {
                Ty::nullable(semantic_receiver_ty)
            } else {
                semantic_receiver_ty
            };
            self.set(receiver, published);
        }
        self.expr_lowers.insert(
            call,
            ExprLowering::Invoke {
                receiver,
                params,
                kind,
            },
        );
        InvokeResolution::Selected(ret)
    }

    /// An accessible member property whose value has an applicable member `invoke` operator (a
    /// function type or a class with `operator fun invoke`) is a member-level candidate: it
    /// outranks every local, implicit-receiver and imported extension of the same name, exactly as
    /// a member function does. A property or value that cannot accept the arguments leaves the
    /// call to the later tower levels; a postponed lambda or callable reference keeps the call on
    /// the planned-invoke path.
    fn applicable_member_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        (receiver, name): (Ty, &str),
        result_constraint: CallResultConstraint,
    ) -> Option<CalleeProperty> {
        let (property_ty, selection) = self.callee_property(scope, receiver, name).ok()??;
        // Extension properties and associated properties stay on their own tower rungs.
        if !matches!(
            selection,
            CalleeProperty::Member(PropertyReadSelection::Member(_))
        ) {
            return None;
        }
        let accessible = selection.access().is_none_or(|(visibility, owner)| {
            self.receiver_property_visible(
                visibility,
                owner,
                receiver,
                selection.callable_identity(),
            )
        });
        if !accessible
            || args.iter().any(|&argument| {
                matches!(
                    self.file.expr(argument),
                    Expr::Lambda { .. } | Expr::CallableRef { .. }
                )
            })
            || !self.value_type_claims_call(scope, property_ty)
            || !self.member_property_value_has_applicable_invoke(
                scope,
                call,
                property_ty,
                args,
                result_constraint,
            )
        {
            return None;
        }
        Some(selection)
    }

    fn member_property_value_has_applicable_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
        property_ty: Ty,
        args: &[ExprId],
        result_constraint: CallResultConstraint,
    ) -> bool {
        if crate::assignable::can_be_null(self, property_ty) {
            return false;
        }
        if self.declared_function_semantic_type(property_ty).is_fun() {
            return !self.lexical_invoke_rejects_arguments(scope, call, property_ty, args, None);
        }
        let overloads = self
            .invoke_operator_candidates(property_ty)
            .into_iter()
            .filter(|candidate| candidate.kind == crate::libraries::FnKind::Member)
            .collect::<Vec<_>>();
        if overloads.is_empty() {
            return false;
        }
        let entry_flow = scope.flow_snapshot();
        let diagnostics = self.diags.diags.len();
        let probe_scope = scope.parameter_child();
        let arg_tys = self.invoke_operator_arg_tys(&probe_scope, call, property_ty, args);
        let explicit_type_args = self.resolved_explicit_type_args(&probe_scope, call);
        let selection = self.select_callable_candidate(
            &probe_scope,
            CallArgs {
                call,
                args,
                arg_tys: &arg_tys,
            },
            &explicit_type_args,
            None,
            result_constraint,
            overloads,
        );
        scope.restore_flow(&entry_flow);
        let argument_failed = self.diags.diags[diagnostics..]
            .iter()
            .any(|diagnostic| diagnostic.severity == crate::diag::Severity::Error);
        self.diags.diags.truncate(diagnostics);
        if argument_failed {
            return false;
        }
        if matches!(selection, Some(CallableCandidateSelection::Ambiguous(..))) {
            return true;
        }
        let Some(selected) = selection.and_then(CallableCandidateSelection::available) else {
            return false;
        };
        let ret = selected.callable.ret;
        let member = selected.member_with_return(ret);
        let Some(owner) = member.owner else {
            return true;
        };
        let access_probe = crate::symbol_resolver::ResolvedMember {
            actualized_expect_member: false,
            receiver: property_ty,
            declaring_receiver: None,
            member,
            physical_params: selected.callable.physical_params.clone(),
            context_args: Vec::new(),
            ret,
            projected_return_hazard: selected.projected_return_hazard,
            suspend: selected.flags.suspend,
            origin: selected.callable.origin.clone(),
        };
        self.selected_member_accessible(&access_probe, owner)
    }

    /// Resolve a member property invoke before scope-level and imported extension candidates when
    /// the property is accessible and its value has an applicable member `invoke`.
    pub(super) fn record_applicable_member_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        (callee, receiver, name): (ExprId, Ty, &str),
        (span, expected): (Span, Option<Ty>),
    ) -> Option<Ty> {
        let selection = self.applicable_member_property_invoke(
            scope,
            (call, args),
            (receiver, name),
            CallResultConstraint::direct(expected),
        )?;
        self.record_member_property_invoke(scope, (call, args), callee, selection, (span, expected))
    }

    /// Safe-call counterpart to [`Self::record_applicable_member_property_invoke`].
    pub(super) fn record_applicable_safe_member_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        (receiver, name): (Ty, &str),
        (span, expected): (Span, Option<Ty>),
    ) -> Option<Ty> {
        let selection = self.applicable_member_property_invoke(
            scope,
            (call, args),
            (receiver, name),
            CallResultConstraint::safe_lifted(expected),
        )?;
        self.record_safe_property_invoke(scope, (call, args), selection, (span, expected))
    }

    /// Read a callable property on `call` (`receiver?.prop(args)`) and invoke its value.
    pub(super) fn record_safe_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        selection: CalleeProperty,
        (span, expected): (Span, Option<Ty>),
    ) -> Option<Ty> {
        let property_ty = self.record_callee_property(scope, call, selection);
        let property_lowering = self.expr_lowers.remove(&call)?;
        let invoke_arg_tys = self.invoke_operator_arg_tys(scope, call, property_ty, args);
        if let InvokeResolution::Selected(selected_result) = self.record_invoke(
            scope,
            CallArgs {
                call,
                args,
                arg_tys: &invoke_arg_tys,
            },
            call,
            property_ty,
            span,
            CallResultConstraint::safe_lifted(expected),
        ) {
            if let Some(ExprLowering::Invoke { params, kind, .. }) = self.expr_lowers.remove(&call)
            {
                self.expr_lowers.insert(
                    call,
                    ExprLowering::SafePropertyInvoke {
                        property: Box::new(property_lowering),
                        property_ty,
                        params,
                        kind,
                    },
                );
                return Some(selected_result);
            }
        }
        None
    }

    /// Read the member property `selection` as the callee of `call` and invoke its value.
    pub(super) fn record_member_property_invoke(
        &mut self,
        scope: &CheckerScope<'_>,
        (call, args): (ExprId, &[ExprId]),
        callee: ExprId,
        selection: CalleeProperty,
        (span, expected): (Span, Option<Ty>),
    ) -> Option<Ty> {
        let value_ty = self.record_callee_property(scope, callee, selection);
        let invoke_arg_tys = self.invoke_operator_arg_tys(scope, call, value_ty, args);
        self.record_invoke_or_report(
            scope,
            CallArgs {
                call,
                args,
                arg_tys: &invoke_arg_tys,
            },
            callee,
            value_ty,
            span,
            CallResultConstraint::direct(expected),
        )
    }

    pub(super) fn record_invoke_or_report(
        &mut self,
        scope: &CheckerScope<'_>,
        call_args: CallArgs<'_>,
        receiver: ExprId,
        receiver_ty: Ty,
        span: Span,
        result_constraint: CallResultConstraint,
    ) -> Option<Ty> {
        match self.record_invoke(
            scope,
            call_args,
            receiver,
            receiver_ty,
            span,
            result_constraint,
        ) {
            InvokeResolution::Selected(ret) => Some(ret),
            InvokeResolution::Ambiguous(candidates) => {
                self.diags.report_error(
                    span,
                    self.ambiguous_member_candidates_message(CALLABLE_INVOKE_OPERATOR, &candidates),
                );
                Some(Ty::Error)
            }
            InvokeResolution::Inapplicable(candidates) => {
                let applicability = self.callable_rung_applicability(
                    scope,
                    call_args.call,
                    call_args.args,
                    &[],
                    &candidates,
                );
                if self.settle_deferred_constructor_failure(
                    scope,
                    call_args.call,
                    call_args.args,
                    applicability,
                ) {
                    return Some(Ty::Error);
                }
                let written = self
                    .file
                    .call_type_args
                    .get(&call_args.call.0)
                    .map_or(0, |list| list.len());
                if !self.report_callable_type_argument_arity(
                    call_args.call,
                    CALLABLE_INVOKE_OPERATOR,
                    written,
                    &candidates,
                ) {
                    self.diags.error(
                        span,
                        self.inapplicable_member_candidates_message(
                            CALLABLE_INVOKE_OPERATOR,
                            &candidates,
                        ),
                    );
                }
                Some(Ty::Error)
            }
            InvokeResolution::Absent => None,
        }
    }

    /// Resolve the companion `invoke` overload family once for both lambda shaping and constructor
    /// arbitration. This prevents those consumers from growing separate origin/name lookup rules.
    fn companion_invoke_overloads(
        &self,
        scope: &CheckerScope<'_>,
        name: &str,
    ) -> Vec<crate::libraries::FunctionInfo> {
        let Ok(ResolvedQualifier::Classifier(internal)) =
            self.qualifier(scope, QualifierInput::Root(name))
        else {
            return Vec::new();
        };
        let Some(companion) = self
            .resolved_type_name(internal)
            .and_then(|classifier| classifier.companion_object.as_ref().map(|(_, ty)| *ty))
            .map(Ty::obj_name)
        else {
            return Vec::new();
        };
        self.resolver()
            .resolve_symbol(
                crate::symbol_resolver::SymRecv::Value(companion),
                CALLABLE_INVOKE_OPERATOR,
                &[],
                &[],
            )
            .map(crate::symbol_resolver::Symbol::overloads)
            .unwrap_or_default()
    }
}
